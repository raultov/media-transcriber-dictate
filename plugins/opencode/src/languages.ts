/** Asks `media-dictate` for the languages in its settings, and changes them. */
import { answer } from "./command.ts"
import { type Languages, parseLanguages } from "./shared/languages.ts"

/** How `media-dictate` ends when it has no such command. */
const USAGE_ERROR = 2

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
