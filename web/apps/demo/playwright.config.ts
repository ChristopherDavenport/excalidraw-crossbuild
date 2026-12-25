// The demo pages in Chromium, Firefox and WebKit: conformance against
// upstream, the API scenarios, and the editor. `pnpm test` builds the pages
// and serves the build. Pinned to Playwright 1.55.1, whose browsers are
// installed by crates/excalidraw-crossbuild-fonts/tests/browser too.
import { chromium, defineConfig, devices } from "@playwright/test";
import { chromiumPath } from "../../scripts/chromium-path";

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
        launchOptions: { executablePath: chromiumPath(chromium.executablePath()) },
      },
    },
    { name: "firefox", use: { ...devices["Desktop Firefox"], viewport: { width: 1400, height: 900 } } },
    { name: "webkit", use: { ...devices["Desktop Safari"], viewport: { width: 1400, height: 900 } } },
  ],
});
