/** @jsxImportSource @opentui/solid */
/**
 * Dictation into the OpenCode prompt, transcribed on this machine by
 * `media-dictate`. Nothing is sent: the text lands in the draft and the user
 * presses Enter.
 *
 * The plugin talks to `media-dictate serve`, started the first time the user
 * dictates. The microphone only opens on `start`, and the footer shows
 * «● REC» once it really is open.
 */
import { access, mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { Plugin } from "@opencode/plugin/tui"
import type { Context } from "@opencode/plugin/tui/context"
import { Show, createEffect, createSignal } from "solid-js"
import { findBinary } from "./binary.js"
import { PLUGIN_ID } from "./id"
import { type DictationEvent, DictationServer } from "./server"

type Phase = "idle" | "starting" | "recording" | "transcribing"
type PromptMode = "normal" | "shell"

/**
 * Input mode pushed from start to the text, so Enter and Escape reach this
 * plugin: Enter never sends the draft before the dictation is in it.
 */
const RECORDING_MODE = "media-dictate.recording"
/** How long `media-dictate insert` has to run once the editor command fires. */
const INSERT_TIMEOUT_MS = 5_000
const POLL_MS = 50

interface Options {
  /**
   * `media-dictate`: the `binary` option, else found on PATH or where the
   * installers put it. Options do not reach the plugin when OpenCode loads
   * it from `opencode.json`, so it must find the binary on its own.
   */
  readonly binary: string
  /** Key that starts and stops dictation. */
  readonly bind: string
  /** Override the settings file of media-dictate for this client. */
  readonly language?: string
  readonly model?: string
  readonly device?: string
}

function readOptions(raw: Readonly<Record<string, unknown>>): Options {
  const text = (key: string): string | undefined => {
    const value = raw[key]
    return typeof value === "string" && value.trim() !== "" ? value : undefined
  }
  return {
    binary: findBinary(text("binary")),
    bind: text("bind") ?? "<leader>d",
    language: text("language"),
    model: text("model"),
    device: text("device"),
  }
}

/** What a server error means to the user. */
function describe(code: string, message: string): string {
  switch (code) {
    case "DEVICE_BUSY":
      return "El micrófono está en uso por otro programa"
    case "DEVICE_LOST":
      return "Se perdió el micrófono durante la grabación; no se guardó nada"
    case "AUDIO_OVERRUN":
      return "Se perdió audio durante la grabación; no se guardó nada"
    case "MIC_DENIED":
      return `Acceso al micrófono denegado: ${message}`
    case "NO_DEVICE":
      return `No hay micrófono: ${message}`
    default:
      return message
  }
}

/** Why the server could not start, and what to do about it. */
function startFailure(binary: string, error: unknown): string {
  if (error instanceof Error && "code" in error && error.code === "ENOENT") {
    return `No se encuentra ${binary} (ENOENT): instala media-dictate o ajusta la opción "binary" del plugin`
  }
  return error instanceof Error ? error.message : String(error)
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
  id: PLUGIN_ID,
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
    /** The dictation in progress; events for any other are stale. */
    let current: string | undefined
    let counter = 0

    const toast = (message: string, variant: "info" | "success" | "error" = "info") =>
      context.ui.toast.show({ title: "Dictado", message, variant, duration: variant === "error" ? 6000 : 3000 })

    const stopTicker = () => {
      if (ticker !== undefined) clearInterval(ticker)
      ticker = undefined
    }

    /** Back to idle: leaves the recording mode and forgets the dictation. */
    const finish = () => {
      current = undefined
      popMode?.()
      popMode = undefined
      stopTicker()
      setPhase("idle")
    }

    const deliver = async (text: string, warnings: readonly string[]) => {
      if (warnings.length > 0) toast(warnings.join(". "))
      if (text.trim() === "") {
        toast("No se detectó voz: no se inserta nada")
        return
      }
      if (promptMode() === "shell") {
        toast("El prompt ha pasado a modo shell: no se inserta el dictado", "error")
        return
      }
      try {
        const inserted = await insertIntoDraft(context, options.binary, text)
        if (inserted) toast("Texto insertado", "success")
        else toast("No se pudo abrir el borrador; prueba de nuevo con el prompt visible", "error")
      } catch (error) {
        toast(error instanceof Error ? error.message : String(error), "error")
      }
    }

    const onEvent = (event: DictationEvent) => {
      if (event.id !== current) return
      switch (event.type) {
        case "recording":
          setStartedAt(Date.now())
          setNow(Date.now())
          ticker = setInterval(() => setNow(Date.now()), 250)
          setPhase("recording")
          break
        case "processing":
          stopTicker()
          setPhase("transcribing")
          if (event.limitReached) toast("Se alcanzó el límite de grabación: transcribiendo")
          break
        case "final":
          finish()
          void deliver(event.text, event.warnings)
          break
        case "cancelled":
          finish()
          break
        case "error":
          finish()
          toast(describe(event.code, event.message), "error")
          break
      }
    }

    const server = new DictationServer(options.binary, onEvent, (reason) => {
      if (phase() === "idle") return
      finish()
      toast(`media-dictate se cerró (${reason}); no se insertó nada`, "error")
    })

    const start = async () => {
      if (promptMode() === "shell") {
        toast("El dictado no se usa en modo shell: sal con Esc y vuelve a intentarlo", "error")
        return
      }
      const id = `d${++counter}`
      current = id
      popMode = context.keymap.mode.push(RECORDING_MODE)
      setPhase("starting")
      try {
        await server.start()
      } catch (error) {
        if (current === id) {
          finish()
          toast(startFailure(options.binary, error), "error")
        }
        return
      }
      // Cancelled while the server started.
      if (current !== id) return
      server.send({ type: "start", id, language: options.language, model: options.model, device: options.device })
    }

    const stop = () => {
      if (phase() !== "recording" || current === undefined) return
      server.send({ type: "stop", id: current })
      stopTicker()
      setPhase("transcribing")
    }

    const cancel = () => {
      if (phase() === "idle") return
      const id = current
      finish()
      if (id !== undefined) server.send({ type: "cancel", id })
      toast("Dictado cancelado")
    }

    const toggle = () => {
      switch (phase()) {
        case "idle":
          void start()
          break
        case "recording":
          stop()
          break
        case "starting":
          toast("Abriendo el micrófono…")
          break
        case "transcribing":
          toast("Transcribiendo…")
          break
      }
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
        // Only stops a recording: while the microphone opens or the text is
        // on its way, Enter does nothing rather than send the draft.
        { id: "media-dictate.stop", title: "Parar el dictado", bind: "return", run: stop },
        { id: "media-dictate.cancel", title: "Cancelar el dictado", bind: "escape", run: cancel },
      ],
    }))

    const label = () => {
      switch (phase()) {
        case "starting":
          return "◌ abriendo micrófono… · Esc cancela"
        case "recording":
          return `● REC ${clock(now() - startedAt())} · Intro para · Esc cancela`
        case "transcribing":
          return "transcribiendo… · Esc cancela"
        default:
          return ""
      }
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
      finish()
      server.dispose()
      removeStatus()
    }
  },
})
