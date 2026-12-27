/**
 * The Whisper models `media-dictate` knows: which are installed, and the
 * download of the others. The binary does both, and it is the only one that
 * touches the network, when the user asks for a model.
 */
import { execFile, spawn } from "node:child_process"

export interface Model {
  readonly name: string
  /** In bytes. */
  readonly size: number
  readonly installed: boolean
}

export interface Models {
  readonly known: readonly Model[]
  /** The one in media-dictate's settings; undefined when that is a file of the user's. */
  readonly inSettings: string | undefined
}

/** How long `media-dictate` may take to list its models. */
const LIST_TIMEOUT_MS = 10_000
/** How much of a download's stderr is kept for the error message. */
const STDERR_TAIL = 2_000

/** What to expect of each model, dictating on the CPU. */
const TRAITS: Readonly<Record<string, string>> = {
  base: "fastest",
  small: "better, 3 times the wait",
  medium: "better still, slow, no live words",
  "large-v3-turbo-q5_0": "best, slowest, no live words",
}
/**
 * Too slow on a CPU to show the words while they are said. Trying would only
 * delay the text: up to 8 s with the last one, on a fast PC.
 */
const WITHOUT_LIVE_WORDS: ReadonlySet<string> = new Set(["medium", "large-v3-turbo-q5_0"])

export const traits = (name: string): string | undefined => TRAITS[name]

export const showsLiveWords = (name: string): boolean => !WITHOUT_LIVE_WORDS.has(name)

export const sizeLabel = (bytes: number): string => `${Math.round(bytes / 2 ** 20)} MiB`

/**
 * `media-dictate models list`, as JSON, which has every detail but the model
 * in the settings, and as text, where a `*` marks it.
 */
export function parseModels(json: string, text: string): Models {
  const rows: unknown = JSON.parse(json)
  const known = (Array.isArray(rows) ? rows : []).flatMap((row: Readonly<Record<string, unknown>> | null): Model[] => {
    if (row?.kind !== "whisper" || typeof row.name !== "string") return []
    const size = typeof row.size === "number" ? row.size : 0
    return [{ name: row.name, size, installed: row.state === "installed" || row.state === "verified" }]
  })
  return { known, inSettings: /^\* (\S+)/m.exec(text)?.[1] }
}

/** The model the user means: its name, or a part of it that no other has, such as `turbo`. */
export function findModel(known: readonly Model[], asked: string): Model | undefined {
  const alike = known.filter((model) => model.name.includes(asked))
  return known.find((model) => model.name === asked) ?? (alike.length === 1 ? alike[0] : undefined)
}

/** What `media-dictate` says went wrong: the last line it wrote. */
const lastLine = (stderr: string): string | undefined =>
  stderr.trim().split("\n").pop()?.replace(/^error: /, "") || undefined

export async function listModels(binary: string): Promise<Models> {
  const list = (...more: string[]) =>
    new Promise<string>((resolve, reject) => {
      const options = { timeout: LIST_TIMEOUT_MS, windowsHide: true }
      execFile(binary, ["models", "list", ...more], options, (error, stdout, stderr) => {
        const said = lastLine(stderr)
        if (!error) resolve(stdout)
        else reject(said ? new Error(said) : error)
      })
    })
  const [json, text] = await Promise.all([list("--output", "json"), list()])
  return parseModels(json, text)
}

/**
 * Downloads the model called `name` and verifies it. It takes minutes, so it
 * goes on if OpenCode is closed meanwhile.
 */
export function downloadModel(binary: string, name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, ["models", "download", name], {
      stdio: ["ignore", "ignore", "pipe"],
      // Out of the terminal's reach when it closes. Windows would open a
      // console for it.
      detached: process.platform !== "win32",
      windowsHide: true,
      shell: false,
    })
    child.unref()
    let stderr = ""
    child.stderr.on("data", (chunk: Buffer) => {
      stderr = (stderr + chunk.toString("utf8")).slice(-STDERR_TAIL)
    })
    child.on("error", reject)
    child.on("close", (code) => {
      if (code === 0) resolve()
      else reject(new Error(lastLine(stderr) ?? `exited with ${code}`))
    })
  })
}
