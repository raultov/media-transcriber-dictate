/** @jsxImportSource @opentui/solid */
/**
 * Dictation into the OpenCode prompt, transcribed on this machine by
 * `media-dictate`. Nothing is sent: the text lands in the draft and the user
 * presses Enter.
 *
 * Holding Space records, or tapping it, as `/voice` says, or another key the
 * user chose; a shortcut starts and stops too. The plugin talks to `media-dictate serve`, started the first
 * time the user dictates. The microphone only opens on `start`, and the
 * footer shows «● REC» once it really is open, and then the last words heard.
 */
import { Plugin } from "@opencode/plugin/tui"
import { Show, createEffect, createSignal } from "solid-js"
import { findBinary } from "./binary.js"
import { type Editor, eraseSpaces, insertDictation } from "./draft"
import { PLUGIN_ID } from "./id"
import { lastWords } from "./live"
import { type DictationEvent, DictationServer } from "./server"
import { DictationKey, type VoiceMode, dictationKey, isVoiceMode, keyName } from "./voice"

type Phase = "idle" | "starting" | "recording" | "transcribing"
type PromptMode = "normal" | "shell"
/** What started the dictation, which also ends it. */
type Trigger = "shortcut" | "hold" | "tap"

/**
 * Input mode pushed from start to the text, so Enter and Escape reach this
 * plugin: Enter never sends the draft before the dictation is in it.
 */
const RECORDING_MODE = "media-dictate.recording"
/** How often to check whether a held key was released. */
const RELEASE_CHECK_MS = 50

interface VoiceChoice {
  readonly value: VoiceMode
  readonly title: string
  readonly description: string
}

/** What `/voice` offers for the dictation key called `name`. */
const voiceModes = (name: string, quiet: boolean): readonly VoiceChoice[] => [
  { value: "hold", title: `Mantener ${name}`, description: "habla mientras pulsas y suelta para insertar" },
  {
    value: "tap",
    title: `Tocar ${name}`,
    description: `${quiet ? "" : "con el prompt vacío, "}un toque empieza y otro termina`,
  },
  { value: "off", title: "Desactivar", description: quiet ? `${name} no dicta` : "Espacio solo escribe espacios" },
]

interface Options {
  /**
   * `media-dictate`: the `binary` option, else found on PATH or where the
   * installers put it. Options do not reach the plugin when OpenCode loads
   * it from `opencode.json`, so it must find the binary on its own.
   */
  readonly binary: string
  /** Key that starts and stops dictation. */
  readonly bind: string
  /** Key to hold or tap, as the user wrote it. */
  readonly key: string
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
    key: text("key") ?? "space",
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

/** The language of a dictation as the user reads it: `ru` is «ruso». */
function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(["es"], { type: "language" }).of(code)?.toLowerCase() ?? code
  } catch {
    return code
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
    /** The last words heard, while they are said. Only to be seen. */
    const [heard, setHeard] = createSignal("")
    // Which mode the visible prompt is in, as its footer slot reports it. In
    // shell mode the draft is a command, and Enter would run the dictation.
    const [promptMode, setPromptMode] = createSignal<PromptMode>("normal")
    // Kept across sessions, and shared by the OpenCode windows that are open.
    const [voice, setVoice] = context.storage.store<{ mode: VoiceMode; used: boolean }>("voice", {
      initial: { mode: "hold", used: false },
    })
    const key = dictationKey(options.key) ?? "space"
    const name = keyName(key)
    const talk = new DictationKey(key)
    const modes = voiceModes(name, talk.quiet)
    let popMode: (() => void) | undefined
    let ticker: ReturnType<typeof setInterval> | undefined
    let releaseCheck: ReturnType<typeof setInterval> | undefined
    /** The dictation in progress; events for any other are stale. */
    let current: string | undefined
    let counter = 0
    const [trigger, setTrigger] = createSignal<Trigger>("shortcut")
    /** The key is held for a dictation that waits for the text of the one before. */
    let queued = false
    /** The prompt the dictation started from. */
    let target: (Editor & { readonly isDestroyed: boolean }) | null = null

    const toast = (message: string, variant: "info" | "success" | "error" = "info") =>
      context.ui.toast.show({ title: "Dictado", message, variant, duration: variant === "error" ? 6000 : 3000 })

    const stopTicker = () => {
      if (ticker !== undefined) clearInterval(ticker)
      ticker = undefined
    }

    const stopReleaseCheck = () => {
      if (releaseCheck !== undefined) clearInterval(releaseCheck)
      releaseCheck = undefined
    }

    /**
     * The prompt's editor, if it is what the user types into: not under a
     * dialog, whose own input would have the focus.
     */
    const promptEditor = () => {
      const mode = context.keymap.mode.current()
      return mode === "base" || mode === RECORDING_MODE ? context.renderer.currentFocusedEditor : null
    }

    /** Back to idle: leaves the recording mode and forgets the dictation. */
    const finish = () => {
      current = undefined
      queued = false
      setHeard("")
      popMode?.()
      popMode = undefined
      stopTicker()
      stopReleaseCheck()
      setPhase("idle")
    }

    const deliver = (text: string, language: string | undefined, warnings: readonly string[]) => {
      if (warnings.length > 0) toast(warnings.join(". "))
      if (text.trim() === "") {
        toast("No se detectó voz: no se inserta nada")
        return
      }
      if (promptMode() === "shell") {
        toast("El prompt ha pasado a modo shell: no se inserta el dictado", "error")
        return
      }
      // The prompt it started from, even under a dialog; the one on screen if
      // the user has gone to another session meanwhile.
      const editor = target && !target.isDestroyed ? target : promptEditor()
      if (!editor) {
        toast("No hay un prompt a la vista: no se insertó el dictado", "error")
        return
      }
      insertDictation(editor, text)
      toast(language ? `Texto insertado · ${languageName(language)}` : "Texto insertado", "success")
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
        case "partial":
          setHeard(event.text)
          break
        case "processing":
          stopTicker()
          setPhase("transcribing")
          if (event.limitReached) toast("Se alcanzó el límite de grabación: transcribiendo")
          break
        case "final": {
          const next = queued
          finish()
          deliver(event.text, event.language, event.warnings)
          if (next) startHeld()
          break
        }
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

    const start = async (by: Trigger) => {
      if (promptMode() === "shell") {
        toast("El dictado no se usa en modo shell: sal con Esc y vuelve a intentarlo", "error")
        return
      }
      const id = `d${++counter}`
      current = id
      target = promptEditor()
      setTrigger(by)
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
      const { language, model, device } = options
      server.send({ type: "start", id, language, model, device, preview: true })
    }

    const stop = () => {
      if (phase() !== "recording" || current === undefined) return
      server.send({ type: "stop", id: current })
      stopTicker()
      setPhase("transcribing")
    }

    const cancel = (why = "Dictado cancelado") => {
      if (phase() === "idle") return
      const id = current
      finish()
      if (id !== undefined) server.send({ type: "cancel", id })
      toast(why)
    }

    const toggle = (by: Trigger) => {
      switch (phase()) {
        case "idle":
          void start(by)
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

    /** The key was released: the dictation it held ends. */
    const release = () => {
      stopReleaseCheck()
      if (queued) queued = false
      else if (phase() === "starting") cancel(`Muy corto: mantén ${name} mientras hablas`)
      else stop()
    }

    const awaitRelease = () => {
      stopReleaseCheck()
      let released = 0
      releaseCheck = setInterval(() => {
        // Twice in a row: after OpenCode was busy, this runs before the
        // repeats that arrived meanwhile are read.
        released = talk.released(performance.now()) ? released + 1 : 0
        if (released === 2) release()
      }, RELEASE_CHECK_MS)
    }

    const startHeld = () => {
      awaitRelease()
      void start("hold")
    }

    /** The first dictation with the key puts the hint in the footer away. */
    const markUsed = () => {
      if (!voice.used) setVoice((draft) => void (draft.used = true)).catch(() => {})
    }

    /** One press of the key, wherever it was. Returns whether it was for the dictation. */
    const onKey = (): boolean => {
      const press = talk.press(performance.now())
      // The key that dictates, or has just dictated, is still down. Whatever
      // has the focus by now, a permission request included, must not get it.
      if (press === "repeat") return true
      const editor = promptEditor()
      if (voice.mode === "off" || !editor) return false
      // Space is part of the command there. A key that types nothing goes on,
      // to be told why it does not dictate.
      if (promptMode() === "shell" && !talk.quiet) return false
      const tapped =
        voice.mode === "tap" &&
        (talk.quiet || editor.plainText === "" || (phase() === "recording" && trigger() === "tap"))
      if (tapped) {
        talk.takeTap()
        toggle("tap")
      } else if (press === "hold" && phase() === "idle") {
        talk.takeHold()
        eraseSpaces(editor, talk.typed)
        startHeld()
      } else if (press === "hold" && phase() === "transcribing") {
        talk.takeHold()
        eraseSpaces(editor, talk.typed)
        queued = true
        awaitRelease()
      } else {
        return false
      }
      markUsed()
      return true
    }

    /** {@link onKey} as a command: `false` lets the key through, also when it fails. */
    const keyCommand = (): void | false => {
      try {
        if (!onKey()) return false
      } catch {
        return false
      }
    }

    const setVoiceMode = (mode: VoiceMode) => {
      const chosen = modes.find((m) => m.value === mode)
      setVoice((draft) => void (draft.mode = mode)).then(
        () => toast(`Voz: ${chosen?.title.charAt(0).toLowerCase()}${chosen?.title.slice(1)} (${chosen?.description})`, "success"),
        (error: unknown) => toast(`No se pudo guardar el modo de voz: ${String(error)}`, "error"),
      )
    }

    /** `/voice hold`, `tap` or `off`; alone, or from the palette, it asks. */
    const chooseVoiceMode = async (input = "") => {
      const asked = input.trim().toLowerCase()
      if (isVoiceMode(asked)) {
        setVoiceMode(asked)
        return
      }
      if (asked !== "") {
        toast(`/voice ${asked} no existe: usa hold, tap u off`, "error")
        return
      }
      const mode = await context.ui.dialog.select<VoiceMode>({
        title: `Dictar con ${name}`,
        options: modes,
        current: voice.mode,
      })
      if (mode) setVoiceMode(mode)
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
          run: () => toggle("shortcut"),
        },
        {
          id: "media-dictate.voice",
          title: `Modo de voz: dictar con ${name}`,
          group: "Dictado",
          palette: true,
          slash: { name: "voice", arguments: true },
          run: chooseVoiceMode,
        },
      ],
    }))

    // Ahead of any other layer and in every mode: while the key dictates, its
    // repeats must not reach a dialog that opens meanwhile. All the rest of
    // the time it lets them through.
    context.keymap.layer(() => ({
      mode: "global",
      priority: 1_000,
      commands: [{ bind: key, run: keyCommand }],
    }))
    const onOtherKey = (event: { readonly name: string }) => {
      if (event.name !== "space") talk.interrupt()
    }
    context.renderer.keyInput.on("keypress", onOtherKey)

    context.keymap.layer(() => ({
      mode: RECORDING_MODE,
      commands: [
        // Only stops a recording: while the microphone opens or the text is
        // on its way, Enter does nothing rather than send the draft.
        { id: "media-dictate.stop", title: "Parar el dictado", bind: "return", run: stop },
        { id: "media-dictate.cancel", title: "Cancelar el dictado", bind: "escape", run: () => cancel() },
      ],
    }))

    const howToStop: Record<Trigger, string> = {
      shortcut: "Intro acaba",
      hold: "suelta para acabar",
      tap: `${name} acaba`,
    }
    const label = () => {
      switch (phase()) {
        case "starting":
          return "◌ abriendo micrófono…"
        case "recording":
          return `● REC ${clock(now() - startedAt())} · ${howToStop[trigger()]}`
        case "transcribing":
          return "transcribiendo…"
        default:
          // Until it is used for the first time, or turned off.
          if (voice.used || voice.mode === "off" || promptMode() === "shell") return ""
          return `${voice.mode === "hold" ? "mantén" : "toca"} ${name} para dictar`
      }
    }
    // One line whatever the width, or the screen would jump as it changes: a
    // second part that does not fit wraps out of sight.
    const removeStatus = context.ui.slot({
      append: "prompt.footer.status",
      render: (props) => {
        createEffect(() => setPromptMode(props.mode))
        return (
          <Show when={label()}>
            <box flexDirection="row" flexWrap="wrap" flexShrink={1} height={1} overflow="hidden">
              <text wrapMode="none" fg={context.theme.text.base}>
                {label()}
              </text>
              <Show when={phase() !== "idle"}>
                <text wrapMode="none" fg={context.theme.text.base}>
                  {" · Esc cancela"}
                </text>
              </Show>
            </box>
          </Show>
        )
      },
    })

    // The words take the whole footer: by then its hints have been read, and
    // there is no room for both.
    const footerWithWords = () => {
      const [room, setRoom] = createSignal(0)
      return context.ui.slot({
        replace: "prompt.footer",
        render: (props) => {
          createEffect(() => setPromptMode(props.mode))
          return (
            <box flexDirection="row" height={1} width="100%" overflow="hidden" paddingLeft={2} paddingRight={1}>
              <text wrapMode="none" flexShrink={0} fg={context.theme.text.base}>
                {phase() === "recording" ? `● ${clock(now() - startedAt())}  ` : "transcribiendo…  "}
              </text>
              <box
                flexGrow={1}
                flexShrink={1}
                height={1}
                overflow="hidden"
                onSizeChange={function (this: { readonly width: number }) {
                  setRoom(this.width)
                }}
              >
                <text wrapMode="none" fg={context.theme.text.muted}>
                  {lastWords(heard(), room())}
                </text>
              </box>
            </box>
          )
        },
      })
    }
    let removeWords: (() => void) | undefined
    createEffect(() => {
      if (heard() !== "") {
        removeWords ??= footerWithWords()
      } else {
        removeWords?.()
        removeWords = undefined
      }
    })

    if (dictationKey(options.key) === undefined) {
      toast(`La opción "key" no admite «${options.key}»: usa space o una tecla de función, como f8`, "error")
    }

    return () => {
      finish()
      context.renderer.keyInput.off("keypress", onOtherKey)
      server.dispose()
      removeStatus()
      removeWords?.()
    }
  },
})
