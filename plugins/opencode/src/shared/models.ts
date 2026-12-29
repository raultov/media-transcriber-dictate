/**
 * What `media-dictate models list` says of the Whisper models: which there are,
 * and what to expect of each.
 */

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
