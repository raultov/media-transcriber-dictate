/** Asks `media-dictate` for what it answers at once. */
import { execFile } from "node:child_process"

/** How long it may take. */
const TIMEOUT_MS = 10_000

/** What `media-dictate` says went wrong: the last line it wrote. */
export const lastLine = (stderr: string): string | undefined =>
  stderr.trim().split("\n").pop()?.replace(/^error: /, "") || undefined

/**
 * What `media-dictate` writes when it is run with `args`. A failure has its
 * exit code, or the reason why it did not run, in `code`.
 */
export function answer(binary: string, args: readonly string[]): Promise<string> {
  return new Promise((resolve, reject) => {
    execFile(binary, args, { timeout: TIMEOUT_MS, windowsHide: true }, (error, stdout, stderr) => {
      const said = lastLine(stderr)
      if (!error) resolve(stdout)
      else reject(said ? Object.assign(new Error(said), { code: error.code }) : error)
    })
  })
}
