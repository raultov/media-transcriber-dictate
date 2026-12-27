import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

/** Runs `use` with a `media-dictate` that is this shell script. */
export async function withBinary(script: string, use: (binary: string) => Promise<void>): Promise<void> {
  const dir = mkdtempSync(join(tmpdir(), "media-dictate-"))
  try {
    const binary = join(dir, "media-dictate")
    writeFileSync(binary, `#!/bin/sh\n${script}\n`, { mode: 0o755 })
    await use(binary)
  } finally {
    rmSync(dir, { recursive: true })
  }
}
