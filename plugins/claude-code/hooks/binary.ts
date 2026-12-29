/** Finds `media-dictate` on this machine. */
import type { EngineInterface } from "claude-code"

/** What goes in the settings to find it, and what to do if it is not there. */
export const NOT_INSTALLED = "media-dictate is not installed, or was not found: /media-dictate:setup sees to it"

/** What is needed of the environment. */
export interface Places {
  readonly path: string
  readonly home: string
  readonly windows: boolean
}

/**
 * Where it may be: the absolute directories of PATH, and then where the
 * installers put it, since Claude Code may run with a shorter PATH than the
 * user's shell. Relative ones are skipped: they would let the working
 * directory, which a repository controls, choose the program. On Windows only
 * an `.exe` will do, as it is started without a shell.
 */
export function candidates({ path, home, windows }: Places): string[] {
  const isAbsolute = (dir: string) => (windows ? /^[a-z]:[\\/]/i.test(dir) : dir.startsWith("/"))
  const installed = windows
    ? [`${home}\\.cargo\\bin`]
    : [
        `${home}/.cargo/bin`, // shell installer, cargo install
        "/opt/homebrew/bin", // Homebrew on Apple Silicon
        "/usr/local/bin", // Homebrew on Intel Macs
        "/home/linuxbrew/.linuxbrew/bin", // Homebrew on Linux
        `${home}/.local/bin`,
      ]
  const file = windows ? "\\media-dictate.exe" : "/media-dictate"
  const dirs = [...path.split(windows ? ";" : ":"), ...installed].filter(isAbsolute)
  return [...new Set(dirs.map((dir) => dir.replace(/[\\/]+$/, "") + file))]
}

/** The one in the options of the plugin, or the first there is. */
export async function findBinary($: EngineInterface, configured: string): Promise<string | undefined> {
  if (configured.trim() !== "") return configured.trim()
  const windows = (await $.env.get("OS")) === "Windows_NT"
  const home = await (windows ? $.env.get("USERPROFILE") : $.env.get("HOME"))
  const path = await $.env.get("PATH")
  for (const file of candidates({ path: path ?? "", home: home ?? "", windows })) {
    const isThere = await $.fs.stat(file).then(
      ({ kind }) => kind === "file",
      () => false,
    )
    if (isThere) return file
  }
  return undefined
}
