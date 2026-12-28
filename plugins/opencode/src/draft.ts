/**
 * Edits the prompt draft in place, through the text editor OpenCode shows it
 * in. What the plugin inserts is what the user would have typed: it goes at
 * the cursor, collapsed pastes and attachments stay as they are, and nothing
 * is sent.
 */

/** What is needed of the prompt's editor, OpenTUI's `TextareaRenderable`. */
export interface Editor {
  readonly plainText: string
  /** In display cells, as every offset here, and not in string units. */
  cursorOffset: number
  readonly editBuffer: { cellOffsetToStringIndex(offset: number): number }
  insertText(text: string): void
  deleteCharBackward(): boolean
}

interface Range {
  readonly start: number
  readonly end: number
}

/** And what more it takes to show words that will change. */
export interface LiveEditor extends Editor {
  readonly isDestroyed: boolean
  readonly extmarks: {
    registerType(name: string): number
    create(mark: Range & { styleId?: number; typeId: number; virtual: boolean }): number
    get(id: number): Range | null
    delete(id: number): boolean
  }
  getTextRange(start: number, end: number): string
  hasSelection(): boolean
  setSelection(start: number, end: number): void
  clearSelection(): boolean
  deleteSelection(): boolean
  undo(): void
  redo(): void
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
  const added = spaced(draft.slice(0, at), text, draft.slice(at))
  if (added !== "") editor.insertText(added)
}

/** Deletes up to `count` characters before the cursor, as long as they are spaces. */
export function eraseSpaces(editor: Editor, count: number): void {
  for (let left = count; left > 0 && editor.plainText[cursor(editor) - 1] === " "; left--) {
    if (!editor.deleteCharBackward()) return
  }
}

/** The words of a dictation, as they were last written in the draft. */
interface Shown {
  /** The mark on them, which follows them when the user edits the rest. */
  readonly mark: number
  readonly text: string
  /** The draft without them, and with them. */
  readonly before: string
  readonly after: string
}

/**
 * The words of a dictation in the draft, while they are being said. Each time
 * they take the place of those before, as if only the last ones had been
 * written: a single undo takes them out. The cursor goes ahead of them, unless
 * the user has moved it, and what the user changes in them stays.
 */
export class LiveText {
  private readonly editor: LiveEditor
  /** The style of words that may still change. */
  private readonly style: () => number | undefined
  private readonly type: number
  private shown: Shown | undefined

  constructor(editor: LiveEditor, style: () => number | undefined) {
    this.editor = editor
    this.style = style
    this.type = editor.extmarks.registerType("media-dictate")
  }

  /** Whether the words go to `editor`. */
  isIn(editor: object): boolean {
    return this.editor === editor
  }

  /** Whether the editor is gone, and the words with it. */
  get isGone(): boolean {
    return this.editor.isDestroyed
  }

  /** Shows the words so far. */
  show(text: string): void {
    const { editor } = this
    // Writing would replace what the user has selected.
    if (editor.hasSelection() || (this.shown && !this.range)) return
    const { start, end, before } = this.replace(text)
    const mark = editor.extmarks.create({ start, end, styleId: this.style(), typeId: this.type, virtual: false })
    this.shown = { mark, text: editor.getTextRange(start, end), before, after: editor.plainText }
  }

  /**
   * Writes the final text in their place, or at the cursor if they are not
   * there. Returns false if the user has changed them: then they stay.
   */
  settle(text: string): boolean {
    if (!this.range && this.keep()) return false
    this.replace(text)
    this.shown = undefined
    return true
  }

  /** Takes them out, unless the user has changed them. */
  remove(): void {
    if (this.range) this.replace("")
    this.keep()
  }

  /** Leaves them as any other text. Returns whether there are any. */
  keep(): boolean {
    const mark = this.shown?.mark
    this.shown = undefined
    return mark !== undefined && this.editor.extmarks.delete(mark)
  }

  /** Where they are, if the user has not changed them. */
  private get range(): Range | undefined {
    const at = this.shown && this.editor.extmarks.get(this.shown.mark)
    return at && this.editor.getTextRange(at.start, at.end) === this.shown?.text ? at : undefined
  }

  /**
   * Writes `text` in their place, or at the cursor if they are not there.
   * Returns where it is, and the draft without it.
   */
  private replace(text: string): Range & { readonly before: string } {
    const { editor, range } = this
    const at = editor.cursorOffset
    if (range) this.takeOut(range)
    const start = editor.cursorOffset
    const before = editor.plainText
    insertDictation(editor, text)
    const end = editor.cursorOffset
    if (range) editor.cursorOffset = at < range.end ? Math.min(at, end) : at - range.end + end
    return { start, end, before }
  }

  /** Takes them out, and leaves the cursor where they were. */
  private takeOut({ start, end }: Range): void {
    const { editor, shown } = this
    editor.clearSelection()
    if (editor.plainText === shown?.after) {
      editor.undo()
      if (editor.plainText === shown.before) {
        editor.cursorOffset = start
        return
      }
      // The user has typed something meanwhile, and deleted it.
      editor.redo()
    }
    editor.setSelection(start, end)
    editor.deleteSelection()
  }
}
