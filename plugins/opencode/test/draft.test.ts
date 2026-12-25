import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { type Editor, eraseSpaces, insertDictation, spaced } from "../src/draft.ts"

/** An editor where `→` stands for a character two cells wide. */
class FakeEditor implements Editor {
  plainText: string
  private at: number

  /** `|` marks the cursor. */
  constructor(marked: string) {
    this.at = marked.indexOf("|")
    this.plainText = marked.replace("|", "")
  }

  get cursorOffset(): number {
    return this.at + this.plainText.slice(0, this.at).split("→").length - 1
  }
  readonly editBuffer = {
    cellOffsetToStringIndex: (offset: number): number => {
      let cells = 0
      let index = 0
      for (; index < this.plainText.length && cells < offset; index++) cells += this.plainText[index] === "→" ? 2 : 1
      return index
    },
  }
  insertText(text: string): void {
    this.plainText = this.plainText.slice(0, this.at) + text + this.plainText.slice(this.at)
    this.at += text.length
  }
  deleteCharBackward(): boolean {
    if (this.at === 0) return false
    this.plainText = this.plainText.slice(0, this.at - 1) + this.plainText.slice(this.at)
    this.at -= 1
    return true
  }
  get marked(): string {
    return `${this.plainText.slice(0, this.at)}|${this.plainText.slice(this.at)}`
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
