import { describe, expect, test } from "claude-code/testing"
import { Claude } from "./claude.ts"

describe("the start of a session", () => {
  test("gives a person /dictate, and gets the GPU ready", { options: { model: "small" } }, async ($, on) => {
    const claude = new Claude($, on)
    await claude.open()
    expect(claude.commands).toEqual(["dictate"])
    await claude.pass()
    expect(claude.runs).toEqual([])
    await claude.skip(3_000)
    expect(claude.runs).toEqual(["warm-up --model small"])
  })

  test("does nothing where nobody types", async ($, on) => {
    const claude = new Claude($, on)
    await claude.open(false)
    await claude.skip(3_000)
    expect(claude.commands).toEqual([])
    expect(claude.runs).toEqual([])
  })

  test("says nothing if media-dictate is not there, until it is needed", async ($, on) => {
    const claude = new Claude($, on, { isInstalled: false })
    await claude.open()
    await claude.skip(3_000)
    expect(claude.toasts).toEqual([])
  })
})

describe("the line under the prompt", () => {
  test("says how to dictate until the key has done it", async ($, on) => {
    const claude = new Claude($, on)
    await claude.open()
    expect(await claude.hint()).toBe("? for shortcuts · hold Space to dictate")
    expect(await claude.hint(true)).toBe("? for shortcuts")
    expect(await claude.hint()).toBe("? for shortcuts · hold Space to dictate")
    await claude.hold(6)
    expect(claude.saved.used).toBe(true)
    await claude.pass(400)
    await claude.serve({ type: "cancelled", id: "d1" })
    expect(await claude.hint()).toBe("? for shortcuts")
  })

  test("is Claude Code's own for whoever knows", { options: { mode: "tap" } }, async ($, on) => {
    const claude = new Claude($, on, { store: { used: true } })
    await claude.open()
    expect(await claude.hint()).toBe("? for shortcuts")
  })

  test("follows the dictation", async ($, on) => {
    const claude = new Claude($, on)
    await claude.command()
    expect(await claude.hint()).toBe("◌ opening microphone… · Esc cancels")
    await claude.serve({ type: "recording", id: "d1", device: "test" })
    expect(await claude.hint()).toBe("● REC 0:00 · Enter stops · Esc cancels")
    await claude.command()
    expect(await claude.hint()).toBe("transcribing… · Esc cancels")
  })

  test("shell mode has no dictation", async ($, on) => {
    const claude = new Claude($, on)
    await claude.hint(true)
    await claude.command()
    expect(claude.runs).toEqual([])
    expect(claude.toasts).toEqual(["Dictation does not work in shell mode: leave it with Esc and try again"])
  })
})
