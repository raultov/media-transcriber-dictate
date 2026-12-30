import { describe, expect, test } from "claude-code/testing"
import { Claude } from "./claude.ts"

const final = (text: string, more: object = {}, id = "d1") => ({ type: "final", id, text, warnings: [], ...more })
const partial = (text: string, id = "d1") => ({ type: "partial", id, text })

describe("a dictation", () => {
  test("goes from /dictate to the draft, and sends nothing", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    expect(claude.runs).toEqual(["serve"])
    expect(claude.requests).toEqual([{ type: "start", id: "d1", preview: true }])
    await claude.serve(partial("la ONU"))
    expect(claude.box).toEqual({ text: "Revisa la ONU", cursor: 13 })
    expect(claude.dimmed).toBe(" la ONU")
    await claude.serve(partial("la ONU tiene intención"))
    expect(claude.box.text).toBe("Revisa la ONU tiene intención")
    // Enter, that some terminals send with other keys, stops it.
    expect(await $.prompt.submit({ text: claude.box.text, origin: { kind: "composer" } } as never)).toMatchObject({ drop: expect.any(String) })
    await claude.command()
    expect(claude.requests.at(-1)).toEqual({ type: "stop", id: "d1" })
    await claude.serve({ type: "processing", id: "d1" }, final("La ONU tiene intención.", { language: "es", language_certain: true }))
    expect(claude.box).toEqual({ text: "Revisa La ONU tiene intención.", cursor: 30 })
    expect(claude.dimmed).toBe("")
    expect(claude.toasts).toEqual(["Text inserted · Spanish"])
    // It is the user who sends it now.
    expect(await $.prompt.submit({ text: claude.box.text, origin: { kind: "composer" } } as never)).toMatchObject({ text: claude.box.text })
  })

  test("the server is kept, and told the language of the one before", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(final("Привет", { language: "ru", language_certain: true }))
    await claude.dictate("d2")
    expect(claude.runs).toEqual(["serve"])
    expect(claude.requests.at(-1)).toEqual({ type: "start", id: "d2", preview: true, previous_language: "ru" })
  })

  test("with nothing said, the draft stays as it was", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa ")
    await claude.dictate()
    await claude.serve(partial("gracias"), final("", { warnings: ["0.3 s of audio were lost"] }))
    expect(claude.box.text).toBe("Revisa ")
    expect(claude.toasts).toEqual(["No speech detected: nothing was inserted. 0.3 s of audio were lost"])
  })

  test("events of a dictation that is over change nothing", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(final("uno"))
    await claude.serve(partial("dos"), final("tres"), { type: "error", id: "d1", code: "X", message: "cuatro" })
    expect(claude.box.text).toBe("uno")
    expect(claude.toasts).toEqual(["Text inserted"])
  })
})

describe("the user goes on typing meanwhile", () => {
  test("what is around the words stays where it is", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.type(" y dime")
    expect(claude.dimmed).toBe(" la ONU")
    await claude.type("Oye: ", 0)
    await claude.serve(partial("la ONU tiene"))
    expect(claude.box).toEqual({ text: "Oye: Revisa la ONU tiene y dime", cursor: 5 })
    await claude.serve(final("La ONU"))
    expect(claude.box.text).toBe("Oye: Revisa La ONU y dime")
  })

  test("the words that the user changes are the user's", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.type("", 4, 6)
    await claude.serve(partial("la ONU tiene"), final("La ONU tiene"))
    expect(claude.box.text).toBe("la O")
    expect(claude.toasts).toEqual(["You changed the words meanwhile: they stay as you left them"])
  })

  test("a key that crosses with the words is neither lost nor written twice", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.type(" y")
    claude.crossing = [[" dime"]]
    await claude.serve(partial("la ONU tiene intención"))
    expect(claude.box).toEqual({ text: "Revisa la ONU tiene intención y dime", cursor: 36 })
    claude.crossing = [["!"]]
    await claude.serve(final("La ONU."))
    expect(claude.box.text).toBe("Revisa La ONU. y dime!")
  })

  test("nor are several, whether they cross with the words or with the first of them", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.type(" y, por favor")
    claude.crossing = [[" d", "i"], ["m"], ["e", "."]]
    await claude.serve(partial("la ONU tiene intención"))
    expect(claude.box).toEqual({ text: "Revisa la ONU tiene intención y, por favor dime.", cursor: 48 })
    // In the middle of the draft, too: right before the words, and after them.
    await claude.type("", 6)
    claude.crossing = [[",", " ya"], [":"]]
    await claude.serve(partial("la ONU"))
    expect(claude.box.text).toBe("Revisa, ya: la ONU y, por favor dime.")
    await claude.type(" sí", 18)
    claude.crossing = [[","], [" ¡ya", "!"]]
    await claude.serve(final("La ONU."))
    expect(claude.box.text).toBe("Revisa, ya: La ONU. sí, ¡ya! y, por favor dime.")
  })

  test("nor is one that the prompt shows long before the plugin knows of it", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    // Soon enough to wait for it, and not.
    for (const lag of [20, 300]) {
      Object.assign(claude.lag, { edit: lag, fill: 20 })
      const typed = claude.type("!")
      await claude.serve(partial(`la ONU tiene ${lag}`))
      await claude.pass(80)
      await typed
    }
    expect(claude.box.text).toBe("la ONU tiene 300!!")
    // With the same words again, there is nothing to write.
    const typed = claude.type("?")
    await claude.serve(partial("la ONU tiene 300"))
    await claude.pass(80)
    await typed
    expect(claude.dimmed).toBe("la ONU tiene 300")
    await claude.serve(final("La ONU"))
    await claude.pass(80)
    expect(claude.box.text).toBe("La ONU!!?")
  })

  test("another plugin may change what is typed", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.type(" xq")
    claude.box = { text: "la ONU porque", cursor: 13 }
    await claude.type(" sí")
    expect(claude.dimmed).toBe("la ONU")
    await claude.serve(final("La ONU"))
    expect(claude.box.text).toBe("La ONU porque sí")
  })

  test("another draft, as one from the history, is not touched", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    // Nor by what was being typed in the one before.
    claude.crossing = [["!"]]
    claude.lag.edit = 40
    const crossed = claude.serve(partial("la ONU tiene"))
    await claude.pass(20)
    await claude.change("history", "lo de ayer")
    await crossed
    await claude.serve(partial("la ONU tiene intención"), final("La ONU tiene"))
    expect(claude.box.text).toBe("lo de ayer")
  })
})

describe("something gets in the way", () => {
  test("Ctrl+C, which empties the prompt, cancels and gives the draft back", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa hoy")
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    const cleared = claude.change("clear", "")
    // Not even the words that arrive just then are written.
    await claude.serve(partial("la ONU tiene"))
    await claude.pass(170)
    await cleared
    expect(claude.box.text).toBe("Revisa hoy")
    expect(claude.requests.at(-1)).toEqual({ type: "cancel", id: "d1" })
    expect(claude.toasts).toEqual(["Dictation cancelled"])
  })

  test("a draft that is not let through comes back, and the dictation goes on", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.change("clear", "")
    await claude.change("engine", "Revisa la ONU")
    await claude.pass(170)
    await claude.serve(partial("la ONU tiene"))
    expect(claude.box.text).toBe("Revisa la ONU tiene")
    expect(claude.toasts).toEqual([])
  })

  test("another plugin keeps the text out of the prompt", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa")
    await claude.dictate()
    claude.isClosed = true
    await claude.serve(final("la ONU"))
    expect(claude.box.text).toBe("Revisa")
    expect(claude.toasts).toEqual(["Another plugin kept the dictation out of the prompt"])
  })

  test("the server dies: what was heard stays, and the next one starts another", async ($, on) => {
    const claude = new Claude($, on)
    await claude.dictate()
    await claude.serve(partial("la ONU"))
    await claude.end(3)
    expect(claude.box.text).toBe("la ONU")
    expect(claude.dimmed).toBe("")
    expect(claude.toasts).toEqual(["media-dictate stopped (exited with 3). The words heard until then stay in the prompt"])
    await claude.dictate("d2")
    await claude.serve(final("tiene", {}, "d2"))
    expect(claude.runs).toEqual(["serve", "serve"])
    expect(claude.box.text).toBe("la ONU tiene")
  })

  test("the microphone does not open", async ($, on) => {
    const claude = new Claude($, on)
    await claude.command()
    await claude.serve({ type: "error", id: "d1", code: "DEVICE_BUSY", message: "x" })
    expect(claude.toasts).toEqual(["Another program is using the microphone"])
  })

  test("media-dictate is not installed, and then it is", async ($, on) => {
    const setup = { isInstalled: false }
    const claude = new Claude($, on, setup)
    await claude.command()
    expect(claude.toasts).toEqual(["media-dictate is not installed, or was not found: /media-dictate:setup sees to it"])
    expect(claude.runs).toEqual([])
    setup.isInstalled = true
    await claude.dictate("d2")
    await claude.serve(final("hola", {}, "d2"))
    expect(claude.box.text).toBe("hola")
  })
})

describe("Space", () => {
  test("held, it dictates until it is released, and types nothing", async ($, on) => {
    const claude = new Claude($, on)
    await claude.type("Revisa ")
    await claude.pass(150)
    await claude.hold(6)
    await claude.serve({ type: "recording", id: "d1", device: "test" }, partial("la ONU"))
    await claude.hold(3)
    expect(claude.box.text).toBe("Revisa la ONU")
    await claude.pass(400)
    expect(claude.requests.at(-1)).toEqual({ type: "stop", id: "d1" })
    await claude.serve(final("La ONU"))
    await claude.type(" ")
    expect(claude.box.text).toBe("Revisa La ONU ")
  })

  test("a repeat that crosses with the words does not take any of them out", async ($, on) => {
    const claude = new Claude($, on)
    await claude.hold(5)
    await claude.serve({ type: "recording", id: "d1", device: "test" })
    claude.crossing = [["   "]]
    await claude.serve(partial("la ONU tiene"))
    expect(claude.box.text).toBe("la ONU tiene")
  })

  test("nor does one that the prompt still shows leave spaces behind", async ($, on) => {
    const claude = new Claude($, on)
    await claude.hold(5)
    await claude.serve({ type: "recording", id: "d1", device: "test" })
    const repeats = claude.type("   ")
    await claude.serve(partial("la ONU tiene"))
    await repeats
    await claude.serve(partial("la ONU tiene intención"))
    expect(claude.box.text).toBe("la ONU tiene intención")
  })

  test("typed or pasted, it is a space", async ($, on) => {
    const claude = new Claude($, on)
    for (const text of ["a", " ", "b", " ".repeat(12), "c  d"]) await claude.type(text)
    expect(claude.box.text).toBe(`a b${" ".repeat(12)}c  d`)
    expect(claude.runs).toEqual([])
  })

  test("with /dictate off, too", { options: { mode: "off" } }, async ($, on) => {
    const claude = new Claude($, on)
    await claude.hold(8)
    expect(claude.box.text).toBe(" ".repeat(8))
    expect(claude.runs).toEqual([])
  })

  test("Claude Code's own voice mode goes first", async ($, on) => {
    const claude = new Claude($, on, { settings: { voice: { enabled: true } } as never })
    await claude.hold(6)
    expect(claude.runs).toEqual([])
    expect(claude.toasts[0]).toMatch(/voice off, or this one with \/dictate off/)
  })
})

describe("another dictation key", () => {
  test("a function key leaves Space alone", { options: { key: " Shift+Ctrl+F8 " } }, async ($, on) => {
    const claude = new Claude($, on)
    await claude.open()
    expect(await claude.hint()).toBe("? for shortcuts · hold Ctrl+Shift+F8 to dictate")
    expect(await claude.command("tap")).toBe("Tap Ctrl+Shift+F8 to start and again to stop")
    await claude.hold(8)
    expect(claude.box.text).toBe(" ".repeat(8))
    expect(claude.runs).toEqual([])
  })

  for (const key of ["g", "super+f8"]) {
    test(`${key} cannot be one, so it is Space`, { options: { key } }, async ($, on) => {
      const claude = new Claude($, on)
      await claude.open()
      expect(claude.toasts).toEqual([`The dictation key cannot be "${key}": use space or a function key, such as f8`])
      await claude.hold(6)
      expect(claude.runs).toEqual(["serve"])
    })
  }
})
