/** The words shown in the footer while the user speaks. */

const WIDE = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u

/**
 * The end of `text` that fits in `room` columns, from a whole word on: what
 * was said last is what the user looks for.
 */
export function lastWords(text: string, room: number): string {
  const chars = [...text]
  let width = 0
  let from = chars.length
  while (from > 0) {
    const next = width + (WIDE.test(chars[from - 1] ?? "") ? 2 : 1)
    if (next > room) break
    width = next
    from--
  }
  if (from === 0) return text
  // One more goes for the ellipsis.
  const end = chars.slice(from + 1).join("")
  return `…${end.slice(end.indexOf(" ") + 1)}`
}
