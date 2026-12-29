/**
 * What `media-dictate` does with the Whisper models: listing them, downloading
 * one, and trying the GPU with it. It is the only one that touches the network,
 * when the user asks for a model.
 */
import { spawn } from "node:child_process"
import { answer } from "./command.ts"
import { type Models, parseModels } from "./shared/models.ts"
import { lastLine } from "./shared/text.ts"

/** How much of a download's stderr is kept for the error message. */
const STDERR_TAIL = 2_000

export async function listModels(binary: string): Promise<Models> {
  const list = (...more: string[]) => answer(binary, ["models", "list", ...more])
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
