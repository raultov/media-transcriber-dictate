/** Runs `media-dictate` for what it answers on its own: the models, the languages and the GPU. */
import type { EngineInterface } from "claude-code"
import { type Languages, parseLanguages } from "./shared/languages.ts"
import { type Models, parseModels } from "./shared/models.ts"
import { lastLine } from "./shared/text.ts"

/** How long an answer may take, and how long trying the GPU with a model may. */
const TIMEOUT_MS = 10_000
const WARM_UP_TIMEOUT_MS = 600_000
/** How `media-dictate` ends when it has no such command. */
const USAGE_ERROR = 2

/** `media-dictate` ended badly, and with this code. */
class ProgramError extends Error {
  readonly code: number

  constructor(message: string, code: number) {
    super(message)
    this.code = code
  }
}

/** What `binary` writes when it is run with `args`. */
async function answer(
  $: EngineInterface,
  binary: string,
  args: readonly string[],
  timeoutMs = TIMEOUT_MS,
): Promise<string> {
  const { exitCode, stdout, stderr } = await $.process.run([binary, ...args], { timeoutMs })
  if (exitCode !== 0) throw new ProgramError(lastLine(stderr) ?? `media-dictate exited with ${exitCode}`, exitCode)
  return stdout
}

export async function listModels($: EngineInterface, binary: string): Promise<Models> {
  const [json, text] = await Promise.all([
    answer($, binary, ["models", "list", "--output", "json"]),
    answer($, binary, ["models", "list"]),
  ])
  return parseModels(json, text)
}

/** Downloads the model called `name`, which takes minutes, verifies it and tries the GPU with it. */
export async function downloadModel($: EngineInterface, binary: string, name: string): Promise<void> {
  const child = $.process.spawn({ argv: [binary, "models", "download", name] })
  let stderr = ""
  for await (const { stream, text } of child) if (stream === "stderr") stderr = (stderr + text).slice(-2_000)
  const { code } = await child.result
  if (code !== 0) throw new Error(lastLine(stderr) ?? `media-dictate exited with ${code}`)
}

/** The languages in the settings, once they are `wanted`, if any is given: codes, names or `any`. */
export async function languages($: EngineInterface, binary: string, wanted: readonly string[] = []): Promise<Languages> {
  try {
    return parseLanguages(await answer($, binary, ["languages", "--output", "json", "--", ...wanted]))
  } catch (error) {
    if (error instanceof ProgramError && error.code === USAGE_ERROR) {
      throw new Error("The languages need media-dictate 0.5.0 or later: update it")
    }
    throw error
  }
}

/**
 * Has `media-dictate` try the GPU with `model`, or with the one in its
 * settings, so the first dictation does not wait for the GPU to get ready. It
 * takes 10 s or so, once, and then a moment. Nothing depends on it: until it
 * is done, dictations use the CPU, and if Claude Code is closed meanwhile it
 * starts again the next time.
 */
export async function warmUp($: EngineInterface, binary: string, model: string | undefined): Promise<void> {
  const which = model === undefined ? [] : ["--model", model]
  await answer($, binary, ["warm-up", ...which], WARM_UP_TIMEOUT_MS).catch(() => {})
}
