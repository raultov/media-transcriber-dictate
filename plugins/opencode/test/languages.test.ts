import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { languages } from "../src/languages.ts"
import { namesOf, parseLanguages, separate } from "../src/shared/languages.ts"
import { withBinary } from "./binary.ts"

const KNOWN = [
  { code: "en", name: "English" },
  { code: "es", name: "Spanish" },
  { code: "ru", name: "Russian" },
]
const report = (chosen: readonly string[]) => JSON.stringify({ languages: chosen, config: null, known: KNOWN })

test("parseLanguages: those in the settings, in order, and those Whisper knows", () => {
  assert.deepEqual(parseLanguages(report(["es", "en"])), { chosen: ["es", "en"], known: KNOWN })
  assert.deepEqual(parseLanguages(report([])).chosen, [])
  assert.deepEqual(parseLanguages('{"languages": ["es", 3], "known": [null, {"code": "es"}]}'), { chosen: ["es"], known: [] })
  assert.deepEqual(parseLanguages("null"), { chosen: [], known: [] })
})

test("separate: by commas or by spaces", () => {
  assert.deepEqual(separate("es en  ru"), ["es", "en", "ru"])
  assert.deepEqual(separate("es, haitian creole,"), ["es", "haitian creole"])
  assert.deepEqual(separate(" "), [])
})

test("namesOf", () => {
  assert.equal(namesOf(["es", "en", "ru"], KNOWN), "Spanish, English and Russian")
  assert.equal(namesOf(["es", "eo"], KNOWN), "Spanish and eo")
})

describe("running media-dictate", { skip: process.platform === "win32" }, () => {
  test("reads the languages, and changes them", () =>
    withBinary(`case "$*" in *" -- es ru") echo '${report(["es", "ru"])}';; *" --") echo '${report([])}';; esac`, async (binary) => {
      assert.deepEqual((await languages(binary)).chosen, [])
      assert.deepEqual((await languages(binary, ["es", "ru"])).chosen, ["es", "ru"])
    }))

  test("a language that does not exist is refused in the words of media-dictate", () =>
    withBinary(`echo "error: Unknown language 'klingon'" >&2; exit 4`, async (binary) => {
      await assert.rejects(languages(binary, ["klingon"]), { message: "Unknown language 'klingon'" })
    }))

  test("a media-dictate without the command says to update it", () =>
    withBinary("echo 'error: unrecognized subcommand' >&2; echo \"try '--help'\" >&2; exit 2", async (binary) => {
      await assert.rejects(languages(binary), /0\.5\.0 or later/)
    }))

  test("a binary that is not there", async () => {
    await assert.rejects(languages("/nonexistent/media-dictate"), { code: "ENOENT" })
  })
})
