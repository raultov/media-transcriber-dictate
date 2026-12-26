import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { lastWords } from "../src/live.ts"

describe("lastWords", () => {
  test("leaves alone what fits", () => {
    assert.equal(lastWords("Revisa el componente", 20), "Revisa el componente")
    assert.equal(lastWords("…de completar un fondo", 40), "…de completar un fondo")
    assert.equal(lastWords("", 10), "")
  })

  test("keeps the last whole words", () => {
    assert.equal(lastWords("Revisa el componente de React", 19), "…de React")
    assert.equal(lastWords("Проверь компонент сейчас", 12), "…сейчас")
  })

  test("never takes more columns than there are", () => {
    const text = "uno dos tres cuatro cinco seis siete ocho nueve diez"
    for (let room = 1; room < text.length; room++) {
      assert.ok(lastWords(text, room).length <= room, `${room}: ${lastWords(text, room)}`)
    }
  })

  test("counts two columns for a wide character and cuts where there are no spaces", () => {
    assert.equal(lastWords("请检查这个组件", 14), "请检查这个组件")
    assert.equal(lastWords("请检查这个组件", 9), "…个组件")
  })
})
