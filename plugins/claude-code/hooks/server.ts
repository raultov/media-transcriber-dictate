/**
 * The `media-dictate serve` child process: started the first time the user
 * dictates and kept, so the model stays loaded. It ends when it is not used
 * for a while, or if it dies, and the next dictation starts it again. Claude
 * Code ends it with the session, or when the plugin is reloaded.
 */
import type { EngineInterface } from "claude-code"
import { LineReader, PROTOCOL, type Request, type ServerEvent, parseEvent } from "./shared/protocol.ts"
import { lastLine, messageOf } from "./shared/text.ts"

/** How long the server has to say it is ready. */
const READY_TIMEOUT_MS = 10_000
/** How much of the server's stderr is kept for error messages. */
const STDERR_TAIL = 2_000

export type DictationEvent = Exclude<ServerEvent, { type: "ready" } | { type: "incompatible" }>

/** Who hears the server. */
export interface Listener {
  /** Every event after `ready`. */
  readonly onEvent: (event: DictationEvent) => void
  /** The server ended after it was ready; `reason` says how. */
  readonly onExit: (reason: string) => void
}

type Child = Awaited<ReturnType<EngineInterface["process"]["open"]>>["token"]

interface Server {
  readonly child: Child
  capabilities: readonly string[]
}

let server: Server | undefined
/** Settles once the server that was started last is ready. */
let ready: Promise<void> | undefined

/** Starts `binary` unless it runs, and resolves once it is ready. */
export function startServer($: EngineInterface, binary: string, listener: Listener): Promise<void> {
  ready ??= open($, binary, listener).catch((error: unknown) => {
    // Whatever it is, it may not know that the end of its input ends it.
    if (server) $.process.close({ token: server.child }).catch(() => {})
    server = undefined
    ready = undefined
    throw error
  })
  return ready
}

/** Whether the server that is ready has this one of the protocol's capabilities. */
export const serverCan = (capability: string): boolean => server?.capabilities.includes(capability) ?? false

export function send($: EngineInterface, request: Request): void {
  if (!server) return
  // Writing to one that just died fails, and its end is told elsewhere.
  $.process.send({ token: server.child, text: `${JSON.stringify({ v: PROTOCOL, ...request })}\n` }).catch(() => {})
}

/** Ends the server: the end of its input closes the microphone, and then it exits. */
export function endServer($: EngineInterface): void {
  if (server) $.process.end({ token: server.child }).catch(() => {})
  server = undefined
  ready = undefined
}

async function open($: EngineInterface, binary: string, listener: Listener): Promise<void> {
  // No shell: the arguments are fixed, and nothing the user says ever reaches
  // a command line.
  const { token } = await $.process.open({ argv: [binary, "serve"] })
  const opened: Server = { child: token, capabilities: [] }
  server = opened
  await new Promise<void>((resolve, reject) => {
    let isReady = false
    const late = $.clock.after(READY_TIMEOUT_MS, () =>
      reject(new Error(`${binary} serve did not answer within ${READY_TIMEOUT_MS / 1000} s`)),
    )
    const onLine = (line: string) => {
      const event = parseEvent(line)
      if (event === null) return
      if (event.type === "ready") {
        opened.capabilities = event.capabilities
        isReady = true
        late.cancel()
        resolve()
      } else if (event.type === "incompatible") {
        reject(new Error(`${binary} speaks protocol ${String(event.version)}; this plugin needs ${PROTOCOL}`))
      } else if (isReady && server === opened) listener.onEvent(event)
    }
    const onEnd = (reason: string) => {
      late.cancel()
      if (!isReady) reject(new Error(`${binary} serve ${reason}`))
      else if (server === opened) {
        server = undefined
        ready = undefined
        listener.onExit(reason)
      }
    }
    listen($, token, onLine).then(onEnd, (error: unknown) => onEnd(messageOf(error)))
  })
}

/** Reads what the child writes until it ends, and says how it did. */
async function listen($: EngineInterface, child: Child, onLine: (line: string) => void): Promise<string> {
  const lines = new LineReader()
  let stderr = ""
  for (;;) {
    const piece = await $.process.read({ token: child })
    if ("exit" in piece) {
      lines.end().forEach(onLine)
      const { code, signal } = piece.exit
      const how = signal ? `killed by ${signal}` : `exited with ${code}`
      const detail = lastLine(stderr)
      return detail ? `${how}: ${detail}` : how
    }
    if (!("text" in piece)) continue
    if (piece.stream === "stdout") lines.push(piece.text).forEach(onLine)
    else stderr = (stderr + piece.text).slice(-STDERR_TAIL)
  }
}
