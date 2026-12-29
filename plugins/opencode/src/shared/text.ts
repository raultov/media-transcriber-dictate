/** What the dictation writes in the prompt, and what it tells the user. */

/**
 * `text` with the spaces that keep it apart from the draft around the cursor:
 * none next to a blank, after an opening bracket or before punctuation.
 */
export function spaced(before: string, text: string, after: string): string {
  const said = text.trim()
  if (said === "") return ""
  const lead = before === "" || /[\s([{«¿¡]$/.test(before) ? "" : " "
  const trail = after === "" || /^[\s)\]}».,;:!?…]/.test(after) ? "" : " "
  return lead + said + trail
}

/** What a server error means to the user. */
export function describe(code: string, message: string): string {
  switch (code) {
    case "DEVICE_BUSY":
      return "Another program is using the microphone"
    case "DEVICE_LOST":
      return "The microphone was lost while recording; nothing was inserted"
    // Only before 0.6.0, which goes on.
    case "AUDIO_OVERRUN":
      return "Some audio was lost while recording; nothing was inserted. Update media-dictate, which no longer gives up"
    default:
      return message
  }
}

/** What `media-dictate` says went wrong: the last line it wrote. */
export const lastLine = (stderr: string): string | undefined =>
  stderr.trim().split("\n").pop()?.replace(/^error: /, "") || undefined

/** What an error says. */
export const messageOf = (error: unknown): string => (error instanceof Error ? error.message : String(error))

/** The language of a dictation as the user reads it: `ru` is «Russian». */
export function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(["en"], { type: "language" }).of(code) ?? code
  } catch {
    return code
  }
}

/** How long it has been recording: `1:05`. */
export function clock(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000))
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`
}
