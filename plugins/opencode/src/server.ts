/**
 * The `media-dictate serve` child process: started the first time the user
 * dictates and kept, so the model stays loaded. It ends when it is not used
 * for a while, or if it dies, and the next dictation starts it again.
 */
import { type ChildProcessWithoutNullStreams, spawn } from "node:child_process"
import { LineReader, PROTOCOL, type Request, type ServerEvent, parseEvent } from "./shared/protocol"

/** How long the server has to say it is ready. */
const READY_TIMEOUT_MS = 10_000
/** How much of the server's stderr is kept for error messages. */
const STDERR_TAIL = 2_000

export type DictationEvent = Exclude<ServerEvent, { type: "ready" } | { type: "incompatible" }>

export class DictationServer {
  private child: ChildProcessWithoutNullStreams | undefined
  private ready: Promise<void> | undefined
  private stderr = ""
  private capabilities: readonly string[] = []

  constructor(
    private readonly binary: string,
    /** Every event after `ready`. */
    private readonly onEvent: (event: DictationEvent) => void,
    /** The server ended after it was ready; `reason` says how. */
    private readonly onExit: (reason: string) => void,
  ) {}

  /** Starts the server unless it runs, and resolves once it is ready. */
  start(): Promise<void> {
    this.ready ??= this.spawn()
    return this.ready
  }

  /** Whether the server that is ready has this one of the protocol's capabilities. */
  can(capability: string): boolean {
    return this.capabilities.includes(capability)
  }

  send(request: Request): void {
    this.child?.stdin.write(`${JSON.stringify({ v: PROTOCOL, ...request })}\n`)
  }

  /** Ends the server, if it runs, and resolves once it has. The end of its stdin also closes the microphone. */
  end(): Promise<void> {
    const child = this.child
    this.forget()
    return new Promise((resolve) => {
      if (!child || child.exitCode !== null || child.signalCode !== null) return resolve()
      child.once("exit", () => resolve())
      child.stdin.end()
      child.kill()
    })
  }

  private forget(): void {
    this.child = undefined
    this.ready = undefined
  }

  private spawn(): Promise<void> {
    return new Promise((resolve, reject) => {
      // No shell: the arguments are fixed, and nothing the user says ever
      // reaches a command line.
      const child = spawn(this.binary, ["serve"], { stdio: ["pipe", "pipe", "pipe"], shell: false })
      this.child = child
      this.stderr = ""
      let settled = false
      const settle = (error?: Error) => {
        if (settled) return
        settled = true
        clearTimeout(timer)
        if (error) {
          if (this.child === child) this.forget()
          child.kill()
          reject(error)
        } else resolve()
      }
      const timer = setTimeout(
        () => settle(new Error(`${this.binary} serve did not answer within ${READY_TIMEOUT_MS / 1000} s`)),
        READY_TIMEOUT_MS,
      )

      const reader = new LineReader()
      const handle = (line: string) => {
        const event = parseEvent(line)
        if (event === null) return
        if (event.type === "ready") {
          this.capabilities = event.capabilities
          settle()
        } else if (event.type === "incompatible")
          settle(new Error(`${this.binary} speaks protocol ${String(event.version)}; this plugin needs ${PROTOCOL}`))
        else if (settled && this.child === child) this.onEvent(event)
      }
      // A character may come split between two chunks.
      child.stdout.setEncoding("utf8")
      child.stdout.on("data", (chunk: string) => reader.push(chunk).forEach(handle))
      child.stdout.on("end", () => reader.end().forEach(handle))
      child.stderr.on("data", (chunk: Buffer) => {
        this.stderr = (this.stderr + chunk.toString("utf8")).slice(-STDERR_TAIL)
      })
      // Writing to a server that just died must not take OpenCode down.
      child.stdin.on("error", () => {})
      child.on("error", (error) => settle(error))
      child.on("exit", (code, signal) => {
        const how = signal ? `killed by ${signal}` : `exited with ${code}`
        const detail = this.stderr.trim().split("\n").pop()
        const reason = detail ? `${how}: ${detail}` : how
        if (!settled) {
          settle(new Error(`${this.binary} serve ${reason}`))
          return
        }
        if (this.child !== child) return
        this.forget()
        this.onExit(reason)
      })
    })
  }
}
