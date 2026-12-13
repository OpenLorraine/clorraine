import { Plugin } from "@opencode/plugin"
import { randomUUID } from "node:crypto"
import { lstatSync, mkdirSync, readdirSync, rmSync } from "node:fs"
import { join, resolve, sep } from "node:path"
import { fileURLToPath } from "node:url"

// Points CodeOps scratch for this repository at `build/tmp` (gitignored)
// instead of the host `/tmp`, a small tmpfs with a per-user quota where the
// CodeOps plugin cannot create its own root.
//
// The layout mirrors the CodeOps plugin's: `$TMPDIR/opencode/codeops/<runtime>`.
// Shells get `TMPDIR=<repo>/build/tmp` as well, so the CodeOps helpers, which
// derive their root from the temp directory, accept `CODEOPS_TMPDIR`.

const REPO = resolve(fileURLToPath(new URL("../../..", import.meta.url)))
const TMP_BASE = join(REPO, "build", "tmp")
const CODEOPS_ROOT = join(TMP_BASE, "opencode", "codeops")
const RUNTIME_DIR = join(CODEOPS_ROOT, `runtime-${randomUUID()}`)
const STALE_MS = 7 * 24 * 60 * 60 * 1000

/** True when `path` is the repository or a directory inside it. */
function insideRepo(path: string): boolean {
  const resolved = resolve(path)
  return resolved === REPO || resolved.startsWith(REPO + sep)
}

/**
 * Removes runtime directories abandoned by earlier runs, as the CodeOps plugin
 * does for its own root: direct children only, never a symlink, never the
 * current runtime's directory, and only after seven days without a change.
 */
function sweepStale(now: number): void {
  let entries: string[]
  try {
    entries = readdirSync(CODEOPS_ROOT)
  } catch {
    return
  }
  for (const name of entries) {
    const path = join(CODEOPS_ROOT, name)
    if (path === RUNTIME_DIR) continue
    try {
      const stat = lstatSync(path)
      if (stat.isDirectory() && !stat.isSymbolicLink() && now - stat.mtimeMs > STALE_MS) {
        rmSync(path, { recursive: true, force: true })
      }
    } catch {
      // Best effort: a sweep is maintenance, never a requirement.
    }
  }
}

export default Plugin.define({
  id: "clorraine-codeops-tmp",
  async setup(ctx) {
    sweepStale(Date.now())
    await ctx.shell.hook("create.before", (event) => {
      if (!insideRepo(event.cwd)) return
      try {
        mkdirSync(RUNTIME_DIR, { recursive: true })
        event.env.TMPDIR = TMP_BASE
        event.env.CODEOPS_TMPDIR = RUNTIME_DIR
      } catch {
        // Best effort: a temp-directory failure must never block a shell.
      }
    })
  },
})
