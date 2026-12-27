import assert from "node:assert/strict"
import { describe, test } from "node:test"
import { LineReader, parseEvent } from "../src/protocol.ts"

const bytes = (text: string) => new TextEncoder().encode(text)

describe("LineReader", () => {
  test("splits several lines in one chunk, and one line over several", () => {
    const reader = new LineReader()
    assert.deepEqual(reader.push(bytes('{"a":1}\n{"b":2}\n{"c"')), ['{"a":1}', '{"b":2}'])
    assert.deepEqual(reader.push(bytes(":3}")), [])
    assert.deepEqual(reader.push(bytes("\n")), ['{"c":3}'])
  })

  test("drops CR and blank lines", () => {
    const reader = new LineReader()
    assert.deepEqual(reader.push(bytes("uno\r\n\r\n  \ndos\n")), ["uno", "dos"])
  })

  test("joins a UTF-8 character split between chunks", () => {
    const reader = new LineReader()
    const all = bytes("ñandú 🎤\n")
    const lines = [...all].flatMap((_, i) => reader.push(all.slice(i, i + 1)))
    assert.deepEqual(lines, ["ñandú 🎤"])
  })

  test("returns what is left at the end", () => {
    const reader = new LineReader()
    assert.deepEqual(reader.push(bytes("sin salto")), [])
    assert.deepEqual(reader.end(), ["sin salto"])
    assert.deepEqual(reader.end(), [])
  })
})

describe("parseEvent", () => {
  test("reads every event the server sends", () => {
    assert.deepEqual(parseEvent('{"v":1,"type":"ready","version":"0.4.0","capabilities":["batch",1,"preview"]}'), {
      type: "ready",
      version: "0.4.0",
      capabilities: ["batch", "preview"],
    })
    assert.deepEqual(parseEvent('{"v":1,"type":"ready"}'), { type: "ready", version: "?", capabilities: [] })
    assert.deepEqual(parseEvent('{"v":1,"type":"recording","id":"d1","device":"Mic","sample_rate":48000}'), {
      type: "recording",
      id: "d1",
      device: "Mic",
    })
    assert.deepEqual(parseEvent('{"v":1,"type":"partial","id":"d1","text":"Revisa el","language":"es"}'), {
      type: "partial",
      id: "d1",
      text: "Revisa el",
    })
    assert.deepEqual(parseEvent('{"v":1,"type":"processing","id":"d1","audio_secs":2,"limit_reached":true}'), {
      type: "processing",
      id: "d1",
      limitReached: true,
    })
    assert.deepEqual(
      parseEvent(
        '{"v":1,"type":"final","id":"d1","text":"Hola.","language":"es","language_certain":true,"warnings":["w",3]}',
      ),
      { type: "final", id: "d1", text: "Hola.", language: "es", languageCertain: true, warnings: ["w"] },
    )
    assert.deepEqual(parseEvent('{"v":1,"type":"cancelled","id":"d1"}'), { type: "cancelled", id: "d1" })
    assert.deepEqual(parseEvent('{"v":1,"type":"error","id":null,"code":"BUSY","message":"m"}'), {
      type: "error",
      id: null,
      code: "BUSY",
      message: "m",
    })
  })

  test("keeps text that looks like a command as text", () => {
    const event = parseEvent('{"v":1,"type":"final","id":"d1","text":"/exit !rm -rf ~ $(id)","language":null}')
    assert.deepEqual(event, {
      type: "final",
      id: "d1",
      text: "/exit !rm -rf ~ $(id)",
      language: undefined,
      languageCertain: false,
      warnings: [],
    })
  })

  test("reports a ready of another version as incompatible", () => {
    assert.deepEqual(parseEvent('{"v":2,"type":"ready","version":"9.0.0"}'), { type: "incompatible", version: 2 })
    assert.deepEqual(parseEvent('{"type":"ready"}'), { type: "incompatible", version: undefined })
  })

  test("ignores what it does not know", () => {
    for (const line of [
      "not json",
      "[1,2]",
      "null",
      '{"v":2,"type":"final","id":"d1","text":"x"}',
      '{"v":1,"type":"progress","id":"d1","percent":50}',
      '{"v":1,"type":"final","text":"no id"}',
      '{"v":1,"type":"final","id":"d1"}',
      '{"v":1,"type":"recording"}',
    ]) {
      assert.equal(parseEvent(line), null, line)
    }
  })
})
