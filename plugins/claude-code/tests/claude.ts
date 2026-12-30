/**
 * What stands for Claude Code and for `media-dictate` in the tests: a prompt
 * box that behaves as the real one, a clock that a test can move on, and a
 * `serve` that says what the test has it say.
 */
import type { On, PromptChangeInput, PromptDecoration, PromptEditInput, PromptEditResult, Settings } from "claude-code"
import { type Engine, type MockClock, mock } from "claude-code/testing"

declare const setTimeout: (run: () => void, ms: number) => unknown

interface Box {
  readonly text: string
  readonly cursor: number
}

/** What a program answers: how it ends, and what it writes. */
export interface Answer {
  readonly exitCode?: number
  readonly stdout?: string
  readonly stderr?: string
}

export interface Setup {
  /** What `media-dictate` answers to its arguments. */
  readonly run?: (args: string) => Answer
  /** What the user answers to a question; undefined to leave it. */
  readonly answer?: (question: string, options: readonly string[]) => string | undefined
  /** The settings of Claude Code. */
  readonly settings?: Settings
  /** What the plugin remembers from another session. */
  readonly store?: Readonly<Record<string, unknown>>
  /** Whether `media-dictate` is there. */
  readonly isInstalled?: boolean
}

/** Those of the prompt that the types of the kit leave out. */
interface PromptEvents {
  edit(e: PromptEditInput): Promise<PromptEditResult>
  change(e: PromptChangeInput): Promise<unknown>
}

const CAPABILITIES = ["batch", "cancel", "preview", "paced-preview", "whole-preview"]
export const MODELS = JSON.stringify([
  { name: "base", kind: "whisper", size: 147951465, state: "installed", gpu: null },
  { name: "small", kind: "whisper", size: 487601967, state: "missing", gpu: null },
  { name: "medium", kind: "whisper", size: 1533763059, state: "missing", gpu: null },
  { name: "large-v3-turbo-q5_0", kind: "whisper", size: 574041195, state: "installed", gpu: null },
])

/** `text` with `inputText` in place of a piece of it, and the cursor after it. */
const splice = (text: string, start: number, end: number, inputText: string): Box => ({
  text: text.slice(0, start) + inputText + text.slice(end),
  cursor: start + inputText.length,
})

/** What `is` has that `was` had not, as the one piece that changes. */
function difference(was: string, is: string): { start: number; end: number; inputText: string } {
  let start = 0
  while (start < was.length && start < is.length && was[start] === is[start]) start++
  let tail = 0
  while (tail < was.length - start && tail < is.length - start && was.at(-1 - tail) === is.at(-1 - tail)) tail++
  return { start, end: was.length - tail, inputText: is.slice(start, is.length - tail) }
}

export class Claude {
  private readonly clock: MockClock
  box: Box = { text: "", cursor: 0 }
  decorations: readonly PromptDecoration[] = []
  readonly toasts: string[] = []
  /** The lines that stay in the conversation. */
  readonly lasting: string[] = []
  /** The commands of the plugin. */
  readonly commands: string[] = []
  /** What `serve` was asked for, without the version of the protocol. */
  readonly requests: Record<string, unknown>[] = []
  /** What `media-dictate` was run with, `serve` included. */
  readonly runs: string[] = []
  readonly saved: Record<string, unknown> = {}
  readonly options: Record<string, unknown> = {}
  /** Another plugin keeps everything out of the prompt. */
  isClosed = false
  /**
   * What the user types, one thing after another, right before the next text
   * that the plugin writes gets to the prompt, and before the one after it.
   */
  crossing: (readonly string[])[] = []
  private crossed: Promise<unknown>[] = []
  /** How long an edit that shows takes to get to the plugin, and what the plugin writes to get to the prompt. */
  readonly lag = { edit: 0, fill: 0 }
  /** The edits get to it one at a time. */
  private edits: Promise<unknown> = Promise.resolve()
  /** What the prompt says it has, for a moment after an answer that changes it. */
  private stale: Box | undefined
  private readonly $: Engine
  private readonly prompt: PromptEvents
  private readonly lines: string[] = []
  private hear = () => {}
  private exit: { code: number | null; signal: string | null } | undefined

  constructor($: Engine, on: On, setup: Setup = {}) {
    this.$ = $
    this.prompt = $.prompt as never
    this.clock = mock.clock(on)
    mock.env(on, { HOME: "/home/me", PATH: "relative:/usr/bin:/opt/bin" })
    Object.assign(this.saved, setup.store)
    on("store.get", (_, e) => ({ value: this.saved[e.key] }))
    on("store.set", (_, e) => {
      this.saved[e.key] = e.value
      return { value: undefined }
    })
    on("fs.stat", (_, e) =>
      setup.isInstalled !== false && e.path === "/opt/bin/media-dictate"
        ? { value: { kind: "file", size: 1, mtimeMs: 0 } as never }
        : { deny: `ENOENT: ${e.path}` },
    )
    on("settings.read", () => ({ value: setup.settings ?? {} }))
    on("command.list", () => ({ value: [{ name: "voice", description: "", source: "builtin" }] }))
    on("command.register", (_, e) => {
      this.commands.push(e.name)
      return { value: { command: e.name } }
    })
    on("command.run", () => ({}))
    on("session.start", (_, e) => ({ cwd: e.cwd }))
    on("session.end", () => ({}) as never)
    on("ui.toast", (_, e) => {
      this.toasts.push(e.text)
      return { value: undefined }
    })
    on("ui.log", (_, e) => {
      this.lasting.push(e.text)
      return { value: undefined }
    })
    on("config.set", (_, e) => {
      this.options[e.key] = e.value
      return { value: e.value } as never
    })
    on("tool.call", (_, e) => {
      const [asked] = (e as never as { questions: { question: string; options: { label: string }[] }[] }).questions
      const answer = asked && setup.answer?.(asked.question, asked.options.map(({ label }) => label))
      return answer === undefined ? { deny: "left" } : ({ result: { answers: { [asked!.question]: answer } } } as never)
    })
    this.pretendPrompt(on)
    this.pretendProgram(on, setup)
  }

  private pretendPrompt(on: On): void {
    on("ui.render", (_, e) => {
      const { hint, tail } = e.props as { readonly hint: string; readonly tail?: string }
      return { type: "Text", props: {}, children: [tail === undefined ? hint : `${hint} · ${tail}`] } as never
    })
    on("prompt.read", () => ({ value: { ...(this.stale ?? this.box) } }))
    on("prompt.fill", async (_, e) => {
      const typed = this.crossing.shift()
      if (typed) {
        this.crossed.push(...typed.map((each) => this.type(each)))
        await new Promise<void>((resolve) => setTimeout(resolve, 2))
      }
      if (this.lag.fill > 0) await new Promise<void>((resolve) => setTimeout(resolve, this.lag.fill))
      if (this.isClosed) return { isFilled: false }
      this.box = { text: e.text, cursor: e.cursor ?? e.text.length }
      this.stale = undefined
      this.decorations = e.decorations ?? []
      void this.prompt.change({ ...this.box, origin: { kind: "plugin", name: "media-dictate" } })
      return { isFilled: true }
    })
    on("prompt.edit", (_, { text, start, end, inputText }) => splice(text, start, end, inputText))
    on("prompt.change", (_, { text, cursor }) => ({ text, cursor }))
    on("prompt.submit", (_, e) => ({ text: e.text }) as never)
  }

  private pretendProgram(on: On, { run }: Setup): void {
    const answer = (argv: readonly string[]): Required<Answer> => {
      const args = argv.slice(1).join(" ")
      this.runs.push(args)
      return { exitCode: 0, stdout: "", stderr: "", ...run?.(args) }
    }
    on("process.run", (_, e) => ({ value: { ...answer(e.argv), isStdoutTruncated: false, isStderrTruncated: false } }))
    on("process.spawn", async function* (_, e) {
      const { exitCode, stderr } = answer(e.argv)
      if (stderr !== "") yield { stream: "stderr", text: stderr }
      return { value: { code: exitCode, signal: null } }
    })
    on("process.open", (_, e) => {
      this.runs.push(e.argv.slice(1).join(" "))
      this.exit = undefined
      this.lines.push(`${JSON.stringify({ v: 1, type: "ready", version: "test", capabilities: CAPABILITIES })}\n`)
      return { value: { pid: 1 } }
    })
    on("process.send", (_, e) => {
      const { v, ...request } = JSON.parse(e.text)
      this.requests.push(request)
      return { value: undefined }
    })
    on("process.read", async () => {
      while (this.lines.length === 0 && !this.exit) await new Promise<void>((resolve) => (this.hear = resolve))
      const text = this.lines.shift()
      return { value: text === undefined ? { exit: this.exit as never } : { stream: "stdout", text } }
    })
    on("process.end", () => {
      void this.end(0)
      return { value: undefined }
    })
    on("process.close", () => ({ value: undefined }))
  }

  /** Claude Code starts, or loads the plugin again. */
  async open(isInteractive = true): Promise<void> {
    await this.$.session.start({ cwd: "/work", surface: isInteractive ? "terminal" : null, isInteractive })
  }

  /** The line under the prompt, as `media-dictate` leaves it. */
  async hint(isShellMode = false): Promise<string> {
    const props = { isDraft: false, isWorking: false, hint: "? for shortcuts", ...(isShellMode && { isShellMode }) }
    const line = await this.$.ui.mount({ plugin: "media-dictate", surface: "terminal", component: "PromptHint", props })
    const drawn = await line.findAll({ type: "Text" })
    await line.unmount()
    return drawn.map(({ text }) => text).join("")
  }

  /**
   * Time goes by: what is under way goes on. The dictation key is timed with a
   * clock that no one can move, so this takes as long as it says.
   */
  async pass(ms = 10): Promise<void> {
    for (let i = 0; i < ms; i += 5) {
      await new Promise<void>((resolve) => setTimeout(resolve, 5))
      await this.clock.advance(5)
    }
  }

  /** Much time goes by, at once. */
  async skip(ms: number): Promise<void> {
    await this.clock.advance(ms)
    await this.pass()
  }

  /** `serve` writes these events. */
  async serve(...events: readonly Record<string, unknown>[]): Promise<void> {
    for (const event of events) this.lines.push(`${JSON.stringify({ v: 1, ...event })}\n`)
    this.hear()
    await this.pass()
    while (this.crossed.length > 0) await Promise.all(this.crossed.splice(0))
  }

  /** `serve` ends. */
  async end(code: number): Promise<void> {
    this.exit = { code, signal: null }
    this.hear()
    await this.pass()
  }

  /** `/dictate`, with or without arguments. Returns what it answers. */
  async command(args = ""): Promise<string | undefined> {
    const { text } = await this.$.command.run({ command: "dictate", args } as never)
    await this.pass()
    return text
  }

  /** `/dictate`, and the microphone opens. */
  async dictate(id = "d1"): Promise<void> {
    await this.command()
    await this.serve({ type: "recording", id, device: "test" })
  }

  /**
   * The user types this at the cursor, all at once. The prompt shows it before
   * anyone answers, and then changes what the answer has of its own in it.
   */
  async type(inputText: string, start = this.box.cursor, end = start): Promise<void> {
    const { text, cursor } = this.box
    const expected = splice(text, start, end, inputText)
    this.box = expected
    const edit: PromptEditInput = { origin: { kind: "composer" }, text, cursor, start, end, inputText }
    if (this.lag.edit > 0) await new Promise<void>((resolve) => setTimeout(resolve, this.lag.edit))
    const answering = this.edits.then(() => this.prompt.edit(edit))
    this.edits = answering
    const answer = await answering
    this.decorations = answer.decorations ?? []
    if (answer.text === expected.text) return
    this.stale = this.box
    const other = difference(expected.text, answer.text)
    this.box = splice(this.box.text, other.start, other.end, other.inputText)
    await new Promise<void>((resolve) => setTimeout(resolve, 3))
    this.stale = undefined
  }

  /** Space, held for this many repeats and as a terminal sends it, but for the first wait. */
  async hold(repeats: number): Promise<void> {
    for (let i = 0; i < repeats; i++) {
      await this.type(" ")
      await this.pass(30)
    }
  }

  /** Something other than an edit changes the draft. */
  async change(kind: "clear" | "history" | "engine", text: string): Promise<void> {
    this.box = { text, cursor: text.length }
    await this.prompt.change({ ...this.box, origin: { kind } })
  }

  /** The words that are dimmed: those that may still change. */
  get dimmed(): string {
    return this.decorations.map(({ start, end }) => this.box.text.slice(start, end)).join("|")
  }
}
