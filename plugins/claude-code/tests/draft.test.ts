import { describe, expect, test } from "claude-code/testing"
import { type Box, type Edit, find, redo, withoutSpaces, write } from "../hooks/draft.ts"

/** The draft that `text` stands for, with the cursor at the `|`. */
const box = (text: string): Box => ({ text: text.replace("|", ""), cursor: text.indexOf("|") })
const shown = ({ text, cursor }: Box): string => `${text.slice(0, cursor)}|${text.slice(cursor)}`

describe("write", () => {
  test("puts the words at the cursor, apart from the rest", () => {
    const at = (draft: string, words: string) => {
      const before = box(draft)
      return shown(write(before, { start: before.cursor, end: before.cursor }, words))
    }
    expect(at("|", "hola")).toBe("hola|")
    expect(at("Revisa|", "hola")).toBe("Revisa hola|")
    expect(at("Revisa |hoy", " hola ")).toBe("Revisa hola |hoy")
    expect(at("mira (|)", "esto")).toBe("mira (esto|)")
    expect(at("Revisa|, por favor", "hola")).toBe("Revisa hola|, por favor")
    expect(at("Revisa|", "  ")).toBe("Revisa|")
  })

  test("puts other words in place of those there were", () => {
    const first = write(box("Revisa| hoy"), { start: 6, end: 6 }, "la ONU")
    expect(shown(first)).toBe("Revisa la ONU| hoy")
    const second = write(first, { start: first.start, end: first.newEnd }, "la ONU tiene")
    expect(shown(second)).toBe("Revisa la ONU tiene| hoy")
    expect(shown(write(second, { start: second.start, end: second.newEnd }, ""))).toBe("Revisa| hoy")
  })

  test("the cursor stays where the user has moved it", () => {
    const words = { start: 6, end: 13 }
    expect(shown(write(box("Rev|isa la ONU"), words, "la ONU tiene"))).toBe("Rev|isa la ONU tiene")
    expect(shown(write(box("Revisa la ONU ho|y"), words, "la ONU tiene"))).toBe("Revisa la ONU tiene ho|y")
    // Inside the words, as far as there still are.
    expect(shown(write(box("Revisa la O|NU"), words, "la"))).toBe("Revisa la|")
  })

  test("the words are written as the prompt keeps them", () => {
    expect(write(box("|"), { start: 0, end: 0 }, "camio\u0301n").newEnd).toBe("camión".length)
  })
})

describe("find", () => {
  const words = { text: "Revisa la ONU hoy", start: 7, end: 13 }

  test("the words are found whatever is typed around them", () => {
    expect(find(words, "Revisa la ONU hoy mismo")).toEqual({ start: 7, end: 13 })
    expect(find(words, "Oye, revisa la ONU hoy")).toEqual({ start: 12, end: 18 })
    expect(find(words, "Oye: la ONU, ya")).toEqual({ start: 5, end: 11 })
  })

  test("not once they have changed, or if they may be others", () => {
    expect(find(words, "Revisa la UNO hoy")).toBeUndefined()
    expect(find(words, "")).toBeUndefined()
    expect(find(words, "si la ONU o la ONU")).toBeUndefined()
  })
})

describe("redo", () => {
  /** What becomes of `edit`, made on `draft`, once `words` are in place of what is in `[ ]`. */
  const redone = (draft: string, words: string, edit: (draft: string) => Edit) => {
    const text = draft.replace(/[[\]]/g, "")
    const hole = { start: draft.indexOf("["), end: draft.indexOf("]") - 1 }
    const next = write({ text, cursor: text.length }, hole, words)
    return shown(redo(edit(text), next, next.text))
  }
  const typing = (what: string, after: string) => (text: string) => {
    const at = text.indexOf(after) + after.length
    return { text, start: at, end: at, inputText: what }
  }

  test("what is typed goes where it was going, before or after the words", () => {
    expect(redone("Revisa [la ONU] hoy", "la ONU tiene", typing("!", "Revisa"))).toBe("Revisa!| la ONU tiene hoy")
    expect(redone("Revisa [la ONU] hoy", "la ONU tiene", typing(" mismo", "hoy"))).toBe("Revisa la ONU tiene hoy mismo|")
    expect(redone("Revisa [la ONU] hoy", "la ONU tiene", typing(",", "ONU"))).toBe("Revisa la ONU tiene,| hoy")
    expect(redone("Revisa[]", "la ONU", typing(" y", "Revisa"))).toBe("Revisa la ONU y|")
  })

  test("what is deleted, too", () => {
    const erasing = (what: string) => (text: string) => {
      const start = text.lastIndexOf(what)
      return { text, start, end: start + what.length, inputText: "" }
    }
    expect(redone("Revisa [la ONU] hoy", "la ONU tiene", erasing(" hoy"))).toBe("Revisa la ONU tiene|")
    expect(redone("Revisa [la ONU] hoy", "la", erasing("isa"))).toBe("Rev| la hoy")
  })
})

describe("withoutSpaces", () => {
  test("takes out no more than was typed, and only that", () => {
    expect(shown(withoutSpaces(box("Revisa    |hoy"), 3))).toBe("Revisa |hoy")
    expect(shown(withoutSpaces(box("Revisa  |"), 5))).toBe("Revisa|")
    expect(shown(withoutSpaces(box("Revisa|"), 2))).toBe("Revisa|")
    expect(shown(withoutSpaces(box("|"), 2))).toBe("|")
  })
})
