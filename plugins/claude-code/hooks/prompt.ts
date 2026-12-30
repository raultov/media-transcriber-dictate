/**
 * The words of a dictation in the prompt, while they are being said and once
 * they are final. The user may type meanwhile, and nothing of theirs is lost:
 * what they write around the words stays, and so do the words they change.
 *
 * The prompt can only be written whole, and it lives in another thread. So
 * this writes one thing at a time, and never while an edit of the user's is on
 * its way; if some still cross with what is being written, they are made again.
 */
import type { EngineInterface, PromptEditInput, PromptEditResult, PromptFilled } from "claude-code"
import { type Box, type Change, type Range, type Words, after, find, redo, withoutSpaces, write } from "./draft.ts"

/** From 10 000 on, the prompt puts part of the draft away as «[...Truncated text #1]». */
const LONGEST_DRAFT = 9_500
/** How many dictations can be undone. */
const MOST_UNDONE = 50
/** How long an edit may take from the prompt to here, or the other way round, and how often to look. */
const EDIT_MS = 50
const EDIT_CHECK_MS = 5
/** How many of the drafts it has written over an edit may still be of. */
const MOST_REPLACED = 100
/** And a draft that was sent, to come back when it is not let through. */
const COMES_BACK_MS = 150
/** How often to try again while something else has the keyboard, such as a question. */
const RETRY_MS = 300

/** The words that may still change, in the draft they were last seen in. */
let words: Words | undefined
/** The draft, the words included, as far as is known here. */
let draft: Box = { text: "", cursor: 0 }
/** What is being done with the words: the next thing waits for it. */
let doing: Promise<unknown> = Promise.resolve()
/** What the prompt has been asked to take, until it says whether it has. */
let landing: Promise<unknown> | undefined
/** An edit of the user's that is on its way. */
let editing: Promise<void> | undefined
/**
 * The drafts that were written over since the user's last edit of the one there
 * is, and where each had something else. Whatever the user was typing in them,
 * and is told here later, the prompt has lost.
 */
let replaced: Words[] = []
/**
 * How the words end, when the prompt does not take it from a plugin. That is
 * so while Claude Code asks something, also with a draft that the user has to
 * send or put aside before answering: their next edit brings it in.
 */
let late: { readonly said: string; isIn: boolean } | undefined
/** How many spaces of the dictation key's are still in the draft for the same reason. */
let unerased = 0
/**
 * The dictations in the draft, the last one at the end, and the draft without
 * each. The prompt cannot undo them: it does not know of them, and would take
 * out what the user typed before too.
 */
const dictated: { readonly without: Box; readonly text: string }[] = []

/** What came of the final text. */
export type Outcome =
  | "written"
  /** It was no longer wanted. */
  | "unwanted"
  /** The user has changed the words it was to replace, and they stay. */
  | "changed"
  /** Another plugin kept it out. */
  | "refused"
/** Something else has the keyboard, such as a question: try again later. */
type Busy = "busy"

/** Runs `task` once those before it are done. */
function inTurn<Result>(task: () => Promise<Result>): Promise<Result> {
  const result = doing.then(task)
  doing = result.catch(() => {})
  return result
}

/** Runs `task` in turn, and again while the prompt takes nothing. */
async function insist<Result>($: EngineInterface, task: () => Promise<Result | Busy>): Promise<Result> {
  for (;;) {
    const result = await inTurn(task)
    if (result !== "busy") return result
    await $.clock.sleep(RETRY_MS)
  }
}

/** The prompt box, with every edit of the user's in it. */
async function look($: EngineInterface): Promise<Box> {
  for (let waited = 0; ; waited += EDIT_CHECK_MS) {
    await editing
    const box = await $.prompt.read()
    if (editing) continue
    // What is only there, or only here, is an edit on its way.
    if (box.text === draft.text || waited >= EDIT_MS) {
      draft = box
      return box
    }
    await $.clock.sleep(EDIT_CHECK_MS)
  }
}

/** Writes the draft after `change`, with the words dimmed wherever they are in it. */
async function fill($: EngineInterface, { text, cursor, start, end }: Box & Change): Promise<PromptFilled> {
  const at = words && find(words, text)
  const was = { text: draft.text, start, end }
  const filling = $.prompt.fill({ text, cursor, decorations: dimmed(at) })
  const mine = filling.catch(() => {})
  landing = mine
  try {
    const filled = await filling
    if (filled.isFilled) {
      if (filled.text !== was.text) replaced = [...replaced, was].slice(-MOST_REPLACED)
      draft = { text: filled.text, cursor: filled.cursor }
      if (at) words = { text: filled.text, ...at }
    }
    return filled
  } finally {
    if (landing === mine) landing = undefined
  }
}

const dimmed = (at: Range | undefined) => (at ? [{ start: at.start, end: at.end, dimColor: true }] : [])

/** Where the words are, or go: at the cursor, the first time. Undefined if the user has changed them. */
const place = (box: Box): Range | undefined => (words ? find(words, box.text) : { start: box.cursor, end: box.cursor })

/** Writes `next`, with other words than there were, which may still change or not. */
async function put($: EngineInterface, next: Box & Change, isFinal: boolean): Promise<Outcome | Busy> {
  const before = words
  words = isFinal ? undefined : { text: next.text, start: next.start, end: next.newEnd }
  const { isFilled, refusal } = await fill($, next)
  if (isFilled) return "written"
  words = before
  return isBusy(refusal) ? "busy" : "refused"
}

const isBusy = (refusal: PromptFilled["refusal"]): boolean => refusal === "dialog" || refusal === "no_composer"

/** Shows the words so far, as long as they are still wanted. */
export function showWords($: EngineInterface, said: string, isWanted: () => boolean): Promise<void> {
  return inTurn(async () => {
    if (!isWanted()) return
    const box = await look($)
    const hole = place(box)
    if (!hole || !isWanted()) return
    const next = write(box, hole, said)
    if (next.text !== box.text && next.text.length <= LONGEST_DRAFT) await put($, next, false)
  })
}

/**
 * Writes the final text in place of the words, or at the cursor if there are
 * none, as soon as the prompt takes it and as long as it is wanted. Calls
 * `onLate` when that is not at once.
 */
export function settleWords(
  $: EngineInterface,
  said: string,
  isWanted: () => boolean = () => true,
  onLate: () => void = () => {},
): Promise<Outcome> {
  const mine = { said, isIn: false }
  // What was waiting is not wanted any more.
  if (late) late = mine
  const attempt = async (): Promise<Outcome | Busy> => {
    const box = await look($)
    if (mine.isIn) return "written"
    if (!isWanted()) return "unwanted"
    const hole = place(box)
    if (!hole) {
      words = undefined
      return "changed"
    }
    if (!words && said.trim() === "") return "written"
    const outcome = await put($, write(box, hole, said), true)
    if (outcome === "written") noteDictated(write(box, hole, ""), draft.text)
    return outcome
  }
  return insist($, async () => {
    const outcome = await attempt()
    if (outcome === "busy") {
      late = mine
      onLate()
    } else if (late === mine) late = undefined
    return outcome
  })
}

/** Takes the words out, unless the user has changed them. */
export async function removeWords($: EngineInterface): Promise<void> {
  if (words) await settleWords($, "")
}

/** Whether the final text waits for an edit of the user's. */
export const isLate = (): boolean => late !== undefined
/** Whether anything does. */
export const needsEdit = (): boolean => isLate() || unerased > 0

/** The draft after an edit, with what waited for one. Undefined if nothing did. */
function bringIn(edited: Box): Box | undefined {
  if (!needsEdit()) return undefined
  const { text, cursor } = withoutSpaces(edited, unerased)
  unerased = 0
  const box = { text, cursor }
  const hole = late && place(box)
  if (!late || !hole) return box
  const { text: whole, cursor: end } = write(box, hole, late.said)
  noteDictated(write(box, hole, ""), whole)
  late.isIn = true
  late = undefined
  words = undefined
  return { text: whole, cursor: end }
}

/** The draft has a dictation more, to undo it. */
function noteDictated({ text, cursor }: Box, now: string): void {
  if (now === text) return
  dictated.push({ without: { text, cursor }, text: now })
  if (dictated.length > MOST_UNDONE) dictated.shift()
}

/** Leaves the words as any other text. Returns whether there are any. */
export function keepWords($: EngineInterface): Promise<boolean> {
  return inTurn(async () => {
    if (!words) return false
    const box = await look($)
    const areThere = place(box) !== undefined
    words = undefined
    // Nothing else takes the color off what was written with it.
    if (areThere) await fill($, { ...box, start: 0, end: 0, newEnd: 0 })
    return areThere
  })
}

/** Takes out the spaces that the dictation key typed before it was known to be held. */
export function eraseSpaces($: EngineInterface, count: number): Promise<void> {
  return inTurn(async () => {
    const box = await look($)
    const next = withoutSpaces(box, count)
    if (next.text !== box.text && isBusy((await fill($, next)).refusal)) unerased = count
  })
}

/** Takes note of the draft, for {@link lostDraft}. */
export function rememberDraft($: EngineInterface): Promise<void> {
  return inTurn(async () => {
    await look($)
  })
}

/**
 * The draft that was there when something emptied the prompt, as Ctrl+C does,
 * which Claude Code does not leave to the plugin. It comes without the words.
 * Undefined if it is there again, as one that was sent and not let through.
 */
export function lostDraft($: EngineInterface): Promise<Box | undefined> {
  const hole = words && find(words, draft.text)
  const was = hole ? write(draft, hole, "") : draft
  return inTurn(async () => {
    await $.clock.sleep(COMES_BACK_MS)
    if ((await look($)).text !== "") return undefined
    words = undefined
    return was
  })
}

/** Puts back a draft that was lost, unless there is another by the time the prompt takes it. */
export async function putBack($: EngineInterface, lost: Box): Promise<void> {
  if (lost.text === "") return
  await insist($, async () => {
    if ((await look($)).text !== "") return false
    const { isFilled, refusal } = await fill($, { ...lost, start: 0, end: 0, newEnd: lost.text.length })
    return isFilled || !isBusy(refusal) || "busy"
  })
}

/** The prompt has another draft, and not because of an edit: one from the history, for example. */
export function onOtherDraft(box: Box): void {
  draft = box
  replaced = []
}

/** Whether there is nothing in the prompt. */
export async function isPromptEmpty($: EngineInterface): Promise<boolean> {
  return (await $.prompt.read()).text === ""
}

/** Undoes the last dictation, if nothing has changed since. Returns whether it did. */
export async function undoDictation($: EngineInterface): Promise<boolean> {
  const last = dictated.at(-1)
  if (!last || (await $.prompt.read()).text !== last.text) return false
  dictated.pop()
  const { text } = last.without
  return (await fill($, { ...last.without, start: 0, end: last.text.length, newEnd: text.length })).isFilled
}

/** Makes an edit again if it was of a draft that has been written over, unless it `isTaken`. */
async function recover($: EngineInterface, e: PromptEditInput, isTaken: boolean): Promise<void> {
  const lost = replaced.findLast(({ text }) => text === e.text)
  if (!lost) return
  // The next one may be of the draft that this one left there.
  const text = after(e)
  replaced = [...replaced.filter((old) => old !== lost), { ...lost, text, ...find(lost, text) }]
  if (!isTaken) await fill($, redo(e, lost, draft.text))
}

/**
 * An edit of the user's, or one that `isTaken` and is not to be made. The
 * words stay dimmed through it.
 */
export async function onPromptEdit(
  $: EngineInterface,
  e: PromptEditInput,
  next: (e: PromptEditInput) => Promise<PromptEditResult>,
  isTaken: boolean,
): Promise<PromptEditResult> {
  let done = () => {}
  editing = new Promise((resolve) => {
    done = resolve
  })
  try {
    // The time a hook has does not run while it waits for a call of its own.
    if (landing) await Promise.all([landing, $.prompt.read()])
    if (replaced.length > 0 && draft.text !== e.text && draft.text !== after(e)) {
      // It crossed with what was being written. If it was in the draft by then,
      // it still is. Any other answer than the one that the prompt expects
      // would be an edit too.
      await recover($, e, isTaken)
      return await next(e)
    }
    replaced = []
    // The prompt shows what is typed before anyone answers.
    const typed = isTaken ? { text: e.text, cursor: e.cursor } : await next(e)
    const edited: PromptEditResult = bringIn(typed) ?? typed
    draft = edited
    const at = words && find(words, edited.text)
    if (!at) return edited
    words = { text: edited.text, ...at }
    return { ...edited, decorations: [...(edited.decorations ?? []), ...dimmed(at)] }
  } finally {
    editing = undefined
    done()
  }
}
