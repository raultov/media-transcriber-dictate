/**
 * The protocol `media-dictate serve` speaks: JSON lines on its stdin and
 * stdout, version 1. Only orders, states and text cross it; the audio stays
 * in the binary.
 */

export const PROTOCOL = 1

/** What the plugin asks for. */
export type Request =
  | {
      readonly type: "start"
      readonly id: string
      readonly language?: string
      readonly model?: string
      readonly device?: string
      /** Send the words while they are said. Servers before 0.3.0 ignore it. */
      readonly preview?: boolean
      /** The last one that left no doubt, for a server that has just started. */
      readonly previous_language?: string
    }
  | { readonly type: "stop"; readonly id: string }
  | { readonly type: "cancel"; readonly id: string }

/** What the server reports. Every accepted start ends in one `final`, `cancelled` or `error`. */
export type ServerEvent =
  | { readonly type: "ready"; readonly version: string; readonly capabilities: readonly string[] }
  | { readonly type: "incompatible"; readonly version: unknown }
  | { readonly type: "recording"; readonly id: string; readonly device: string }
  /** The last words so far. The next one replaces it, and only the `final` counts. */
  | { readonly type: "partial"; readonly id: string; readonly text: string }
  | { readonly type: "processing"; readonly id: string; readonly limitReached: boolean }
  | {
      readonly type: "final"
      readonly id: string
      readonly text: string
      /** The language of the text, when the server knows it. */
      readonly language: string | undefined
      /** Whether that is beyond doubt. */
      readonly languageCertain: boolean
      readonly warnings: readonly string[]
    }
  | { readonly type: "cancelled"; readonly id: string }
  | { readonly type: "error"; readonly id: string | null; readonly code: string; readonly message: string }

/**
 * Splits what the server writes into lines: several or part of one per
 * chunk, `\n` or `\r\n`, and UTF-8 characters split between chunks.
 */
export class LineReader {
  private readonly decoder = new TextDecoder("utf-8")
  private rest = ""

  push(chunk: Uint8Array): string[] {
    return this.split(this.rest + this.decoder.decode(chunk, { stream: true }))
  }

  /** What is left once the stream ends. */
  end(): string[] {
    const last = this.rest + this.decoder.decode()
    this.rest = ""
    return last.trim() === "" ? [] : [last.replace(/\r$/, "")]
  }

  private split(text: string): string[] {
    const lines = text.split("\n")
    this.rest = lines.pop() ?? ""
    return lines.map((line) => line.replace(/\r$/, "")).filter((line) => line.trim() !== "")
  }
}

type Fields = Readonly<Record<string, unknown>>

const text = (fields: Fields, key: string): string | undefined =>
  typeof fields[key] === "string" ? (fields[key] as string) : undefined

const strings = (fields: Fields, key: string): string[] => {
  const value = fields[key]
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : []
}

/**
 * One line from the server as an event, or `null` when it is not one this
 * plugin knows: unknown types and fields are ignored, as the protocol asks.
 * A `ready` of another version comes back as `incompatible`.
 */
export function parseEvent(line: string): ServerEvent | null {
  let value: unknown
  try {
    value = JSON.parse(line)
  } catch {
    return null
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null
  const fields = value as Fields
  const type = text(fields, "type")
  if (type === "ready" && fields.v !== PROTOCOL) return { type: "incompatible", version: fields.v }
  if (fields.v !== PROTOCOL) return null
  const id = text(fields, "id")
  switch (type) {
    case "ready":
      return { type, version: text(fields, "version") ?? "?", capabilities: strings(fields, "capabilities") }
    case "recording":
      return id === undefined ? null : { type, id, device: text(fields, "device") ?? "" }
    case "partial": {
      const said = text(fields, "text")
      return id === undefined || said === undefined ? null : { type, id, text: said }
    }
    case "processing":
      return id === undefined ? null : { type, id, limitReached: fields.limit_reached === true }
    case "final": {
      const said = text(fields, "text")
      if (id === undefined || said === undefined) return null
      return {
        type,
        id,
        text: said,
        language: text(fields, "language"),
        languageCertain: fields.language_certain === true,
        warnings: strings(fields, "warnings"),
      }
    }
    case "cancelled":
      return id === undefined ? null : { type, id }
    case "error":
      return {
        type,
        id: id ?? null,
        code: text(fields, "code") ?? "FAILED",
        message: text(fields, "message") ?? "media-dictate failed",
      }
    default:
      return null
  }
}
