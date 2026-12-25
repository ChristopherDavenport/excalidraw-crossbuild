// The demo pages in Chromium, Firefox and WebKit: conformance against
// upstream, the API scenarios, and the editor. `pnpm test` builds the pages
// and serves the build. Pinned to Playwright 1.55.1, whose browsers are
// installed by crates/excalidraw-crossbuild-fonts/tests/browser too.
import { chromium, defineConfig, devices } from "@playwright/test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

/**
 * Playwright's own Chromium if it is installed, else CHROMIUM_PATH or the
 * newest Chromium under ~/.cache/ms-playwright (as android/render-ref/rasterize.mjs).
 */
function chromiumPath(): string | undefined {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  if (fs.existsSync(chromium.executablePath())) return undefined;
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

export default defineConfig({
  testDir: "tests",
  timeout: 180_000,
  fullyParallel: false,
  workers: 1,
  reporter: [["list"], ["json", { outputFile: "test-results/results.json" }]],
  use: {
    baseURL: "http://localhost:4173",
    viewport: { width: 1400, height: 900 },
  },
  webServer: {
    command: "pnpm build && pnpm preview",
    url: "http://localhost:4173",
    reuseExistingServer: true,
    timeout: 180_000,
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 1400, height: 900 },
        launchOptions: { executablePath: chromiumPath() },
      },
    },
    { name: "firefox", use: { ...devices["Desktop Firefox"], viewport: { width: 1400, height: 900 } } },
    { name: "webkit", use: { ...devices["Desktop Safari"], viewport: { width: 1400, height: 900 } } },
  ],
});
