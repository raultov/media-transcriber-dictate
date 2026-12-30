/**
 * The draft in the prompt, with the words of a dictation in it. The plugin can
 * only write the whole of it, so this says how it reads with them, where they
 * are once the user has typed something else, and how to take them out.
 *
 * Offsets are those of the prompt: UTF-16 units, as in any string.
 */
import { spaced } from "./shared/text.ts"

/** The prompt box. */
export interface Box {
  readonly text: string
  readonly cursor: number
}

export interface Range {
  readonly start: number
  readonly end: number
}

/** Some words, and the draft they are in. */
export interface Words extends Range {
  readonly text: string
}

/** A piece of the draft that has something else in its place. */
export interface Change extends Range {
  /** Where what is there now ends. */
  readonly newEnd: number
}

/** An edit of the user's: what goes in place of a piece of a draft. */
export interface Edit extends Range {
  readonly text: string
  readonly inputText: string
}

/**
 * The draft with `said` in place of what is in `hole`, kept apart from what is
 * around it. The cursor goes ahead of the words, unless the user has moved it.
 */
export function write(box: Box, hole: Range, said: string): Box & Change {
  const before = box.text.slice(0, hole.start)
  const after = box.text.slice(hole.end)
  // As the prompt keeps it.
  const words = spaced(before, said.normalize("NFC"), after)
  const newEnd = hole.start + words.length
  const cursor = box.cursor < hole.end ? Math.min(box.cursor, newEnd) : box.cursor - hole.end + newEnd
  return { text: before + words + after, cursor, start: hole.start, end: hole.end, newEnd }
}

/** Where `words` are in `text`; undefined if the user has changed them. */
export function find({ text: was, start, end }: Words, text: string): Range | undefined {
  if (text.startsWith(was.slice(0, end))) return { start, end }
  if (text.endsWith(was.slice(start))) {
    const moved = text.length - was.length
    return { start: start + moved, end: end + moved }
  }
  // Changed on both sides of them since they were last seen.
  const said = was.slice(start, end)
  const at = text.indexOf(said)
  return at !== -1 && at === text.lastIndexOf(said) ? { start: at, end: at + said.length } : undefined
}

/** The draft that `edit` leaves. */
export const after = ({ text, start, end, inputText }: Edit): string => text.slice(0, start) + inputText + text.slice(end)

/** `edit`, whose draft had something else in `hole`, made on `text`, which is the draft now. */
export function redo(edit: Edit, hole: Range, text: string): Box & Change {
  const moved = (at: number): number => {
    if (at < hole.start || (at === hole.start && at < hole.end)) return at
    // As far from the end as it was.
    return Math.max(hole.start, at + text.length - edit.text.length)
  }
  const { inputText } = edit
  const start = moved(edit.start)
  const end = Math.max(start, moved(edit.end))
  const newEnd = start + inputText.length
  return { text: after({ text, start, end, inputText }), cursor: newEnd, start, end, newEnd }
}

/** Takes up to `count` spaces out of what is before the cursor. */
export function withoutSpaces({ text, cursor }: Box, count: number): Box & Change {
  let start = cursor
  while (cursor - start < count && text[start - 1] === " ") start--
  return { text: text.slice(0, start) + text.slice(cursor), cursor: start, start, end: cursor, newEnd: start }
}
