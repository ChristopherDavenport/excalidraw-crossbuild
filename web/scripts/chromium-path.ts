// Shared by the Playwright configs in apps/.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

/**
 * Playwright's `own` Chromium (`chromium.executablePath()`) if it is installed, else CHROMIUM_PATH or the
 * newest Chromium under ~/.cache/ms-playwright (as android/render-ref/rasterize.mjs).
 */
export function chromiumPath(own: string): string | undefined {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  if (fs.existsSync(own)) return undefined;
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  if (!fs.existsSync(root)) return undefined;
  const dirs = fs
    .readdirSync(root)
    .filter((d) => /^chromium-\d+$/.test(d))
    .sort((a, b) => Number(b.split("-")[1]) - Number(a.split("-")[1]));
  for (const d of dirs) {
    for (const exe of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const p = path.join(root, d, exe);
      if (fs.existsSync(p)) return p;
    }
  }
  return undefined;
}
