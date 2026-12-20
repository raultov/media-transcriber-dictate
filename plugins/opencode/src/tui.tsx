/** @jsxImportSource @opentui/solid */
/**
 * Dictation into the OpenCode prompt, transcribed on this machine by
 * `media-dictate`. Nothing is sent: the text lands in the draft and the user
 * presses Enter.
 *
 * Proof of concept (phase 4A): the transcription is a fixed text. It
 * validates the key handling, the recording mode and the insertion into the
 * draft before any microphone code exists.
 */
import { spawn } from "node:child_process"
import { access, mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Plugin } from "@opencode/plugin/tui"
import type { Context } from "@opencode/plugin/tui/context"
import { Show, createEffect, createSignal } from "solid-js"

type Phase = "idle" | "recording" | "transcribing"
type PromptMode = "normal" | "shell"

/** Input mode pushed while recording, so Enter and Escape reach this plugin. */
const RECORDING_MODE = "media-dictate.recording"
/** How long `media-dictate insert` has to run once the editor command fires. */
const INSERT_TIMEOUT_MS = 5_000
const POLL_MS = 50

interface Options {
  /** `media-dictate`, by absolute path or found on PATH. */
  readonly binary: string
  /** Key that starts and stops dictation. */
  readonly bind: string
  /** Text inserted in place of a transcription. */
  readonly text: string
}

function readOptions(raw: Readonly<Record<string, unknown>>): Options {
  const text = (key: string, fallback: string): string => {
    const value = raw[key]
    return typeof value === "string" && value.trim() !== "" ? value : fallback
  }
  return {
    binary: text("binary", "media-dictate"),
    bind: text("bind", "<leader>d"),
    text: text("text", "Prueba de dictado"),
  }
}

interface Run {
  readonly code: number | null
  readonly stdout: string
  readonly stderr: string
}

/** Runs `binary` without a shell and collects its output. */
function run(binary: string, args: readonly string[]): Promise<Run> {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, args, { stdio: ["ignore", "pipe", "pipe"], shell: false })
    let stdout = ""
    let stderr = ""
    child.stdout.setEncoding("utf8").on("data", (chunk: string) => (stdout += chunk))
    child.stderr.setEncoding("utf8").on("data", (chunk: string) => (stderr += chunk))
    child.on("error", reject)
    child.on("close", (code) => resolve({ code, stdout, stderr }))
  })
}

async function waitUntilGone(path: string, timeoutMs: number): Promise<boolean> {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    try {
      await access(path)
    } catch {
      return true
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS))
  }
  return false
}

/**
 * Appends `text` to the prompt draft.
 *
 * OpenCode gives plugins no way to write into the draft, but its
 * `prompt.editor` command opens the draft in `VISUAL` and takes the file
 * back. For the length of one command, `VISUAL` is `media-dictate insert`,
 * which only appends the text and deletes the file holding it. OpenCode
 * splits `VISUAL` on spaces and runs it without a shell, so neither path may
 * contain a space, and the text never travels in the arguments.
 *
 * Returns false when the editor did not run, for example under a dialog.
 */
async function insertIntoDraft(context: Context, binary: string, text: string): Promise<boolean> {
  const dir = await mkdtemp(join(tmpdir(), "media-dictate-"))
  const textFile = join(dir, "text.txt")
  const previous = process.env.VISUAL
  try {
    if (/\s/.test(binary) || /\s/.test(textFile)) {
      throw new Error(`OpenCode splits VISUAL on spaces: ${binary} or ${textFile} has one`)
    }
    await writeFile(textFile, text, { mode: 0o600 })
    process.env.VISUAL = `${binary} insert ${textFile}`
    context.keymap.dispatch("prompt.editor")
    return await waitUntilGone(textFile, INSERT_TIMEOUT_MS)
  } finally {
    if (previous === undefined) delete process.env.VISUAL
    else process.env.VISUAL = previous
    await rm(dir, { recursive: true, force: true })
  }
}

function clock(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000))
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`
}

export default Plugin.define({
  id: "media-transcriber.dictate",
  setup(context) {
    const options = readOptions(context.options)
    const [phase, setPhase] = createSignal<Phase>("idle")
    const [startedAt, setStartedAt] = createSignal(0)
    const [now, setNow] = createSignal(0)
    // Which mode the visible prompt is in, as its footer slot reports it. In
    // shell mode the draft is a command, and Enter would run the dictation.
    const [promptMode, setPromptMode] = createSignal<PromptMode>("normal")
    let popMode: (() => void) | undefined
    let ticker: ReturnType<typeof setInterval> | undefined

    const toast = (message: string, variant: "info" | "success" | "error" = "info") =>
      context.ui.toast.show({ title: "Dictado", message, variant, duration: variant === "error" ? 6000 : 3000 })

    const leaveRecording = () => {
      popMode?.()
      popMode = undefined
      if (ticker !== undefined) clearInterval(ticker)
      ticker = undefined
    }

    const start = () => {
      if (promptMode() === "shell") {
        toast("El dictado no se usa en modo shell: sal con Esc y vuelve a intentarlo", "error")
        return
      }
      popMode = context.keymap.mode.push(RECORDING_MODE)
      setStartedAt(Date.now())
      setNow(Date.now())
      ticker = setInterval(() => setNow(Date.now()), 250)
      setPhase("recording")
    }

    const cancel = () => {
      if (phase() !== "recording") return
      leaveRecording()
      setPhase("idle")
      toast("Dictado cancelado")
    }

    const stop = async () => {
      if (phase() !== "recording") return
      leaveRecording()
      setPhase("transcribing")
      try {
        // Stands in for the transcription: the binary runs, the text is fixed.
        const version = await run(options.binary, ["--version"])
        if (version.code !== 0) {
          throw new Error(version.stderr.trim() || `${options.binary} exited with ${version.code}`)
        }
        if (promptMode() === "shell") {
          toast("El prompt ha pasado a modo shell: no se inserta el dictado", "error")
          return
        }
        const inserted = await insertIntoDraft(context, options.binary, options.text)
        if (inserted) toast(`Texto insertado (${version.stdout.trim()})`, "success")
        else toast("No se pudo abrir el borrador; prueba de nuevo con el prompt visible", "error")
      } catch (error) {
        toast(error instanceof Error ? error.message : String(error), "error")
      } finally {
        setPhase("idle")
      }
    }

    const toggle = () => {
      if (phase() === "idle") start()
      else if (phase() === "recording") void stop()
      else toast("Transcribiendo…")
    }

    context.keymap.layer(() => ({
      mode: "global",
      commands: [
        {
          id: "media-dictate.toggle",
          title: "Dictar",
          group: "Dictado",
          bind: options.bind,
          palette: true,
          slash: { name: "dictate" },
          run: toggle,
        },
      ],
    }))

    context.keymap.layer(() => ({
      mode: RECORDING_MODE,
      commands: [
        { id: "media-dictate.stop", title: "Parar el dictado", bind: "return", run: () => void stop() },
        { id: "media-dictate.cancel", title: "Cancelar el dictado", bind: "escape", run: cancel },
      ],
    }))

    const label = () => {
      if (phase() === "recording") return `● REC ${clock(now() - startedAt())} · Intro para · Esc cancela`
      if (phase() === "transcribing") return "transcribiendo…"
      return ""
    }
    const removeStatus = context.ui.slot({
      append: "prompt.footer.status",
      render: (props) => {
        createEffect(() => setPromptMode(props.mode))
        return (
          <Show when={label()}>
            <text fg={context.theme.text.base}>{label()}</text>
          </Show>
        )
      },
    })

    return () => {
      leaveRecording()
      removeStatus()
    }
  },
})
