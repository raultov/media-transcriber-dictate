/**
 * The languages the user dictates in. `media-dictate` keeps them in its
 * settings, the mother tongue first: an accent sounds like it, so the others
 * need less to be recognized.
 */

export interface Language {
  readonly code: string
  /** In English. */
  readonly name: string
}

export interface Languages {
  /** The codes in the settings, the mother tongue first. None for any language. */
  readonly chosen: readonly string[]
  /** Those Whisper knows. */
  readonly known: readonly Language[]
}

/** `media-dictate languages`, as JSON. */
export function parseLanguages(json: string): Languages {
  const report: Readonly<Record<string, unknown>> | null = JSON.parse(json)
  const list = (value: unknown): readonly unknown[] => (Array.isArray(value) ? value : [])
  return {
    chosen: list(report?.languages).filter((code) => typeof code === "string"),
    known: list(report?.known).flatMap((row) => {
      const { code, name } = (row ?? {}) as Readonly<Record<string, unknown>>
      return typeof code === "string" && typeof name === "string" ? [{ code, name }] : []
    }),
  }
}

/** What the user typed, as separate languages: by commas, if there are, or else by spaces. */
export const separate = (typed: string): readonly string[] =>
  typed
    .split(typed.includes(",") ? "," : /\s+/)
    .map((word) => word.trim())
    .filter((word) => word !== "")

/** «Spanish, English and Russian». */
export function namesOf(codes: readonly string[], known: readonly Language[]): string {
  const names = codes.map((code) => known.find((language) => language.code === code)?.name ?? code)
  return new Intl.ListFormat("en-GB").format(names)
}
