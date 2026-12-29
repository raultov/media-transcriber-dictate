import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { type LiveEditor, LiveText, eraseSpaces, insertDictation } from "../src/draft.ts"
import { spaced } from "../src/shared/text.ts"

/** Marks and offsets are kept as indices of the text, and given in cells. */
interface State {
  readonly text: string
  readonly at: number
  readonly marks: ReadonlyMap<number, { readonly start: number; readonly end: number }>
}

/**
 * An editor that does what OpenTUI's does, where `→` stands for a character
 * two cells wide.
 */
class FakeEditor implements LiveEditor {
  readonly isDestroyed = false
  private state: State
  private selection: { readonly start: number; readonly end: number } | undefined
  private readonly past: State[] = []
  private readonly future: State[] = []
  private marksMade = 0

  /** `|` marks the cursor. */
  constructor(marked: string) {
    this.state = { text: marked.replace("|", ""), at: marked.indexOf("|"), marks: new Map() }
  }

  get plainText(): string {
    return this.state.text
  }
  get cursorOffset(): number {
    return this.cells(this.state.at)
  }
  set cursorOffset(offset: number) {
    this.state = { ...this.state, at: this.index(offset) }
  }
  readonly editBuffer = { cellOffsetToStringIndex: (offset: number): number => this.index(offset) }
  readonly extmarks = {
    registerType: (): number => 1,
    create: ({ start, end }: { start: number; end: number }): number => {
      const marks = new Map(this.state.marks)
      marks.set(++this.marksMade, { start: this.index(start), end: this.index(end) })
      this.state = { ...this.state, marks }
      return this.marksMade
    },
    get: (id: number) => {
      const mark = this.state.marks.get(id)
      return mark ? { start: this.cells(mark.start), end: this.cells(mark.end) } : null
    },
    delete: (id: number): boolean => {
      const marks = new Map(this.state.marks)
      const there = marks.delete(id)
      this.state = { ...this.state, marks }
      return there
    },
  }

  insertText(text: string): void {
    const { start, end } = this.selection ?? { start: this.state.at, end: this.state.at }
    this.edit(start, end, text)
  }
  deleteCharBackward(): boolean {
    if (this.state.at === 0) return false
    this.edit(this.state.at - 1, this.state.at, "")
    return true
  }
  getTextRange(start: number, end: number): string {
    return this.state.text.slice(this.index(start), this.index(end))
  }
  hasSelection(): boolean {
    return this.selection !== undefined
  }
  setSelection(start: number, end: number): void {
    this.selection = { start: this.index(start), end: this.index(end) }
    this.cursorOffset = end
  }
  clearSelection(): boolean {
    const there = this.hasSelection()
    this.selection = undefined
    return there
  }
  deleteSelection(): boolean {
    if (!this.selection) return false
    this.edit(this.selection.start, this.selection.end, "")
    return true
  }
  undo(): void {
    this.travel(this.past, this.future)
  }
  redo(): void {
    this.travel(this.future, this.past)
  }
  get canUndo(): boolean {
    return this.past.length > 0
  }

  get marked(): string {
    const { text, at } = this.state
    return `${text.slice(0, at)}|${text.slice(at)}`
  }
  get marks(): string[] {
    return [...this.state.marks.values()].map(({ start, end }) => this.state.text.slice(start, end))
  }
  /** The cursor goes right before `text`. */
  goTo(text: string): void {
    this.state = { ...this.state, at: this.state.text.indexOf(text) }
  }
  select(text: string): void {
    const start = this.state.text.indexOf(text)
    this.selection = { start, end: start + text.length }
  }

  private edit(start: number, end: number, added: string): void {
    this.past.push(this.state)
    this.future.length = 0
    this.selection = undefined
    const { text, marks } = this.state
    const longer = added.length - (end - start)
    const moved = [...marks].flatMap(([id, mark]) => {
      if (start >= mark.end) return [[id, mark] as const]
      if (end <= mark.start) return [[id, { start: mark.start + longer, end: mark.end + longer }] as const]
      const kept = { start: Math.min(mark.start, start), end: Math.max(mark.end, end) + longer }
      return kept.start < kept.end ? [[id, kept] as const] : []
    })
    this.state = { text: text.slice(0, start) + added + text.slice(end), at: start + added.length, marks: new Map(moved) }
  }
  private travel(from: State[], to: State[]): void {
    const state = from.pop()
    if (!state) return
    to.push(this.state)
    this.state = state
  }
  private cells(index: number): number {
    return index + this.state.text.slice(0, index).split("→").length - 1
  }
  private index(offset: number): number {
    let cells = 0
    let index = 0
    const { text } = this.state
    for (; index < text.length && cells < offset; index++) cells += text[index] === "→" ? 2 : 1
    return index
  }
}

describe("spaced", () => {
  test("keeps the text apart from what is around it, only when needed", () => {
    for (const [before, after, expected] of [
      ["", "", "hola"],
      ["Revisa", "", " hola"],
      ["Revisa ", "", "hola"],
      ["Revisa\n", "", "hola"],
      ["", "mundo", "hola "],
      ["di", "mundo", " hola "],
      ["di ", " mundo", "hola"],
      ["(", ")", "hola"],
      ["¿", "?", "hola"],
      ["di", ", mundo", " hola"],
    ] as const) {
      assert.equal(spaced(before, " hola \n", after), expected, `${before}|${after}`)
    }
  })

  test("nothing said is nothing inserted", () => {
    assert.equal(spaced("a", " \n ", "b"), "")
  })
})

describe("insertDictation", () => {
  test("inserts at the cursor and leaves the cursor after the text", () => {
    for (const [draft, expected] of [
      ["|", "hola|"],
      ["Revisa|", "Revisa hola|"],
      ["Revisa | hoy", "Revisa hola| hoy"],
      ["Revisa |hoy", "Revisa hola |hoy"],
      ["→→ di|", "→→ di hola|"],
    ] as const) {
      const editor = new FakeEditor(draft)
      insertDictation(editor, "hola")
      assert.equal(editor.marked, expected, draft)
    }
  })
})

describe("LiveText", () => {
  const live = (draft: string) => {
    const editor = new FakeEditor(draft)
    return { editor, words: new LiveText(editor, () => 7) }
  }

  test("each time the words take the place of the ones before, with the cursor ahead", () => {
    for (const [draft, first, second, final] of [
      ["|", "hola|", "hola qué tal|", "Hola, ¿qué tal?|"],
      ["Revisa|", "Revisa hola|", "Revisa hola qué tal|", "Revisa Hola, ¿qué tal?|"],
      ["di| hoy", "di hola| hoy", "di hola qué tal| hoy", "di Hola, ¿qué tal?| hoy"],
      ["→→ |hoy", "→→ hola |hoy", "→→ hola qué tal |hoy", "→→ Hola, ¿qué tal? |hoy"],
    ] as const) {
      const { editor, words } = live(draft)
      words.show("hola")
      assert.equal(editor.marked, first)
      words.show("hola qué tal")
      assert.equal(editor.marked, second)
      assert.equal(editor.marks.length, 1)
      assert.equal(editor.marks[0]?.trim(), "hola qué tal")
      assert.equal(words.settle("Hola, ¿qué tal?"), true)
      assert.equal(editor.marked, final)
      assert.deepEqual(editor.marks, [])
      // As if only the last ones had ever been written.
      editor.undo()
      assert.equal(editor.marked, draft)
      assert.equal(editor.canUndo, false)
    }
  })

  test("a cancelled dictation leaves the draft as it was", () => {
    const { editor, words } = live("Revisa| hoy")
    words.remove()
    words.show("hola")
    words.show("hola qué")
    words.remove()
    assert.equal(editor.marked, "Revisa| hoy")
    assert.equal(editor.canUndo, false)
  })

  test("without words before it, the final text goes at the cursor", () => {
    const { editor, words } = live("Revisa|")
    assert.equal(words.settle("hola"), true)
    assert.equal(editor.marked, "Revisa hola|")
  })

  test("what the user types meanwhile around the words stays, and so does the cursor", () => {
    const { editor, words } = live("Revisa|")
    words.show("hola")
    editor.insertText(" y")
    words.show("hola qué tal")
    assert.equal(editor.marked, "Revisa hola qué tal y|")
    editor.goTo("Revisa")
    editor.insertText("Oye, ")
    words.show("hola")
    assert.equal(editor.marked, "Oye, |Revisa hola y")
    editor.goTo("la y")
    words.settle("Hola a todos")
    assert.equal(editor.marked, "Oye, Revisa Ho|la a todos y")
  })

  test("a cursor that is only moved stays where it is", () => {
    const { editor, words } = live("Revisa|")
    words.show("hola")
    editor.goTo("visa")
    words.show("hola qué tal")
    assert.equal(editor.marked, "Re|visa hola qué tal")
    words.remove()
    assert.equal(editor.marked, "Re|visa")
    assert.equal(editor.canUndo, false)
  })

  test("what the user typed and deleted is not undone", () => {
    const { editor, words } = live("Revisa|")
    words.show("hola")
    editor.insertText("x")
    editor.deleteCharBackward()
    words.show("hola qué")
    assert.equal(editor.marked, "Revisa hola qué|")
    words.remove()
    assert.equal(editor.marked, "Revisa|")
  })

  test("words that the user has changed stay", () => {
    for (const end of [
      (words: LiveText) => assert.equal(words.settle("hola a todos"), false),
      (words: LiveText) => words.remove(),
    ]) {
      const { editor, words } = live("Revisa|")
      words.show("hola que tal")
      editor.goTo("e tal")
      editor.insertText("é")
      words.show("hola que tal estás")
      assert.equal(editor.marked, "Revisa hola qué|e tal")
      end(words)
      assert.equal(editor.marked, "Revisa hola qué|e tal")
      assert.deepEqual(editor.marks, [])
    }
  })

  test("words that the user has deleted come back only with the final text", () => {
    const { editor, words } = live("Revisa|")
    words.show("hola")
    editor.select(" hola")
    editor.deleteSelection()
    words.show("hola qué")
    assert.equal(editor.marked, "Revisa|")
    assert.equal(words.settle("hola qué tal"), true)
    assert.equal(editor.marked, "Revisa hola qué tal|")
  })

  test("nothing is written over what the user has selected", () => {
    const { editor, words } = live("Revisa esto|")
    words.show("hola")
    editor.select("Revisa")
    words.show("hola qué")
    assert.equal(editor.marked, "Revisa esto hola|")
    assert.equal(editor.hasSelection(), true)
    words.settle("hola qué tal")
    assert.equal(editor.marked, "Revisa esto hola qué tal|")
  })

  test("words can be left as they are", () => {
    const { editor, words } = live("Revisa|")
    assert.equal(words.keep(), false)
    words.show("hola")
    assert.equal(words.keep(), true)
    assert.equal(editor.marked, "Revisa hola|")
    assert.deepEqual(editor.marks, [])
  })
})

describe("eraseSpaces", () => {
  test("takes back the spaces a held key typed, and nothing else", () => {
    for (const [draft, count, expected] of [
      ["Revisa   |", 3, "Revisa|"],
      ["Revisa    |", 3, "Revisa |"],
      ["Revisa |", 3, "Revisa|"],
      ["Revisa|", 3, "Revisa|"],
      ["|", 3, "|"],
      ["a  | b", 2, "a| b"],
      ["→  |", 2, "→|"],
    ] as const) {
      const editor = new FakeEditor(draft)
      eraseSpaces(editor, count)
      assert.equal(editor.marked, expected, draft)
    }
  })
})
