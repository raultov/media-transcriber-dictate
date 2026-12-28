/** @jsxImportSource @opentui/solid */
/**
 * Dictation into the OpenCode prompt, transcribed on this machine by
 * `media-dictate`. Nothing is sent: the text lands in the draft and the user
 * presses Enter.
 *
 * Holding Space records, or tapping it, as `/voice` says, or another key the
 * user chose; a shortcut starts and stops too. The plugin talks to
 * `media-dictate serve`, started the first time the user dictates. The
 * microphone only opens on `start`, and the footer shows «● REC» once it
 * really is open. The words go to the prompt as they are said, dimmed until
 * the final text takes their place. A while after OpenCode starts,
 * `media-dictate` makes sure the GPU is ready.
 */
import { Plugin } from "@opencode/plugin/tui"
import type { DialogSelectOptions } from "@opencode/plugin/tui/context"
import type { EditBufferRenderable } from "@opentui/core"
import { Show, createEffect, createSignal } from "solid-js"
import { findBinary } from "./binary.js"
import { type LiveEditor, LiveText, eraseSpaces, insertDictation } from "./draft"
import { PLUGIN_ID } from "./id"
import { type Languages, languages, namesOf, separate } from "./languages"
import { lastWords } from "./live"
import { type Model, downloadModel, findModel, listModels, showsLiveWords, sizeLabel, traits, warmUp } from "./models"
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
/** When to see to the GPU: once OpenCode is up, and before anyone dictates. */
const WARM_UP_AFTER_MS = 3_000

interface VoiceChoice {
  readonly value: VoiceMode
  readonly title: string
  readonly description: string
}

/** What `/voice` offers for the dictation key called `name`. */
const voiceModes = (name: string, quiet: boolean): readonly VoiceChoice[] => [
  { value: "hold", title: `Hold ${name}`, description: "speak while you hold it, release to insert" },
  {
    value: "tap",
    title: `Tap ${name}`,
    description: `${quiet ? "" : "on an empty prompt, "}one tap starts and another stops`,
  },
  { value: "off", title: "Off", description: quiet ? `${name} does not dictate` : "Space only types spaces" },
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
      return "Another program is using the microphone"
    case "DEVICE_LOST":
      return "The microphone was lost while recording; nothing was inserted"
    // Only before 0.6.0, which goes on.
    case "AUDIO_OVERRUN":
      return "Some audio was lost while recording; nothing was inserted. Update media-dictate, which no longer gives up"
    default:
      return message
  }
}

/** Why the server could not start, and what to do about it. */
function startFailure(binary: string, error: unknown): string {
  if (error instanceof Error && "code" in error && error.code === "ENOENT") {
    return `${binary} was not found (ENOENT): install media-dictate or set the "binary" option of the plugin`
  }
  return error instanceof Error ? error.message : String(error)
}

/** The language of a dictation as the user reads it: `ru` is «Russian». */
function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(["en"], { type: "language" }).of(code) ?? code
  } catch {
    return code
  }
}

/** Whether words that change can be shown in `editor`, as they can in the prompt. */
const showsLiveText = (editor: EditBufferRenderable): editor is EditBufferRenderable & LiveEditor => "extmarks" in editor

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
    /** The words so far, when they cannot be shown in the prompt but in the footer. */
    const [heard, setHeard] = createSignal("")
    // Which mode the visible prompt is in, as its footer slot reports it. In
    // shell mode the draft is a command, and Enter would run the dictation.
    const [promptMode, setPromptMode] = createSignal<PromptMode>("normal")
    // Kept across sessions, and shared by the OpenCode windows that are open.
    const [voice, setVoice] = context.storage.store<{ mode: VoiceMode; used: boolean }>("voice", {
      initial: { mode: "hold", used: false },
    })
    // The model picked here goes before the settings of media-dictate, and an
    // empty one leaves it to them.
    const [choice, setChoice] = context.storage.store<{ model: string }>("model", { initial: { model: "" } })
    /** The model to ask for; undefined for the one in the settings of media-dictate. */
    const model = () => choice.model || options.model
    /** The model being downloaded. */
    const [downloading, setDownloading] = createSignal<string>()
    /** The last model picked, while it is not in use yet. */
    let picked: string | undefined
    /** The language of the last dictation that left no doubt about it. */
    let previousLanguage: string | undefined
    // Every language heard without a doubt, to suggest naming them once.
    const [spoken, setSpoken] = context.storage.store<{ codes: string[]; told: boolean }>("spoken", {
      initial: { codes: [], told: false },
    })
    /** Whether this OpenCode has seen to that. */
    let suggested = false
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
    let target: EditBufferRenderable | null = null
    /** Its words in the prompt, while they are said. */
    let live: LiveText | undefined

    const toast = (
      message: string,
      variant: "info" | "success" | "warning" | "error" = "info",
      duration = variant === "error" || variant === "warning" ? 6000 : 3000,
    ) => context.ui.toast.show({ title: "Dictation", message, variant, duration })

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

    /**
     * The prompt the dictation goes to: the one it started from, even under a
     * dialog, or the one on screen if the user has gone to another session
     * meanwhile.
     */
    const destination = () => (target && !target.isDestroyed ? target : promptEditor())

    /** The words in the prompt, unless it is gone and they with it. */
    const wordsThere = () => (live?.isGone ? undefined : live)

    /** The cursor shows where the words go, in another colour until they are final. */
    const colorCursor = (dictating: boolean) => {
      const editor = destination()
      const { text } = context.theme
      if (editor) editor.cursorColor = dictating ? text.feedback.error.base : text.base
    }

    /** Back to idle: leaves the recording mode and forgets the dictation. */
    const finish = () => {
      colorCursor(false)
      live = undefined
      current = undefined
      queued = false
      setHeard("")
      popMode?.()
      popMode = undefined
      stopTicker()
      stopReleaseCheck()
      setPhase("idle")
    }

    /** The dictation failed. What was heard until then is better than nothing. */
    const fail = (why: string, ifNothing = "") => {
      const kept = wordsThere()?.keep() ?? false
      finish()
      toast(why + (kept ? ". The words heard until then stay in the prompt" : ifNothing), "error")
    }

    /** The words so far go to the prompt, or to the footer if that cannot be. */
    const onWords = (text: string) => {
      const editor = destination()
      // A media-dictate before 0.6.0 only sends the last ones.
      if (!server.can("whole-preview") || promptMode() === "shell" || !editor || !showsLiveText(editor)) {
        setHeard(text)
        return
      }
      if (!live?.isIn(editor)) {
        const dimmed = () => editor.syntaxStyle?.registerStyle("media-dictate", { fg: context.theme.text.muted })
        live = new LiveText(editor, dimmed)
        // It may be another prompt than the one it started from.
        colorCursor(true)
      }
      live.show(text)
    }

    /** The text, in place of the words that are `there`. */
    const deliver = (
      text: string,
      language: string | undefined,
      warnings: readonly string[],
      there: LiveText | undefined,
    ) => {
      // All in one toast: another would take its place at once.
      const tell = (outcome: string, variant: "info" | "success") =>
        warnings.length === 0 ? toast(outcome, variant) : toast([outcome, ...warnings].join("\n"), "warning")
      if (text.trim() === "") {
        there?.remove()
        tell("No speech detected: nothing was inserted", "info")
        return
      }
      if (promptMode() === "shell") {
        there?.remove()
        toast("The prompt is in shell mode now: the dictation was not inserted", "error")
        return
      }
      const editor = destination()
      if (!editor) {
        toast("No prompt on screen: the dictation was not inserted", "error")
        return
      }
      if (!there?.isIn(editor)) {
        insertDictation(editor, text)
      } else if (!there.settle(text)) {
        tell("You changed the words meanwhile: they stay as you left them", "info")
        return
      }
      tell(language ? `Text inserted · ${languageName(language)}` : "Text inserted", "success")
    }

    /**
     * Tells whoever dictates in several languages, once, that naming them
     * makes the first dictation in each one better.
     */
    const suggestLanguages = async (codes: readonly string[]) => {
      suggested = true
      // Rejected by a media-dictate before 0.5.0, where there is no such thing.
      const { chosen, known } = await languages(options.binary)
      await setSpoken((draft) => void (draft.told = true))
      if (chosen.length > 0) return
      const names = namesOf(codes, known)
      toast(`You dictate in ${names}: name them with /voice languages and they will be told apart better`, "info", 10_000)
    }

    /** A dictation was in this language, without a doubt. */
    const onLanguage = (code: string) => {
      previousLanguage = code
      if (spoken.told || suggested || options.language !== undefined) return
      const codes = [...new Set([...spoken.codes, code])]
      if (codes.length > spoken.codes.length) setSpoken((draft) => void (draft.codes = codes)).catch(() => {})
      if (codes.length > 1) suggestLanguages(codes).catch(() => {})
    }

    const onEvent = (event: DictationEvent) => {
      if (event.id !== current) return
      switch (event.type) {
        case "recording":
          setStartedAt(Date.now())
          setNow(Date.now())
          ticker = setInterval(() => setNow(Date.now()), 250)
          setPhase("recording")
          colorCursor(true)
          break
        case "partial":
          onWords(event.text)
          break
        case "processing":
          stopTicker()
          setPhase("transcribing")
          if (event.limitReached) toast("Recording limit reached: transcribing")
          break
        case "final": {
          const next = queued
          const there = wordsThere()
          finish()
          deliver(event.text, event.language, event.warnings, there)
          if (event.languageCertain && event.language) onLanguage(event.language)
          if (next) startHeld()
          break
        }
        case "cancelled":
          finish()
          break
        case "error":
          fail(describe(event.code, event.message))
          break
      }
    }

    const server = new DictationServer(options.binary, onEvent, (reason) => {
      if (phase() === "idle") return
      fail(`media-dictate stopped (${reason})`, "; nothing was inserted")
    })

    const start = async (by: Trigger) => {
      if (promptMode() === "shell") {
        toast("Dictation does not work in shell mode: leave it with Esc and try again", "error")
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
      const { language, device } = options
      const asked = model()
      const preview = server.can("paced-preview") || asked === undefined || showsLiveWords(asked)
      server.send({
        type: "start",
        id,
        language,
        model: asked,
        device,
        preview,
        previous_language: previousLanguage,
      })
    }

    const stop = () => {
      if (phase() !== "recording" || current === undefined) return
      server.send({ type: "stop", id: current })
      stopTicker()
      setPhase("transcribing")
    }

    const cancel = (why = "Dictation cancelled") => {
      if (phase() === "idle") return
      const id = current
      wordsThere()?.remove()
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
          toast("Opening the microphone…")
          break
        case "transcribing":
          toast("Transcribing…")
          break
      }
    }

    /** The key was released: the dictation it held ends. */
    const release = () => {
      stopReleaseCheck()
      if (queued) queued = false
      else if (phase() === "starting") cancel(`Too short: hold ${name} while you speak`)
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
        () => toast(`Voice: ${chosen?.title.charAt(0).toLowerCase()}${chosen?.title.slice(1)} (${chosen?.description})`, "success"),
        (error: unknown) => toast(`The voice mode could not be saved: ${String(error)}`, "error"),
      )
    }

    /** A choice in a wide dialog, or the longest rows would be cut. */
    const ask = <Value,>(options: DialogSelectOptions<Value>): Promise<Value | undefined> => {
      const answer = context.ui.dialog.select(options)
      context.ui.dialog.set({ size: "large" })
      return answer
    }

    const useModel = (chosen: string, instead: string | undefined) => {
      picked = undefined
      const what = chosen === "" ? `${instead ?? "the one"} (from the settings)` : chosen
      setChoice((draft) => void (draft.model = chosen)).then(
        () => {
          toast(`Model: ${what}`, "success")
          warmUp(options.binary, model())
        },
        (error: unknown) => toast(`The model could not be saved: ${String(error)}`, "error"),
      )
    }

    /** Asks, and downloads the model. Returns whether it is there, and still wanted. */
    const fetchModel = async ({ name: wanted, size }: Model): Promise<boolean> => {
      if (downloading() !== undefined) {
        toast(`Still downloading ${downloading()}: wait for it to end`, "error")
        return false
      }
      const agreed = await context.ui.dialog.confirm({
        title: `Download ${wanted}?`,
        message: `${sizeLabel(size)} from Hugging Face, only once. You can go on dictating meanwhile.`,
        label: { confirm: "Download", cancel: "Cancel" },
      })
      if (!agreed) return false
      picked = wanted
      setDownloading(wanted)
      try {
        await downloadModel(options.binary, wanted)
      } catch (error) {
        toast(`${wanted} was not downloaded: ${startFailure(options.binary, error)}`, "error")
        return false
      } finally {
        setDownloading(undefined)
      }
      if (picked === wanted) return true
      toast(`${wanted} is installed`, "success")
      return false
    }

    /** `/voice model`, with a name, `default`, or nothing to be asked. */
    const chooseModel = async (asked = "") => {
      const models = await listModels(options.binary).catch((error: unknown) => {
        toast(startFailure(options.binary, error), "error")
      })
      if (!models) return
      const instead = options.model ?? models.inSettings
      const gpu = models.known.some((known) => known.onGpu)
      let chosen: string | undefined
      if (asked === "") {
        chosen = await ask({
          title: "Dictation model",
          options: [
            ...models.known.map(({ name: title, size, installed, onGpu }) => ({
              value: title,
              title,
              description: traits(title, gpu),
              footer: installed ? `installed${onGpu ? ", on the GPU" : ""}` : `download, ${sizeLabel(size)}`,
            })),
            { value: "", title: "Default", description: `${instead ?? "the one"}, from the settings` },
          ],
          current: choice.model,
        })
      } else {
        chosen = asked === "default" ? "" : findModel(models.known, asked)?.name
        if (chosen === undefined) {
          const names = models.known.map((known) => known.name).join(", ")
          toast(`There is no model ${asked}: use ${names} or default`, "error")
        }
      }
      if (chosen === undefined) return
      const missing = models.known.find((known) => known.name === chosen && !known.installed)
      if (missing && !(await fetchModel(missing))) return
      useModel(chosen, instead)
    }

    /**
     * Asks for the languages, one at a time and those in the settings first.
     * Returns undefined if the user leaves.
     */
    const askLanguages = async ({ chosen, known }: Languages): Promise<readonly string[] | undefined> => {
      const wanted: string[] = []
      for (;;) {
        const isFirst = wanted.length === 0
        const answer = await ask({
          title: isFirst ? "Your mother tongue, or the only language you dictate in" : "Another language you dictate in",
          options: [
            isFirst
              ? { value: "any", title: "Any language", description: "detected among all, with more mistakes" }
              : { value: "", title: "No more", description: `only ${namesOf(wanted, known)}` },
            ...known
              .filter(({ code }) => !wanted.includes(code))
              .map(({ code, name: title }) => ({ value: code, title, footer: code })),
          ],
          current: chosen.find((code) => !wanted.includes(code)) ?? (isFirst ? "any" : ""),
        })
        if (answer === undefined) return undefined
        if (answer === "") return wanted
        wanted.push(answer)
        if (answer === "any") return wanted
      }
    }

    /** `/voice languages`, with them, the mother tongue first, with `any`, or with nothing to be asked. */
    const chooseLanguages = async (asked = "") => {
      if (options.language !== undefined) {
        toast(`The "language" option of the plugin says ${options.language}: change it there`, "error")
        return
      }
      try {
        const wanted = asked === "" ? await askLanguages(await languages(options.binary)) : separate(asked)
        if (!wanted) return
        const { chosen, known } = await languages(options.binary, wanted)
        toast(`Languages: ${chosen.length > 0 ? namesOf(chosen, known) : "any"}`, "success")
      } catch (error) {
        toast(startFailure(options.binary, error), "error")
      }
    }

    /**
     * `/voice hold`, `tap` or `off`; alone, or from the palette, it asks.
     * `/voice model` and `/voice languages` are about those instead.
     */
    const chooseVoiceMode = async (input = "") => {
      const asked = input.trim().toLowerCase()
      const [first, ...rest] = asked.split(/\s+/)
      if (first === "model") return chooseModel(rest.join(" "))
      if (first === "languages" || first === "language") return chooseLanguages(rest.join(" "))
      if (isVoiceMode(asked)) {
        setVoiceMode(asked)
        return
      }
      if (asked !== "") {
        toast(`/voice ${asked} does not exist: use hold, tap, off, model or languages`, "error")
        return
      }
      const mode = await ask<VoiceMode>({
        title: `Dictate with ${name}`,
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
          title: "Dictate",
          group: "Dictation",
          bind: options.bind,
          palette: true,
          slash: { name: "dictate" },
          run: () => toggle("shortcut"),
        },
        {
          id: "media-dictate.voice",
          title: `Voice mode: dictate with ${name}`,
          group: "Dictation",
          palette: true,
          slash: { name: "voice", arguments: true },
          run: chooseVoiceMode,
        },
        {
          id: "media-dictate.model",
          title: "Dictation model",
          group: "Dictation",
          palette: true,
          run: () => chooseModel(),
        },
        {
          id: "media-dictate.languages",
          title: "Dictation languages",
          group: "Dictation",
          palette: true,
          run: () => chooseLanguages(),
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
        { id: "media-dictate.stop", title: "Stop the dictation", bind: "return", run: stop },
        { id: "media-dictate.cancel", title: "Cancel the dictation", bind: "escape", run: () => cancel() },
      ],
    }))

    const howToStop: Record<Trigger, string> = {
      shortcut: "Enter stops",
      hold: "release to stop",
      tap: `${name} stops`,
    }
    const label = () => {
      switch (phase()) {
        case "starting":
          return "◌ opening microphone…"
        case "recording":
          return `● REC ${clock(now() - startedAt())} · ${howToStop[trigger()]}`
        case "transcribing":
          return "transcribing…"
        default:
          if (downloading() !== undefined) return `↓ downloading ${downloading()}…`
          // Until it is used for the first time, or turned off.
          if (voice.used || voice.mode === "off" || promptMode() === "shell") return ""
          return `${voice.mode === "hold" ? "hold" : "tap"} ${name} to dictate`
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
                  {" · Esc cancels"}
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
                {phase() === "recording" ? `● ${clock(now() - startedAt())}  ` : "transcribing…  "}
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

    const warmUpLater = setTimeout(() => warmUp(options.binary, model()), WARM_UP_AFTER_MS)

    if (dictationKey(options.key) === undefined) {
      toast(`The "key" option does not take "${options.key}": use space or a function key, such as f8`, "error")
    }

    return () => {
      clearTimeout(warmUpLater)
      wordsThere()?.keep()
      finish()
      context.renderer.keyInput.off("keypress", onOtherKey)
      server.dispose()
      removeStatus()
      removeWords?.()
    }
  },
})
