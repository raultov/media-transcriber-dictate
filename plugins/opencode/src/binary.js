// @ts-check
/**
 * Finds programs on this machine: `media-dictate` for the plugin, and the
 * package managers for the setup command. Plain JavaScript, so `npx` runs
 * it on any Node without a build.
 */
import { accessSync, constants, statSync } from "node:fs"
import { homedir } from "node:os"
import { delimiter, isAbsolute, join } from "node:path"

/**
 * Where the installers put `media-dictate`, searched after PATH: OpenCode
 * may run with a shorter PATH than the user's shell.
 *
 * @param {string} [home]
 * @returns {string[]}
 */
export function installDirs(home = homedir()) {
  return [
    join(home, ".cargo", "bin"), // shell and PowerShell installers, cargo install
    "/opt/homebrew/bin", // Homebrew on Apple Silicon
    "/usr/local/bin", // Homebrew on Intel Macs
    "/home/linuxbrew/.linuxbrew/bin", // Homebrew on Linux
    join(home, ".local", "bin"),
  ]
}

/**
 * @param {string} path
 * @param {NodeJS.Platform} platform
 */
function isProgram(path, platform) {
  try {
    if (!statSync(path).isFile()) return false
    if (platform !== "win32") accessSync(path, constants.X_OK)
    return true
  } catch {
    return false
  }
}

/**
 * @typedef {object} WhichOptions
 * @property {NodeJS.ProcessEnv} [env] where PATH and PATHEXT come from
 * @property {string[]} [extra] directories searched after PATH
 * @property {string[]} [extensions] on Windows, instead of PATHEXT
 * @property {NodeJS.Platform} [platform]
 */

/**
 * The first program called `name` in the absolute directories of PATH, then
 * in `extra`. Relative PATH entries are skipped: they would let the working
 * directory, which a repository controls, choose the program.
 *
 * @param {string} name
 * @param {WhichOptions} [options]
 * @returns {string | undefined}
 */
export function which(name, options = {}) {
  const { env = process.env, extra = [], platform = process.platform } = options
  const extensions =
    platform === "win32"
      ? (options.extensions ?? (env.PATHEXT ?? ".EXE;.CMD;.BAT").split(";").filter(Boolean))
      : [""]
  const path = env.PATH ?? env.Path ?? ""
  const dirs = path.split(platform === "win32" ? ";" : delimiter).filter((dir) => dir !== "" && isAbsolute(dir))
  for (const dir of [...dirs, ...extra]) {
    for (const extension of extensions) {
      const candidate = join(dir, name + extension.toLowerCase())
      if (isProgram(candidate, platform)) return candidate
    }
  }
  return undefined
}

/**
 * The `media-dictate` to run: the one configured, else the first on PATH or
 * where the installers put it, else the bare name, which fails to start
 * with a message that says how to install it. On Windows only an `.exe`
 * will do: the plugin starts it without a shell.
 *
 * @param {string | undefined} configured
 * @param {WhichOptions & { home?: string, dirs?: string[] }} [options] `dirs`
 *   replaces {@link installDirs}
 * @returns {string}
 */
export function findBinary(configured, options = {}) {
  if (configured) return configured
  const found = which("media-dictate", {
    ...options,
    extra: options.dirs ?? installDirs(options.home),
    extensions: [".exe"],
  })
  return found ?? "media-dictate"
}
