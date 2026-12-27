/**
 * The languages the user dictates in. `media-dictate` keeps them in its
 * settings, the mother tongue first: an accent sounds like it, so the others
 * need less to be recognized.
 */
import { answer } from "./command.ts"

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

/** How `media-dictate` ends when it has no such command. */
const USAGE_ERROR = 2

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

/** The languages in the settings, once they are `wanted`, if any is given: codes, names or `any`. */
export async function languages(binary: string, wanted: readonly string[] = []): Promise<Languages> {
  try {
    return parseLanguages(await answer(binary, ["languages", "--output", "json", "--", ...wanted]))
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === USAGE_ERROR) {
      throw new Error("The languages need media-dictate 0.5.0 or later: update it")
    }
    throw error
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
