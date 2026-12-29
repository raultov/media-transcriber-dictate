/**
 * A dictation, from the key to the text in the prompt. The microphone only
 * opens on `start`, and the line under the prompt says «● REC» once it really
 * is open. Nothing is sent: until the text is in the prompt Enter does not
 * send the draft, and after that it is the user who presses it.
 */
import type {
  ClientKeyEvent,
  EngineInterface,
  PluginOptions,
  PromptEditInput,
  PromptEditResult,
  Timer,
  UiKeyInput,
  UiKeyResult,
} from "claude-code"
import { NOT_INSTALLED, findBinary } from "./binary.ts"
import { languages, warmUp } from "./program.ts"
import {
  eraseSpaces,
  isLate,
  isPromptEmpty,
  keepWords,
  lostDraft,
  needsEdit,
  onPromptEdit,
  putBack,
  rememberDraft,
  removeWords,
  settleWords,
  showWords,
  undoDictation,
} from "./prompt.ts"
import { type DictationEvent, endServer, send, serverCan, startServer } from "./server.ts"
import { DictationKey, type Press, type VoiceMode, dictationKey, isVoiceMode, keyName } from "./shared/key.ts"
import { namesOf } from "./shared/languages.ts"
import { showsLiveWords } from "./shared/models.ts"
import { clock, describe, languageName, messageOf } from "./shared/text.ts"

type Phase = "idle" | "starting" | "recording" | "transcribing"
/** What started the dictation, which also ends it. */
type Trigger = "command" | "hold" | "tap"

/** How often to check whether a held key was released. */
const RELEASE_CHECK_MS = 50
/** How often the time that has been recorded is drawn. */
const CLOCK_MS = 250
/** When to see to the GPU: once Claude Code is up, and before anyone dictates. */
const WARM_UP_AFTER_MS = 3_000
/** How long a message shows, in milliseconds: what happened, what to do about it, and what may be done. */
const SHOWS = { brief: 3_000, long: 7_000, longest: 10_000 } as const
/** The option of the plugin that leaves the model to media-dictate. */
export const FROM_SETTINGS = "from the settings"
/** The modifiers that `ui.key` tells, in the order in which {@link nameOf} has them. */
const MODIFIERS = ["ctrl", "alt", "shift"]

let mode: VoiceMode = "hold"
/** The model to ask for; undefined for the one in the settings of media-dictate. */
let model: string | undefined
let configuredBinary = ""
let foundBinary: string | undefined
/** The option of the key, if it is no key that can dictate. */
let wrongKey: string | undefined

let phase: Phase = "idle"
let trigger: Trigger = "command"
/** The dictation in progress; events for any other are stale. */
let current: string | undefined
let counter = 0
let startedAt = 0
let ticker: Timer | undefined
let releaseCheck: Timer | undefined
/** The key is held for a dictation that waits for the text of the one before. */
let queued = false
/** In shell mode the draft is a command, and Enter would run the dictation. */
let inShell = false

/** The key that dictates: Space, or a function key. */
let talk = new DictationKey()
let talkName = "Space"
/** Whether Claude Code's own voice mode uses it too, as it does with Space unless the user changes it. */
let isClaudes = true
/** How many spaces it has typed in a row, as the prompt tells it. */
let typed = 0
/** A key was made into the edit that comes next, for what waits for one. */
let isBringing = false

/** Whether the key has ever dictated: until then, a hint says that it does. */
let isUsed = true
/** What the line under the prompt says when nobody dictates, such as a download. */
let notice: string | undefined
/** The language of the last dictation that left no doubt about it. */
let previousLanguage: string | undefined
/** Every language heard without a doubt, to suggest naming them once. */
let spoken: { readonly codes: readonly string[]; readonly told: boolean } = { codes: [], told: false }

/** Reads the options of the plugin. Returns the key that dictates, for `ui.key` to look for it. */
export function configure(options: PluginOptions): string {
  const text = (name: string): string => (typeof options[name] === "string" ? options[name].trim() : "")
  const asked = text("mode")
  mode = isVoiceMode(asked) ? asked : "hold"
  const named = text("model")
  model = named === "" || named === FROM_SETTINGS ? undefined : named
  configuredBinary = text("binary")
  return chooseKey(text("key") || "space")
}

/** Makes `asked` the key that dictates, or Space if it cannot be. Returns its name without modifiers. */
function chooseKey(asked: string): string {
  const [name, ...modifiers] = (dictationKey(asked) ?? "").split("+").reverse()
  if (!name || modifiers.some((modifier) => !MODIFIERS.includes(modifier))) {
    wrongKey = asked
    return chooseKey("space")
  }
  talkName = keyName([...MODIFIERS.filter((modifier) => modifiers.includes(modifier)), name].join("+"))
  isClaudes = name === "space"
  talk = new DictationKey(!isClaudes)
  return name
}

/** The key that dictates, as the user reads it, and whether it types nothing. */
export const talkKey = (): { readonly name: string; readonly quiet: boolean } => ({ name: talkName, quiet: talk.quiet })

/** The model in the options of the plugin. */
export const chosenModel = (): string | undefined => model

/** Where media-dictate is. It is looked for again if it was not there: it may be by now. */
export async function binary($: EngineInterface): Promise<string> {
  foundBinary ??= await findBinary($, configuredBinary)
  if (foundBinary === undefined) throw new Error(NOT_INSTALLED)
  return foundBinary
}

/** A person has the prompt: reads what is kept between sessions, and sees to the GPU. */
export async function welcome($: EngineInterface): Promise<void> {
  isUsed = (await $.store.get("used")) === true
  const heard = (await $.store.get("spoken")) as typeof spoken | undefined
  if (Array.isArray(heard?.codes)) spoken = heard
  draw($)
  if (wrongKey !== undefined) {
    tell($, `The dictation key cannot be "${wrongKey}": use space or a function key, such as f8`, "long")
  }
  $.clock.after(WARM_UP_AFTER_MS, () => {
    binary($).then((found) => warmUp($, found, model), () => {})
  })
}

/** Ends the program with the session. */
export function farewell($: EngineInterface): void {
  current = undefined
  endServer($)
}

/** Tells the user something that needs no answer. */
export function tell($: EngineInterface, message: string, length: keyof typeof SHOWS = "brief"): void {
  $.ui.toast(message, { timeoutMs: SHOWS[length] })
}

/** Why media-dictate could not run, and what to do about it. */
export function whyNot(message: string): string {
  if (!message.includes("ENOENT")) return message
  return configuredBinary === "" ? NOT_INSTALLED : `${configuredBinary} was not found: change it in /config`
}

/** Changes what the line under the prompt says when nobody dictates. */
export function setNotice($: EngineInterface, text: string | undefined): void {
  notice = text
  draw($)
}

function draw($: EngineInterface): void {
  $.ui.invalidate("ui.render")
}

function enter($: EngineInterface, next: Phase): void {
  phase = next
  ticker?.cancel()
  ticker = next === "recording" ? $.clock.every(CLOCK_MS, () => draw($)) : undefined
  draw($)
}

/** Back to idle: forgets the dictation, but not its words, which someone has to see to. */
function finish($: EngineInterface): void {
  current = undefined
  queued = false
  stopWatching()
  enter($, "idle")
}

export const isDictating = (): boolean => phase !== "idle"

/** What the line under the prompt says while someone dictates, with a mark that shows the microphone is open. */
export function status(): { readonly mark: string; readonly text: string } | undefined {
  switch (phase) {
    case "starting":
      return { mark: "", text: "◌ opening microphone… · Esc cancels" }
    case "recording": {
      const how = { command: "Enter stops", hold: "release to stop", tap: `${talkName} stops` }[trigger]
      return { mark: "● REC", text: ` ${clock(Date.now() - startedAt)} · ${how} · Esc cancels` }
    }
    case "transcribing":
      return { mark: "", text: `${isLate() ? "Enter inserts the text" : "transcribing…"} · Esc cancels` }
    default:
      return undefined
  }
}

/** And what it adds to its own the rest of the time. */
export function hint(): string | undefined {
  if (notice !== undefined) return notice
  if (isUsed || mode === "off" || inShell) return undefined
  return mode === "hold" ? `hold ${talkName} to dictate` : `tap ${talkName} to dictate`
}

export function setShell(isShell: boolean): void {
  inShell = isShell
}

/** Whether Claude Code's own voice mode is on, which sends the audio away. */
async function claudeListens($: EngineInterface): Promise<boolean> {
  const [voice, before, commands] = await Promise.all([
    $.settings.read({ key: "voice" }),
    $.settings.read({ key: "voiceEnabled" }),
    $.command.list(),
  ])
  const isOn = (voice as { readonly enabled?: unknown } | undefined)?.enabled ?? before
  // Only listed for whoever can use it.
  return isOn === true && commands.some(({ name, source }) => name === "voice" && source === "builtin")
}

async function start($: EngineInterface, by: Trigger): Promise<void> {
  if (inShell) {
    tell($, "Dictation does not work in shell mode: leave it with Esc and try again", "long")
    return
  }
  const id = `d${++counter}`
  current = id
  trigger = by
  enter($, "starting")
  rememberDraft($).catch(() => {})
  try {
    // It gets the first spaces, and listens too.
    if (by === "hold" && isClaudes && (await claudeListens($))) {
      throw new Error(`Claude Code's own voice mode uses ${talkName} too: turn it off with /voice off, or this one with /dictate off`)
    }
    await startServer($, await binary($), {
      onEvent: (event) => onEvent($, event),
      onExit: (reason) => {
        if (phase !== "idle") fail($, `media-dictate stopped (${reason})`, "; nothing was inserted")
      },
    })
  } catch (error) {
    // It may not be there any more.
    foundBinary = undefined
    if (current !== id) return
    finish($)
    tell($, whyNot(messageOf(error)), "long")
    return
  }
  // Cancelled while the server started.
  if (current !== id) return
  send($, {
    type: "start",
    id,
    model,
    preview: serverCan("whole-preview") && (serverCan("paced-preview") || model === undefined || showsLiveWords(model)),
    previous_language: previousLanguage,
  })
}

function stop($: EngineInterface): void {
  if (phase !== "recording" || current === undefined) return
  send($, { type: "stop", id: current })
  enter($, "transcribing")
}

function cancel($: EngineInterface, why = "Dictation cancelled"): void {
  const id = current
  finish($)
  if (id !== undefined) send($, { type: "cancel", id })
  removeWords($).catch(() => {})
  tell($, why)
}

/** The dictation failed. What was heard until then is better than nothing. */
function fail($: EngineInterface, why: string, ifNothing = ""): void {
  finish($)
  const say = (kept: boolean) =>
    tell($, why + (kept ? ". The words heard until then stay in the prompt" : ifNothing), "long")
  keepWords($).then(say, () => say(false))
}

export function toggle($: EngineInterface, by: Trigger): void {
  switch (phase) {
    case "idle":
      void start($, by)
      break
    case "recording":
      stop($)
      break
    case "starting":
      tell($, "Opening the microphone…")
      break
    case "transcribing":
      tell($, "Transcribing…")
      break
  }
}

function onEvent($: EngineInterface, event: DictationEvent): void {
  const { id } = event
  if (id !== current) return
  switch (event.type) {
    case "recording":
      startedAt = Date.now()
      enter($, "recording")
      break
    case "partial":
      showWords($, event.text, () => current === id && phase === "recording" && !inShell).catch(() => {})
      break
    case "processing":
      enter($, "transcribing")
      if (event.limitReached) tell($, "Recording limit reached: transcribing")
      break
    case "final":
      onFinal($, event).catch((error: unknown) => fail($, messageOf(error)))
      break
    case "cancelled":
      finish($)
      removeWords($).catch(() => {})
      break
    case "error":
      fail($, describe(event.code, event.message))
      break
  }
}

async function onFinal($: EngineInterface, event: DictationEvent & { readonly type: "final" }): Promise<void> {
  const { id, text, language, warnings } = event
  const outcome = await settleWords($, inShell ? "" : text, () => current === id, () => draw($))
  if (outcome === "unwanted" || current !== id) return
  const next = queued
  finish($)
  // All in one message: another would hide it.
  const about = (message: string) => tell($, [message, ...warnings].join(". "), warnings.length > 0 ? "long" : "brief")
  if (inShell) tell($, "The prompt is in shell mode now: the dictation was not inserted", "long")
  else if (outcome === "changed") about("You changed the words meanwhile: they stay as you left them")
  else if (outcome === "refused") tell($, "Another plugin kept the dictation out of the prompt", "long")
  else if (text.trim() === "") about("No speech detected: nothing was inserted")
  else about(language ? `Text inserted · ${languageName(language)}` : "Text inserted")
  if (event.languageCertain && language) onLanguage($, language)
  if (next) startHeld($)
}

/** A dictation was in this language, without a doubt. */
function onLanguage($: EngineInterface, code: string): void {
  previousLanguage = code
  if (spoken.told || spoken.codes.includes(code)) return
  spoken = { ...spoken, codes: [...spoken.codes, code] }
  $.store.set("spoken", spoken).catch(() => {})
  if (spoken.codes.length > 1) suggestLanguages($).catch(() => {})
}

/**
 * Tells whoever dictates in several languages, once, that naming them makes
 * the first dictation in each one better.
 */
async function suggestLanguages($: EngineInterface): Promise<void> {
  // Rejected by a media-dictate before 0.5.0, where there is no such thing.
  const { chosen, known } = await languages($, await binary($))
  spoken = { ...spoken, told: true }
  await $.store.set("spoken", spoken)
  if (chosen.length > 0) return
  const names = namesOf(spoken.codes, known)
  tell($, `You dictate in ${names}: name them with /dictate languages and they will be told apart better`, "longest")
}

/** The key was released: the dictation it held ends. */
function release($: EngineInterface): void {
  stopWatching()
  if (queued) queued = false
  else if (phase === "starting") cancel($, `Too short: hold ${talkName} while you speak`)
  else stop($)
}

function stopWatching(): void {
  releaseCheck?.cancel()
  releaseCheck = undefined
}

function watchKey($: EngineInterface): void {
  stopWatching()
  let isAsking = false
  let released = 0
  const check = $.clock.every(RELEASE_CHECK_MS, () => {
    if (isAsking) return
    if (!talk.released(performance.now())) {
      released = 0
      return
    }
    // The prompt lives in another thread, which may be busy with the repeats
    // still waiting in it. So it is asked something, and it has to have been
    // quiet when it answered.
    isAsking = true
    const answered = () => {
      isAsking = false
      released += 1
      if (released >= 2 && check === releaseCheck && talk.released(performance.now())) release($)
    }
    isPromptEmpty($).then(answered, answered)
  })
  releaseCheck = check
}

function startHeld($: EngineInterface): void {
  watchKey($)
  void start($, "hold")
}

/** The key as the user reads it: «Ctrl+F8». */
const nameOf = ({ key, ctrl, meta, shift }: ClientKeyEvent): string =>
  keyName([ctrl && "ctrl", meta && "alt", shift && "shift", key].filter(Boolean).join("+"))

type NextKey = (e: UiKeyInput) => Promise<UiKeyResult>

/** A key that was for the dictation, and does nothing else but bring in what waits for an edit. */
function take(e: UiKeyInput, next: NextKey): UiKeyResult | Promise<UiKeyResult> {
  if (!needsEdit()) return {}
  // Of what a plugin may turn a key into, this is the one that edits.
  isBringing = true
  return next({ ...e, action: "chat:newline" })
}

/** The dictation key, or that one with other modifiers. */
export async function onTalkKey($: EngineInterface, e: UiKeyInput, next: NextKey): Promise<UiKeyResult> {
  return nameOf(e) === talkName && (await isForDictation($, e)) ? take(e, next) : next(e)
}

/** A press of the dictation key at the prompt. Returns whether it was for the dictation, and is not to type. */
async function isForDictation($: EngineInterface, e: UiKeyInput): Promise<boolean> {
  isClaudes = e.action === "voice:pushToTalk"
  const press = talk.press(performance.now(), releaseCheck !== undefined)
  if (press !== "repeat" && mode === "tap" && (await isTap($))) {
    talk.takeTap()
    toggle($, "tap")
    markUsed($)
    return true
  }
  return onPress($, press)
}

/** Whether the key starts or stops with a tap: one that types, only when it would type nothing. */
async function isTap($: EngineInterface): Promise<boolean> {
  if (talk.quiet || (phase === "recording" && trigger === "tap")) return true
  return !inShell && isPromptEmpty($)
}

/** What a press is for, when it is not a tap. */
function onPress($: EngineInterface, press: Press): boolean {
  // The key that dictates, or has just dictated, is still down.
  if (press === "repeat") return true
  if (press !== "hold" || mode === "off") return false
  if (phase !== "idle" && phase !== "transcribing") return false
  // Space is part of the command there. A key that types nothing goes on, to
  // be told why it does not dictate. And one that should have typed and has
  // not is a command of vim's normal mode.
  if (!talk.quiet && (inShell || typed === 0)) return false
  talk.takeHold()
  if (!talk.quiet) eraseSpaces($, Math.min(typed, talk.typed)).catch(() => {})
  typed = 0
  if (phase === "idle") startHeld($)
  else {
    queued = true
    watchKey($)
  }
  markUsed($)
  return true
}

/** The first dictation with the key puts the hint away. */
function markUsed($: EngineInterface): void {
  if (isUsed) return
  isUsed = true
  $.store.set("used", true).catch(() => {})
}

/**
 * Enter, which only stops a recording: while the microphone opens or the text
 * is on its way it does nothing, rather than send the draft without it.
 */
export function onEnter($: EngineInterface, e: UiKeyInput, next: NextKey): UiKeyResult | Promise<UiKeyResult> {
  stop($)
  return onWholeDraft(e, next)
}

/** A key that takes the whole draft away, to put it aside for example: not until the dictation is in it. */
export function onWholeDraft(e: UiKeyInput, next: NextKey): UiKeyResult | Promise<UiKeyResult> {
  return phase === "idle" ? next(e) : take(e, next)
}

export function onEscape($: EngineInterface, e: UiKeyInput, next: NextKey): UiKeyResult | Promise<UiKeyResult> {
  if (phase === "idle") return next(e)
  cancel($)
  return take(e, next)
}

/** The key that undoes: a whole dictation, if nothing has changed since. */
export async function onUndo($: EngineInterface, e: UiKeyInput, next: NextKey): Promise<UiKeyResult> {
  return phase !== "idle" || (await undoDictation($)) ? {} : next(e)
}

/** An edit in the prompt: the user's, or the dictation key's that got there. */
export function onEdit(
  $: EngineInterface,
  e: PromptEditInput,
  next: (e: PromptEditInput) => Promise<PromptEditResult>,
): Promise<PromptEditResult> {
  const isMine = isBringing && e.inputText === "\n"
  isBringing = false
  return onPromptEdit($, e, next, isMine || isTalk($, e))
}

/**
 * Whether an edit is the dictation key's, and for the dictation. It types until
 * it is known to be held, and after that it may still get here: when several
 * repeats are read at once, which no `ui.key` tells, or when Claude Code did
 * not wait for the answer.
 */
function isTalk($: EngineInterface, { key, inputText, start, end }: PromptEditInput): boolean {
  const times = inputText.length
  if (talk.quiet || start !== end || inputText !== " ".repeat(times) || times === 0) {
    typed = 0
    if (inputText !== "") talk.interrupt()
    return false
  }
  const now = performance.now()
  if (key) {
    if (talk.isTaken(now)) return true
  } else {
    let press: Press = "space"
    for (let i = 0; i < times; i++) press = talk.press(now, releaseCheck !== undefined)
    if (onPress($, press)) return true
  }
  typed += times
  return false
}

/** Something emptied the prompt. If that was Ctrl+C, it is to cancel the dictation. */
export async function onCleared($: EngineInterface): Promise<void> {
  const id = current
  if (id === undefined) return
  const lost = await lostDraft($)
  if (!lost || current !== id) return
  cancel($)
  await putBack($, lost)
}
