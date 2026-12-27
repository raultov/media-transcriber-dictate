/**
 * The Whisper models `media-dictate` knows: which are installed, the download
 * of the others, and trying the GPU with them. The binary does it all, and it
 * is the only one that touches the network, when the user asks for a model.
 */
import { execFile, spawn } from "node:child_process"

export interface Model {
  readonly name: string
  /** In bytes. */
  readonly size: number
  readonly installed: boolean
  /** It was tried on the GPU, which is faster. */
  readonly onGpu: boolean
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
const ON_CPU: Readonly<Record<string, string>> = {
  base: "fastest",
  small: "better, 3 times the wait",
  medium: "better still, slow, no live words",
  "large-v3-turbo-q5_0": "best, slowest, no live words",
}
/** And with a GPU that is faster, where the wait is no reason to choose. */
const ON_GPU: Readonly<Record<string, string>> = {
  base: "fastest",
  small: "better",
  medium: "better still",
  "large-v3-turbo-q5_0": "best",
}
/**
 * Too slow on a CPU to show the words while they are said. Trying would only
 * delay the text: up to 8 s with the last one, on a fast PC. Servers with
 * `paced-preview` know it, and whether there is a GPU.
 */
const WITHOUT_LIVE_WORDS: ReadonlySet<string> = new Set(["medium", "large-v3-turbo-q5_0"])

export const traits = (name: string, gpu: boolean): string | undefined => (gpu ? ON_GPU : ON_CPU)[name]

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
    const installed = row.state === "installed" || row.state === "verified"
    return [{ name: row.name, size, installed, onGpu: row.gpu === true }]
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

/** How to run what goes on if OpenCode is closed meanwhile. */
const ON_ITS_OWN = {
  // Out of the terminal's reach when it closes. Windows would open a console
  // for it.
  detached: process.platform !== "win32",
  windowsHide: true,
  shell: false,
} as const

/** Downloads the model called `name`, which takes minutes, and verifies it. */
export function downloadModel(binary: string, name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, ["models", "download", name], { ...ON_ITS_OWN, stdio: ["ignore", "ignore", "pipe"] })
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

/**
 * Has `media-dictate` try the GPU with `model`, or with the one in its
 * settings, so the first dictation does not wait for the GPU to get ready. It
 * takes 10 s or so, once, and then a moment. Nothing depends on it: until it
 * is done, and with a `media-dictate` before 0.4.0, which has no such command,
 * dictations use the CPU.
 */
export function warmUp(binary: string, model: string | undefined): void {
  const which = model === undefined ? [] : ["--model", model]
  const child = spawn(binary, ["warm-up", ...which], { ...ON_ITS_OWN, stdio: "ignore" })
  child.on("error", () => {})
  child.unref()
}
