import assert from "node:assert/strict"
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { describe, test } from "node:test"
import { findBinary, installDirs, which } from "../src/binary.js"

/** A directory holding executable `names`, and a plain file `notes`. */
function dir(...names: string[]): string {
  const path = mkdtempSync(join(tmpdir(), "binary-test-"))
  for (const name of names) {
    writeFileSync(join(path, name), "#!/bin/sh\n")
    chmodSync(join(path, name), 0o755)
  }
  writeFileSync(join(path, "notes"), "not a program")
  return path
}

describe("which", () => {
  test("finds the first match on PATH", () => {
    const [first, second] = [dir("tool"), dir("tool")]
    const env = { PATH: [first, second].join(":") }
    assert.equal(which("tool", { env, platform: "linux" }), join(first, "tool"))
  })

  test("skips relative PATH entries, which a repository could fill", () => {
    const absolute = dir("tool")
    const env = { PATH: [".", "bin", absolute].join(":") }
    assert.equal(which("tool", { env, platform: "linux" }), join(absolute, "tool"))
  })

  test("skips files that cannot run, and looks in the extra directories last", () => {
    const empty = dir()
    const extra = dir("tool")
    assert.equal(which("notes", { env: { PATH: empty }, platform: "linux" }), undefined)
    assert.equal(which("tool", { env: { PATH: empty }, extra: [extra], platform: "linux" }), join(extra, "tool"))
    assert.equal(which("tool", { env: {}, platform: "linux" }), undefined)
  })

  test("tries the Windows extensions", () => {
    const windows = dir("npm.cmd", "media-dictate.exe")
    const env = { PATH: windows, PATHEXT: ".EXE;.CMD" }
    assert.equal(which("npm", { env, platform: "win32" }), join(windows, "npm.cmd"))
    assert.equal(which("npm", { env, platform: "win32", extensions: [".exe"] }), undefined)
  })
})

describe("findBinary", () => {
  test("uses the configured binary as given", () => {
    assert.equal(findBinary("/opt/media-dictate", { env: {} }), "/opt/media-dictate")
  })

  test("finds media-dictate on PATH, else where the installers put it", () => {
    const onPath = dir("media-dictate")
    assert.equal(findBinary(undefined, { env: { PATH: onPath }, platform: "linux" }), join(onPath, "media-dictate"))
    const home = mkdtempSync(join(tmpdir(), "binary-home-"))
    mkdirSync(join(home, ".cargo", "bin"), { recursive: true })
    writeFileSync(join(home, ".cargo", "bin", "media-dictate"), "#!/bin/sh\n")
    chmodSync(join(home, ".cargo", "bin", "media-dictate"), 0o755)
    assert.equal(
      findBinary(undefined, { env: { PATH: dir() }, home, platform: "linux" }),
      join(home, ".cargo", "bin", "media-dictate"),
    )
  })

  test("falls back to the bare name, which fails with a useful message", () => {
    const home = mkdtempSync(join(tmpdir(), "binary-home-"))
    assert.equal(findBinary(undefined, { env: { PATH: dir() }, dirs: [], platform: "linux" }), "media-dictate")
    assert.ok(installDirs(home).includes(join(home, ".cargo", "bin")))
  })
})
