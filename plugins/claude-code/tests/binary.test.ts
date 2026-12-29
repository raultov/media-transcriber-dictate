import { expect, test } from "claude-code/testing"
import { candidates } from "../hooks/binary.ts"

test("PATH goes first, and then where the installers put it", () => {
  const found = candidates({ path: "/usr/bin:/opt/bin/:/usr/bin", home: "/home/me", windows: false })
  expect(found.slice(0, 3)).toEqual(["/usr/bin/media-dictate", "/opt/bin/media-dictate", "/home/me/.cargo/bin/media-dictate"])
  expect(found).toContain("/opt/homebrew/bin/media-dictate")
})

test("the working directory never chooses the program", () => {
  const found = candidates({ path: ".:bin::./node_modules/.bin:/usr/bin", home: "", windows: false })
  expect(found.every((file) => file.startsWith("/"))).toBe(true)
  expect(found[0]).toBe("/usr/bin/media-dictate")
})

test("on Windows, only an .exe", () => {
  const found = candidates({ path: "C:\\Tools\\;bin;D:/Other", home: "C:\\Users\\me", windows: true })
  expect(found).toEqual([
    "C:\\Tools\\media-dictate.exe",
    "D:/Other\\media-dictate.exe",
    "C:\\Users\\me\\.cargo\\bin\\media-dictate.exe",
  ])
})
