#!/usr/bin/env node
// @ts-check
/**
 * `npx @raultov/opencode-media-dictate [setup | remove] [--yes]`: gets
 * dictation working in OpenCode, or takes the plugin out again. Every step
 * that changes the machine is shown first and asks before it runs, unless
 * `--yes`.
 */
import { spawnSync } from "node:child_process"
import { realpathSync } from "node:fs"
import { createInterface } from "node:readline/promises"
import { fileURLToPath } from "node:url"
import { findBinary, which } from "../src/binary.js"

export const PACKAGE = "@raultov/opencode-media-dictate"
const BINARY_PACKAGE = "@raultov/media-transcriber-dictate"
const FORMULA = "raultov/tap/media-transcriber-dictate"
const RELEASES = "https://github.com/raultov/media-transcriber-dictate/releases/latest/download"
/** What the PowerShell installer is run with, on Windows. */
const POWERSHELL_ARGS = [
  "-NoProfile",
  "-ExecutionPolicy",
  "Bypass",
  "-Command",
  `irm ${RELEASES}/media-transcriber-dictate-installer.ps1 | iex`,
]

const HELP = `Usage: npx ${PACKAGE} [setup | remove] [--yes]

  setup   (default) Install media-dictate if it is missing, download a Whisper
          model if none is installed, ask for the languages you dictate in,
          and add this plugin to OpenCode.
  remove  Take this plugin out of OpenCode. media-dictate and its models stay.

  --yes   Do every step without asking.`

/**
 * @typedef {object} Run
 * @property {number | null} code
 * @property {string} stdout
 */

/**
 * What the command needs from the machine, so it can be tested without one.
 *
 * @typedef {object} Deps
 * @property {(line: string) => void} out
 * @property {(question: string) => Promise<string>} ask answers nothing when no one can answer
 * @property {(program: string, args: string[], capture?: boolean) => Run} run
 * @property {(name: string) => string | undefined} which
 * @property {() => string} binary where media-dictate is, looked up again after an install
 * @property {NodeJS.Platform} platform
 */

/**
 * @typedef {object} Step
 * @property {string} program
 * @property {string[]} args
 */

/**
 * Whether this Homebrew only loads formulae from taps the user trusts, as
 * Homebrew 7 does.
 *
 * @param {string} brew
 * @param {Deps} deps
 */
function brewTrusts(brew, deps) {
  try {
    return deps.run(brew, ["trust", "--help"], true).code === 0
  } catch {
    return false
  }
}

/**
 * @param {string} question
 * @param {Deps} deps
 */
const confirm = async (question, deps) => /^y(es)?$/i.test(await deps.ask(`${question} [y/N] `))

/**
 * How to install media-dictate on this machine: the commands, in order.
 *
 * Windows gets the PowerShell installer, also when npm is there: npm only
 * leaves a `.cmd` on PATH, and the plugin needs the `.exe`.
 *
 * @param {Deps} deps
 * @returns {Step[] | undefined}
 */
function installer(deps) {
  if (deps.platform === "win32") {
    const powershell = deps.which("powershell")
    return powershell ? [{ program: powershell, args: POWERSHELL_ARGS }] : undefined
  }
  const brew = deps.which("brew")
  if (brew) {
    const trust = { program: brew, args: ["trust", "--formula", FORMULA] }
    const install = { program: brew, args: ["install", FORMULA] }
    return brewTrusts(brew, deps) ? [trust, install] : [install]
  }
  const npm = deps.which("npm")
  if (npm) return [{ program: npm, args: ["install", "-g", BINARY_PACKAGE] }]
  return undefined
}

/**
 * @param {Step[]} steps
 */
const commandLine = (steps) =>
  steps
    .map((step) => [step.program.split(/[\\/]/).pop(), ...step.args.map((arg) => (arg.includes(" ") ? `"${arg}"` : arg))])
    .map((words) => words.join(" "))
    .join(" && ")

/**
 * @param {string} binary
 * @param {Deps} deps
 * @returns {string | undefined} `media-dictate X.Y.Z`, or nothing when it does not run
 */
function versionOf(binary, deps) {
  try {
    const run = deps.run(binary, ["--version"], true)
    return run.code === 0 ? run.stdout.trim() : undefined
  } catch {
    return undefined
  }
}

/**
 * @typedef {object} Item
 * @property {string} wanted
 * @property {string | null} found
 * @property {string | null} problem
 */

/**
 * `media-dictate doctor`, read from its JSON.
 *
 * @param {string} binary
 * @param {Deps} deps
 * @returns {{ model: Item, vad: Item, input: Item } | undefined}
 */
function doctor(binary, deps) {
  try {
    return JSON.parse(deps.run(binary, ["doctor", "--output", "json"], true).stdout)
  } catch {
    return undefined
  }
}

/**
 * @param {boolean} yes
 * @param {Deps} deps
 * @returns {Promise<boolean>} whether media-dictate runs now
 */
async function ensureBinary(yes, deps) {
  const found = versionOf(deps.binary(), deps)
  if (found) {
    deps.out(`✓ ${found}: ${deps.binary()}`)
    return true
  }
  const install = installer(deps)
  if (!install) {
    deps.out("media-dictate is not installed, and there is nothing here to install it with. Install it with:")
    deps.out(
      deps.platform === "win32"
        ? `  ${commandLine([{ program: "powershell", args: POWERSHELL_ARGS }])}`
        : `  curl --proto '=https' --tlsv1.2 -LsSf ${RELEASES}/media-transcriber-dictate-installer.sh | sh`,
    )
    deps.out("then run this again.")
    return false
  }
  deps.out(`media-dictate is not installed. It can be installed with: ${commandLine(install)}`)
  if (!yes && !(await confirm("Install it now?", deps))) {
    deps.out("Install it, then run this again.")
    return false
  }
  if (install.some((step) => deps.run(step.program, step.args).code !== 0)) {
    deps.out("The installation failed; see above.")
    return false
  }
  const installed = versionOf(deps.binary(), deps)
  if (!installed) {
    deps.out("media-dictate was installed but cannot be found: open a new terminal and run this again.")
    return false
  }
  deps.out(`✓ ${installed}: ${deps.binary()}`)
  return true
}

/**
 * Downloads the model the settings ask for, and offers the VAD model.
 *
 * @param {boolean} yes
 * @param {Deps} deps
 * @returns {Promise<boolean>} whether a model is there
 */
async function ensureModels(yes, deps) {
  const binary = deps.binary()
  const report = doctor(binary, deps)
  if (!report) {
    deps.out("! media-dictate doctor did not answer; run it to see why.")
    return false
  }
  const model = report.model.wanted
  if (report.model.problem) {
    if (/[\\/]|\.bin$/.test(model)) {
      deps.out(`! ${report.model.problem}`)
      return false
    }
    deps.out(`The Whisper model '${model}' is not installed.`)
    if (!yes && !(await confirm(`Download it now (media-dictate models download ${model})?`, deps))) {
      deps.out(`Download it with: media-dictate models download ${model}`)
      return false
    }
    if (deps.run(binary, ["models", "download", model]).code !== 0) {
      deps.out("The download failed; see above.")
      return false
    }
  } else {
    deps.out(`✓ model ${model}: ${report.model.found}`)
  }
  if (report.vad.problem) {
    const question = "Download the VAD model too (0.8 MiB), which cuts the silence out?"
    if (yes || (await confirm(question, deps))) deps.run(binary, ["models", "download", "vad"])
  }
  if (report.input.problem) deps.out(`! microphone: ${report.input.problem}`)
  return true
}

/**
 * The languages in the settings of media-dictate, none for any.
 *
 * @param {string} binary
 * @param {Deps} deps
 * @returns {string[] | undefined} nothing with a media-dictate before 0.5.0, which has no such command
 */
function languagesOf(binary, deps) {
  try {
    return JSON.parse(deps.run(binary, ["languages", "--output", "json"], true).stdout).languages
  } catch {
    return undefined
  }
}

/**
 * Asks which languages the user dictates in, unless the settings say it. A
 * dictation works without them, only with more mistakes.
 *
 * @param {boolean} yes
 * @param {Deps} deps
 */
async function ensureLanguages(yes, deps) {
  const binary = deps.binary()
  const languages = languagesOf(binary, deps)
  if (!languages) return
  if (languages.length > 0) {
    deps.out(`✓ languages: ${languages.join(", ")}`)
    return
  }
  while (!yes) {
    const answer = await deps.ask(
      "Which languages will you dictate in? Your mother tongue first, such as es en ru, or Enter for any: ",
    )
    const wanted = answer.split(/[\s,]+/).filter((word) => word !== "")
    if (wanted.length === 0) break
    // Nothing else is a code or a name, and this goes to a command line.
    const valid = wanted.every((word) => /^[a-z]+$/i.test(word))
    if (valid && deps.run(binary, ["languages", ...wanted]).code === 0) return
    if (!valid) deps.out("Use codes such as es, or names in English such as spanish.")
  }
  deps.out("Any language will be detected. If you dictate in a few, name them: /dictate languages in OpenCode.")
}

/**
 * Whether OpenCode lists the plugin. When it cannot say, for example
 * because its service does not start, the answer is no and the user is
 * asked to add it.
 *
 * @param {string} opencode
 * @param {Deps} deps
 */
function listed(opencode, deps) {
  try {
    return deps.run(opencode, ["plugin", "list"], true).stdout.includes(PACKAGE)
  } catch {
    return false
  }
}

/**
 * @param {boolean} yes
 * @param {Deps} deps
 * @returns {Promise<number>}
 */
async function setup(yes, deps) {
  if (!(await ensureBinary(yes, deps)) || !(await ensureModels(yes, deps))) return 1
  await ensureLanguages(yes, deps)
  const opencode = deps.which("opencode")
  if (!opencode) {
    deps.out(`OpenCode is not installed here. Once it is: opencode plugin add ${PACKAGE}`)
    return 0
  }
  if (listed(opencode, deps)) {
    deps.out("✓ the plugin is in OpenCode already")
  } else if (yes || (await confirm(`Add the plugin to OpenCode (opencode plugin add ${PACKAGE})?`, deps))) {
    if (deps.run(opencode, ["plugin", "add", PACKAGE]).code !== 0) {
      deps.out("OpenCode could not add the plugin; see above.")
      return 1
    }
  } else {
    deps.out(`Add it with: opencode plugin add ${PACKAGE}`)
    return 0
  }
  deps.out("Ready. In OpenCode, hold Space to dictate and release it to insert the text; Esc cancels.")
  return 0
}

/**
 * @param {boolean} yes
 * @param {Deps} deps
 * @returns {Promise<number>}
 */
async function remove(yes, deps) {
  const opencode = deps.which("opencode")
  if (!opencode) {
    deps.out("OpenCode is not installed here: nothing to remove.")
    return 0
  }
  if (!yes && !(await confirm(`Remove the plugin from OpenCode (opencode plugin remove ${PACKAGE})?`, deps))) {
    return 1
  }
  const code = deps.run(opencode, ["plugin", "remove", PACKAGE]).code
  const uninstall =
    deps.platform === "win32"
      ? `delete ${deps.binary()} to uninstall it`
      : `uninstall it with brew uninstall or npm uninstall -g ${BINARY_PACKAGE}`
  deps.out(`media-dictate and its models stay; ${uninstall}.`)
  return code === 0 ? 0 : 1
}

/**
 * @param {string[]} argv
 * @param {Deps} deps
 * @returns {Promise<number>} the exit code
 */
export async function main(argv, deps) {
  const yes = argv.includes("--yes") || argv.includes("-y")
  const words = argv.filter((arg) => !arg.startsWith("-"))
  if (argv.includes("--help") || argv.includes("-h") || words.length > 1) {
    deps.out(HELP)
    return words.length > 1 ? 2 : 0
  }
  switch (words[0] ?? "setup") {
    case "setup":
      return setup(yes, deps)
    case "remove":
      return remove(yes, deps)
    default:
      deps.out(HELP)
      return 2
  }
}

/** @type {Deps["run"]} */
function run(program, args, capture = false) {
  // Package managers are .cmd scripts on Windows, which need a shell; the
  // arguments are fixed strings.
  const shell = process.platform === "win32" && /\.(cmd|bat)$/i.test(program)
  // Started from PowerShell 7, Windows PowerShell would look for its modules
  // where PowerShell 7 keeps its own, and fail to load them.
  const { PSModulePath: _, ...env } = process.env
  // A lookup shows nothing: when it fails, the answer is only unknown.
  const result = spawnSync(program, args, {
    stdio: capture ? ["ignore", "pipe", "pipe"] : "inherit",
    encoding: "utf8",
    env,
    shell,
    // A lookup must not hang the setup; installs and downloads take long.
    timeout: capture ? 20_000 : undefined,
  })
  if (result.error) throw result.error
  return { code: result.status, stdout: result.stdout ?? "" }
}

/** @type {Deps["ask"]} */
async function ask(question) {
  if (!process.stdin.isTTY) return ""
  const prompt = createInterface({ input: process.stdin, output: process.stdout })
  try {
    return (await prompt.question(question)).trim()
  } finally {
    prompt.close()
  }
}

const invoked = process.argv[1] ? realpathSync(process.argv[1]) : ""
if (invoked === realpathSync(fileURLToPath(import.meta.url))) {
  process.exitCode = await main(process.argv.slice(2), {
    out: (line) => console.log(line),
    ask,
    run,
    which: (name) => which(name),
    binary: () => findBinary(undefined),
    platform: process.platform,
  })
}
