import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { PACKAGE, main } from "../bin/setup.mjs"

interface Machine {
  /** Programs on PATH, by name. */
  programs: Record<string, string>
  /** Whether media-dictate runs; an install makes it run. */
  installed: boolean
  /** What `media-dictate doctor --output json` reports missing. */
  missing: { model?: boolean; vad?: boolean; input?: boolean }
  /** Whether OpenCode lists the plugin. */
  registered: boolean
  /** The user's answer to every yes-or-no question; `undefined` when no one can answer. */
  answer?: boolean
  /** The languages in the settings; `undefined` for a media-dictate that has no such command. */
  languages: string[] | undefined
  /** What the user answers, in order, when asked for them. */
  speaks: string[]
  /** `opencode plugin list` times out. */
  listHangs?: boolean
  /** Linux unless it says otherwise. */
  platform?: NodeJS.Platform
  /** Homebrew only loads formulae from trusted taps, as Homebrew 7 does. */
  brewTrust?: boolean
}

/** A fake machine, and what the command did on it. */
function fake(machine: Partial<Machine> = {}) {
  const state: Machine = {
    programs: { opencode: "/usr/bin/opencode" },
    installed: true,
    missing: {},
    registered: false,
    languages: ["es", "en"],
    speaks: [],
    ...machine,
  }
  const ran: string[] = []
  const asked: string[] = []
  const lines: string[] = []
  const item = (wanted: string, problem: boolean | undefined) => ({
    wanted,
    found: problem ? null : `/models/${wanted}`,
    problem: problem ? `${wanted} missing` : null,
  })
  const deps = {
    out: (line: string) => lines.push(line),
    ask: async (question: string) => {
      asked.push(question)
      if (question.includes("languages")) return state.speaks.shift() ?? ""
      return state.answer ? "y" : ""
    },
    which: (name: string) => state.programs[name],
    platform: state.platform ?? "linux",
    binary: () => (state.installed ? "/home/u/.cargo/bin/media-dictate" : "media-dictate"),
    run: (program: string, args: string[]) => {
      const command = [program.split("/").pop(), ...args].join(" ")
      ran.push(command)
      if (args[0] === "trust" && args[1] === "--help") return { code: state.brewTrust ? 0 : 1, stdout: "" }
      if (args[0] === "--version") {
        if (!state.installed) throw new Error("ENOENT")
        return { code: 0, stdout: "media-dictate 0.1.0\n" }
      }
      if (args[0] === "doctor") {
        const report = {
          model: item("base", state.missing.model),
          vad: item("vad", state.missing.vad),
          input: item("Mic", state.missing.input),
        }
        return { code: state.missing.model ? 3 : 0, stdout: JSON.stringify(report) }
      }
      if (args[0] === "languages") {
        if (!state.languages || args.includes("klingon")) return { code: 2, stdout: "" }
        if (args[1] !== "--output") state.languages = args.slice(1)
        return { code: 0, stdout: JSON.stringify({ languages: state.languages }) }
      }
      if (command.endsWith("plugin list")) {
        if (state.listHangs) throw new Error("spawnSync opencode ETIMEDOUT")
        return { code: 0, stdout: state.registered ? `x 0.1.0 ${PACKAGE}@0.1.0` : "" }
      }
      if (/^(brew install|npm install|powershell)/.test(command)) state.installed = true
      if (args[0] === "models") state.missing = { ...state.missing, [args[2] === "vad" ? "vad" : "model"]: false }
      return { code: 0, stdout: "" }
    },
  }
  return { deps, ran, asked, lines, state }
}

/** What changed the machine: not the lookups. */
const changes = (ran: string[]) =>
  ran.filter((c) => !/--version|--help|doctor|--output json|plugin list$/.test(c))

describe("setup", () => {
  test("a ready machine only gets the plugin added, after asking", async () => {
    const machine = fake({ answer: true })
    assert.equal(await main([], machine.deps), 0)
    assert.deepEqual(changes(machine.ran), [`opencode plugin add ${PACKAGE}`])
    assert.equal(machine.asked.length, 1)
    assert.match(machine.lines.join("\n"), /hold Space/)
  })

  test("an installed plugin is left alone", async () => {
    const machine = fake({ registered: true })
    assert.equal(await main(["setup"], machine.deps), 0)
    assert.deepEqual(changes(machine.ran), [])
    assert.deepEqual(machine.asked, [])
  })

  test("installs media-dictate with Homebrew first, then npm", async () => {
    const brew = fake({ installed: false, answer: true, programs: { brew: "/opt/homebrew/bin/brew", npm: "/usr/bin/npm" } })
    assert.equal(await main([], brew.deps), 0)
    assert.equal(changes(brew.ran)[0], "brew install raultov/tap/media-transcriber-dictate")
    const npm = fake({ installed: false, answer: true, programs: { npm: "/usr/bin/npm", opencode: "/usr/bin/opencode" } })
    assert.equal(await main([], npm.deps), 0)
    assert.equal(changes(npm.ran)[0], "npm install -g @raultov/media-transcriber-dictate")
  })

  test("a Homebrew that wants trusted taps trusts the formula first, and says so", async () => {
    const machine = fake({ installed: false, answer: true, brewTrust: true, programs: { brew: "/usr/bin/brew" } })
    assert.equal(await main([], machine.deps), 0)
    assert.deepEqual(changes(machine.ran).slice(0, 2), [
      "brew trust --formula raultov/tap/media-transcriber-dictate",
      "brew install raultov/tap/media-transcriber-dictate",
    ])
    assert.match(machine.lines.join("\n"), /brew trust --formula .* && brew install/)
  })

  test("on Windows it installs the .exe, even with npm there", async () => {
    const machine = fake({
      platform: "win32",
      installed: false,
      answer: true,
      programs: { npm: "C:/nodejs/npm.cmd", powershell: "C:/Windows/powershell.exe", opencode: "C:/npm/opencode.cmd" },
    })
    assert.equal(await main([], machine.deps), 0)
    const [install, ...rest] = changes(machine.ran)
    assert.match(install ?? "", /^powershell\.exe .*irm https:.*-installer\.ps1 \| iex$/)
    assert.deepEqual(rest, [`opencode.cmd plugin add ${PACKAGE}`])
    // The command it shows can be pasted.
    assert.match(machine.lines.join("\n"), /-Command "irm https:\S+-installer\.ps1 \| iex"/)
  })

  test("with nothing to install it with, it says how, and stops", async () => {
    for (const [platform, installer] of [["linux", /installer\.sh \| sh/], ["win32", /installer\.ps1 \| iex"/]] as const) {
      const machine = fake({ platform, installed: false, programs: {} })
      assert.equal(await main([], machine.deps), 1)
      assert.deepEqual(changes(machine.ran), [])
      assert.match(machine.lines.join("\n"), installer)
    }
  })

  test("nothing runs when the user says no, or no one can answer", async () => {
    const machine = fake({ installed: false, answer: false, programs: { brew: "/usr/bin/brew" } })
    assert.equal(await main([], machine.deps), 1)
    assert.deepEqual(changes(machine.ran), [])
    assert.match(machine.lines.join("\n"), /brew install raultov\/tap\/media-transcriber-dictate/)
  })

  test("downloads the missing model, and offers the VAD model", async () => {
    const machine = fake({ answer: true, missing: { model: true, vad: true } })
    assert.equal(await main([], machine.deps), 0)
    assert.deepEqual(changes(machine.ran), [
      "media-dictate models download base",
      "media-dictate models download vad",
      `opencode plugin add ${PACKAGE}`,
    ])
  })

  test("asks for the languages until they are right, unless the settings name them", async () => {
    const speaks = ["es, en;ru", "es klingon", " es,en  russian "]
    const machine = fake({ registered: true, languages: [], speaks })
    assert.equal(await main([], machine.deps), 0)
    // The first answer never got to a command line.
    assert.deepEqual(changes(machine.ran), ["media-dictate languages es klingon", "media-dictate languages es en russian"])
    assert.equal(machine.asked.length, 3)
    assert.match(machine.asked[0] ?? "", /mother tongue first/)

    const again = fake({ registered: true, languages: ["es", "en"] })
    assert.equal(await main([], again.deps), 0)
    assert.deepEqual(again.asked, [])
    assert.match(again.lines.join("\n"), /languages: es, en/)
  })

  test("any language is fine, and it says how to name them later", async () => {
    for (const [argv, asked] of [[[], 1], [["--yes"], 0]] as const) {
      const machine = fake({ registered: true, languages: [] })
      assert.equal(await main([...argv], machine.deps), 0)
      assert.deepEqual(changes(machine.ran), [])
      assert.equal(machine.asked.length, asked)
      assert.match(machine.lines.join("\n"), /\/dictate languages/)
    }
  })

  test("a media-dictate that has no languages command is not asked about", async () => {
    const machine = fake({ registered: true, languages: undefined })
    assert.equal(await main([], machine.deps), 0)
    assert.deepEqual(machine.asked, [])
    assert.doesNotMatch(machine.lines.join("\n"), /languages/)
  })

  test("--yes does every step without asking", async () => {
    const machine = fake({ installed: false, missing: { model: true }, programs: { npm: "/usr/bin/npm", opencode: "/o" } })
    assert.equal(await main(["--yes"], machine.deps), 0)
    assert.deepEqual(machine.asked, [])
    assert.equal(changes(machine.ran).length, 3)
  })

  test("an OpenCode that cannot list its plugins still gets the question", async () => {
    const machine = fake({ listHangs: true, answer: true })
    assert.equal(await main([], machine.deps), 0)
    assert.deepEqual(changes(machine.ran), [`opencode plugin add ${PACKAGE}`])
  })

  test("without OpenCode it says how to add the plugin later", async () => {
    const machine = fake({ programs: {} })
    assert.equal(await main([], machine.deps), 0)
    assert.match(machine.lines.join("\n"), new RegExp(`opencode plugin add ${PACKAGE}`))
  })
})

describe("remove", () => {
  test("takes the plugin out of OpenCode after asking", async () => {
    const machine = fake({ answer: true })
    assert.equal(await main(["remove"], machine.deps), 0)
    assert.deepEqual(changes(machine.ran), [`opencode plugin remove ${PACKAGE}`])
    assert.match(machine.lines.join("\n"), /npm uninstall -g/)
  })

  test("on Windows it says which file to delete", async () => {
    const machine = fake({ platform: "win32", answer: true })
    assert.equal(await main(["remove"], machine.deps), 0)
    assert.match(machine.lines.join("\n"), /delete .*media-dictate to uninstall it/)
  })
})

describe("arguments", () => {
  test("help and unknown commands", async () => {
    assert.equal(await main(["--help"], fake().deps), 0)
    assert.equal(await main(["frobnicate"], fake().deps), 2)
    assert.equal(await main(["setup", "remove"], fake().deps), 2)
  })
})
