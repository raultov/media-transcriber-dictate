import { describe, expect, test } from "claude-code/testing"
import { type Answer, Claude, MODELS } from "./claude.ts"

const KNOWN = [
  { code: "en", name: "English" },
  { code: "es", name: "Spanish" },
  { code: "ru", name: "Russian" },
]

/** A `media-dictate` that knows its models and keeps the languages it is told. */
function program(answers: Readonly<Record<string, Answer>> = {}) {
  let chosen: string[] = []
  return (args: string): Answer => {
    if (args in answers) return answers[args] ?? {}
    if (args === "models list --output json") return { stdout: MODELS }
    if (args === "models list") return { stdout: "* base  141 MiB  installed\n  small  465 MiB  missing\n" }
    if (args.startsWith("languages")) {
      const wanted = args.replace("languages --output json --", "").trim()
      if (wanted !== "") chosen = wanted === "any" ? [] : wanted.split(" ")
      return { stdout: JSON.stringify({ languages: chosen, known: KNOWN }) }
    }
    return {}
  }
}

describe("/dictate", () => {
  test("hold, tap and off are kept as options of the plugin", async ($, on) => {
    const claude = new Claude($, on)
    expect(await claude.command("tap")).toBe("Tap Space to start, on an empty prompt, and again to stop")
    expect(await claude.command(" OFF ")).toBe("Space only types now; /dictate still dictates")
    expect(claude.options).toEqual({ "media-dictate.mode": "off" })
  })

  test("what it does not know changes nothing", async ($, on) => {
    const claude = new Claude($, on)
    expect(await claude.command("voice")).toMatch(/does not exist: use hold, tap, off, model or languages/)
    expect(claude.options).toEqual({})
  })
})

describe("/dictate model", () => {
  test("by its name, by a part of it, or back to the settings", { options: { model: "base" } }, async ($, on) => {
    const claude = new Claude($, on, { run: program() })
    expect(await claude.command("model turbo")).toBe("Dictation model: large-v3-turbo-q5_0")
    expect(claude.options).toEqual({ "media-dictate.model": "large-v3-turbo-q5_0" })
    expect(await claude.command("model default")).toBe("Dictation model: base, from the settings of media-dictate")
    expect(claude.options).toEqual({ "media-dictate.model": "from the settings" })
    expect(await claude.command("model nada")).toMatch(/There is no model nada: use base, small, medium/)
  })

  test("alone, it asks and says what to expect of each", async ($, on) => {
    let seen: readonly string[] = []
    const answer = (_: string, options: readonly string[]) => {
      seen = options
      return options[3]
    }
    const claude = new Claude($, on, { run: program(), answer })
    expect(await claude.command("model")).toBe("Dictation model: large-v3-turbo-q5_0")
    expect(seen[0]).toBe("base · fastest · in use")
    expect(seen[1]).toBe("small · better, 3 times the wait · to download, 465 MiB")
  })

  test("leaving the question leaves the model as it was", async ($, on) => {
    const claude = new Claude($, on, { run: program() })
    expect(await claude.command("model")).toBeUndefined()
    expect(claude.options).toEqual({})
  })

  test("one that is not there is downloaded if the user agrees", async ($, on) => {
    const answers = ["Cancel", "Download it"]
    const claude = new Claude($, on, { run: program(), answer: () => answers.shift() })
    expect(await claude.command("model small")).toBeUndefined()
    expect(claude.runs).not.toContain("models download small")
    expect(await claude.command("model small")).toMatch(/^Downloading small/)
    await claude.pass()
    expect(claude.runs).toContain("models download small")
    expect(claude.options).toEqual({ "media-dictate.model": "small" })
    expect(claude.lasting).toEqual(["small is downloaded: it is the dictation model from now on"])
  })

  test("a download does not cut a dictation short", async ($, on) => {
    const claude = new Claude($, on, { run: program(), answer: () => "Download it" })
    await claude.dictate()
    await claude.command("model small")
    expect(claude.options).toEqual({})
    // Nor does anything cut the download short.
    expect(await claude.command("tap")).toBe("Still downloading small: wait for it to end")
    await claude.serve({ type: "final", id: "d1", text: "la ONU", warnings: [] })
    await claude.pass(320)
    expect(claude.box.text).toBe("la ONU")
    expect(claude.options).toEqual({ "media-dictate.model": "small" })
  })

  test("a download that fails says why", async ($, on) => {
    const failed = { "models download small": { exitCode: 5, stderr: "50 %\nerror: no route to the host\n" } }
    const claude = new Claude($, on, { run: program(failed), answer: () => "Download it" })
    await claude.command("model small")
    expect(claude.toasts).toEqual(["small was not downloaded: no route to the host"])
    expect(claude.lasting).toEqual(claude.toasts)
    expect(claude.options).toEqual({})
  })

  test("the one in the options is the one that dictates", { options: { model: "small" } }, async ($, on) => {
    const claude = new Claude($, on)
    await claude.command()
    expect(claude.requests).toEqual([{ type: "start", id: "d1", model: "small", preview: true }])
  })
})

describe("/dictate languages", () => {
  test("they are named, or typed when it asks", async ($, on) => {
    const answers = ["spanish, en", "Any language, with more mistakes", undefined]
    const claude = new Claude($, on, { run: program(), answer: () => answers.shift() })
    expect(await claude.command("languages es ru")).toBe("Dictation languages: Spanish and Russian")
    await claude.command("languages")
    expect(claude.runs.at(-1)).toBe("languages --output json -- spanish en")
    expect(await claude.command("languages")).toBe("Dictation languages: any")
    expect(await claude.command("languages")).toBeUndefined()
  })

  test("says what media-dictate says of a language there is not", async ($, on) => {
    const failed = { "languages --output json -- klingon": { exitCode: 4, stderr: "error: Unknown language 'klingon'\n" } }
    const claude = new Claude($, on, { run: program(failed) })
    expect(await claude.command("languages klingon")).toBe("Unknown language 'klingon'")
  })

  test("they need a media-dictate that has them", async ($, on) => {
    const old = { "languages --output json -- es": { exitCode: 2, stderr: "error: unrecognized subcommand 'languages'\n" } }
    const claude = new Claude($, on, { run: program(old) })
    expect(await claude.command("languages es")).toBe("The languages need media-dictate 0.5.0 or later: update it")
  })

  test("are suggested once to whoever dictates in several", async ($, on) => {
    const claude = new Claude($, on, { run: program() })
    for (const [i, language] of ["es", "es", "ru", "en"].entries()) {
      const id = `d${i + 1}`
      await claude.dictate(id)
      await claude.serve({ type: "final", id, text: "hola", language, language_certain: true, warnings: [] })
    }
    const suggested = claude.toasts.filter((toast) => toast.includes("name them"))
    expect(suggested).toEqual([expect.stringContaining("You dictate in Spanish and Russian")])
    expect(claude.saved.spoken).toEqual({ codes: ["es", "ru"], told: true })
  })
})
