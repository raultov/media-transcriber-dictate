import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { type Press, SpaceKey, isVoiceMode } from "../src/voice.ts"

/** What each Space is, for the times they arrive at. */
const presses = (key: SpaceKey, times: readonly number[]): Press[] => times.map((now) => key.press(now))

/** A key held from `start`: its press, then repeats every `every` ms after `delay`. */
const held = (start: number, count: number, delay = 500, every = 30): number[] => [
  start,
  ...Array.from({ length: count }, (_, i) => start + delay + i * every),
]

describe("SpaceKey", () => {
  test("a held key is told by its repeats, and says how many spaces it typed", () => {
    const key = new SpaceKey()
    assert.deepEqual(presses(key, held(0, 3)), ["space", "space", "space", "hold"])
    assert.equal(key.typed, 3)
  })

  test("the slower repeat of macOS and a long first delay are holds too", () => {
    for (const [delay, every] of [[500, 90], [225, 15], [1000, 30], [250, 33]] as const) {
      const key = new SpaceKey()
      const seen = presses(key, held(0, 6, delay, every))
      assert.ok(seen.includes("hold"), `delay ${delay}, every ${every}: ${seen}`)
    }
  })

  test("a space typed before the hold is not one of its own", () => {
    const key = new SpaceKey()
    assert.equal(key.press(0), "space")
    assert.equal(presses(key, held(700, 3)).at(-1), "hold")
    assert.equal(key.typed, 3)
  })

  test("typing never looks like a hold", () => {
    // Two spaces, words at full speed, and the fastest hammering on the key.
    for (const times of [[0, 150], [0, 180, 390, 560, 800], Array.from({ length: 20 }, (_, i) => i * 130)]) {
      const key = new SpaceKey()
      assert.ok(presses(key, times).every((p) => p === "space"), String(times))
    }
  })

  test("pasted spaces come all at once: not a hold", () => {
    const key = new SpaceKey()
    assert.ok(presses(key, Array.from({ length: 40 }, (_, i) => i * 0.5)).every((p) => p === "space"))
    // The same right after a typed space.
    const after = new SpaceKey()
    after.press(0)
    assert.ok(presses(after, Array.from({ length: 40 }, (_, i) => 500 + i * 0.5)).every((p) => p === "space"))
  })

  test("repeats that waited while OpenCode was busy still make a hold", () => {
    const key = new SpaceKey()
    const seen = presses(key, [0, 900, 900, 900, 900, 930, 960])
    assert.deepEqual(seen, ["space", "space", "space", "space", "space", "space", "hold"])
    assert.equal(key.typed, 6)
  })

  test("once taken, a hold types nothing until it is released", () => {
    const key = new SpaceKey()
    const times = held(0, 20)
    const at = presses(key, times.slice(0, 4)).indexOf("hold")
    assert.equal(at, 3)
    key.takeHold()
    assert.ok(presses(key, times.slice(4)).every((p) => p === "repeat"))
    const last = times.at(-1) ?? 0
    assert.equal(key.released(last + 200), false)
    assert.equal(key.released(last + 260), true)
    // The next press is a space again, and a new hold counts only its own.
    const next = presses(key, held(last + 400, 3))
    assert.deepEqual(next, ["space", "space", "space", "hold"])
    assert.equal(key.typed, 3)
  })

  test("a hold that is not taken goes on typing, and counts it", () => {
    const key = new SpaceKey()
    const seen = presses(key, held(0, 20))
    assert.ok(seen.slice(3).every((p) => p === "hold"), String(seen))
    assert.equal(key.typed, 20)
  })

  test("a tap that lasts does not count as two", () => {
    const key = new SpaceKey()
    assert.equal(key.press(0), "space")
    key.takeTap()
    // Its repeats, and then the tap that stops.
    assert.ok(presses(key, held(0, 10).slice(1)).every((p) => p === "repeat"))
    assert.equal(key.press(3_000), "space")
  })

  test("another key in between starts anew", () => {
    const key = new SpaceKey()
    key.press(0)
    key.interrupt()
    // Not the first repeat of the press before.
    assert.deepEqual(presses(key, [500, 530, 560]), ["space", "space", "hold"])
    assert.equal(key.typed, 2)
    // But it does not release a key that dictates.
    key.takeHold()
    key.interrupt()
    assert.equal(key.press(590), "repeat")
  })
})

test("isVoiceMode", () => {
  assert.ok(["hold", "tap", "off"].every(isVoiceMode))
  assert.ok(!["", "on", "HOLD"].some(isVoiceMode))
})
