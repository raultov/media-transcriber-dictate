/**
 * Edits the prompt draft in place, through the text editor OpenCode shows it
 * in. What the plugin inserts is what the user would have typed: it goes at
 * the cursor, collapsed pastes and attachments stay as they are, and nothing
 * is sent.
 */

/** What is needed of OpenTUI's `EditBufferRenderable`, the prompt's editor. */
export interface Editor {
  readonly plainText: string
  /** In display cells, not in string units. */
  readonly cursorOffset: number
  readonly editBuffer: { cellOffsetToStringIndex(offset: number): number }
  insertText(text: string): void
  deleteCharBackward(): boolean
}

/** Where the cursor is, as an index in `plainText`. */
const cursor = (editor: Editor): number => editor.editBuffer.cellOffsetToStringIndex(editor.cursorOffset)

/**
 * `text` with the spaces that keep it apart from the draft around the cursor:
 * none next to a blank, after an opening bracket or before punctuation.
 */
export function spaced(before: string, text: string, after: string): string {
  const said = text.trim()
  if (said === "") return ""
  const lead = before === "" || /[\s([{«¿¡]$/.test(before) ? "" : " "
  const trail = after === "" || /^[\s)\]}».,;:!?…]/.test(after) ? "" : " "
  return lead + said + trail
}

/** Inserts what was dictated at the cursor. */
export function insertDictation(editor: Editor, text: string): void {
  const draft = editor.plainText
  const at = cursor(editor)
  editor.insertText(spaced(draft.slice(0, at), text, draft.slice(at)))
}

/** Deletes up to `count` characters before the cursor, as long as they are spaces. */
export function eraseSpaces(editor: Editor, count: number): void {
  for (let left = count; left > 0 && editor.plainText[cursor(editor) - 1] === " "; left--) {
    if (!editor.deleteCharBackward()) return
  }
}
