import assert from "node:assert/strict"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { describe, test } from "node:test"
import { downloadModel, findModel, listModels, parseModels, showsLiveWords, sizeLabel } from "../src/models.ts"

const row = (name: string, state: string, kind = "whisper") => ({ name, kind, state, size: 147_951_465, path: null })
const JSON_LIST = JSON.stringify([
  row("base", "installed"),
  row("small", "missing"),
  row("medium", "corrupt"),
  row("large-v3-turbo-q5_0", "verified"),
  row("vad", "installed", "vad"),
])
const TEXT_LIST = `* base                   141 MiB  installed  /home/u/.cache/ggml-base.bin
  small                  465 MiB  missing    media-dictate models download small
`

describe("parseModels", () => {
  const models = parseModels(JSON_LIST, TEXT_LIST)

  test("only Whisper models, and which can be used", () => {
    assert.deepEqual(
      models.known.map((model) => [model.name, model.installed]),
      [
        ["base", true],
        ["small", false],
        // Downloading it again puts it right.
        ["medium", false],
        ["large-v3-turbo-q5_0", true],
      ],
    )
  })

  test("the one in the settings, unless it is a file of the user's", () => {
    assert.equal(models.inSettings, "base")
    assert.equal(parseModels(JSON_LIST, TEXT_LIST.replace("*", " ")).inSettings, undefined)
  })

  test("anything else is no model", () => {
    assert.deepEqual(parseModels('[null, 3, {"kind": "whisper"}]', "").known, [])
    assert.deepEqual(parseModels("{}", "").known, [])
  })
})

test("findModel: a whole name, or a part that only one has", () => {
  const { known } = parseModels(JSON_LIST, TEXT_LIST)
  const found = ["small", "turbo", "large-v3-turbo", "m", "nada"].map((asked) => findModel(known, asked)?.name)
  assert.deepEqual(found, ["small", "large-v3-turbo-q5_0", "large-v3-turbo-q5_0", undefined, undefined])
})

test("no live words with a model too slow for them", () => {
  const { known } = parseModels(JSON_LIST, TEXT_LIST)
  assert.deepEqual(known.filter((model) => showsLiveWords(model.name)).map((model) => model.name), ["base", "small"])
  assert.equal(showsLiveWords("/home/u/my-model.bin"), true)
})

test("sizeLabel", () => {
  assert.equal(sizeLabel(147_951_465), "141 MiB")
})

describe("running media-dictate", { skip: process.platform === "win32" }, () => {
  /** A `media-dictate` that is this shell script. */
  const withBinary = async (script: string, use: (binary: string) => Promise<void>) => {
    const dir = mkdtempSync(join(tmpdir(), "models-"))
    try {
      const binary = join(dir, "media-dictate")
      writeFileSync(binary, `#!/bin/sh\n${script}\n`, { mode: 0o755 })
      await use(binary)
    } finally {
      rmSync(dir, { recursive: true })
    }
  }

  test("lists its models", () =>
    withBinary(`if [ "$3" = --output ]; then echo '${JSON_LIST}'; else echo '${TEXT_LIST}'; fi`, async (binary) => {
      const models = await listModels(binary)
      assert.equal(models.known.length, 4)
      assert.equal(models.inSettings, "base")
    }))

  test("a failure says what media-dictate said", () =>
    withBinary("echo 'Downloading' >&2; echo 'error: no route to the host' >&2; exit 4", async (binary) => {
      await assert.rejects(listModels(binary), { message: "no route to the host" })
      await assert.rejects(downloadModel(binary, "small"), { message: "no route to the host" })
    }))

  test("a download ends well", () =>
    withBinary('[ "$*" = "models download small" ]', (binary) => downloadModel(binary, "small")))

  test("a binary that is not there", async () => {
    await assert.rejects(listModels("/nonexistent/media-dictate"), { code: "ENOENT" })
    await assert.rejects(downloadModel("/nonexistent/media-dictate", "small"), { code: "ENOENT" })
  })
})
