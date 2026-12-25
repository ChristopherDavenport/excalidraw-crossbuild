// The example page, as GitHub Pages serves it (the built page), in a desktop
// and a phone Chromium. The editor itself is tested in ../demo, in three browsers.
import { chromium, defineConfig, devices } from "@playwright/test";
import { chromiumPath } from "../../scripts/chromium-path";

/** Set to test a published page instead, with a slash at the end. */
const published = process.env.SITE_URL;

export default defineConfig({
  testDir: "tests",
  timeout: 60_000,
  workers: 1,
  reporter: "list",
  use: { baseURL: published ?? "http://localhost:4174/", screenshot: "only-on-failure", launchOptions: { executablePath: chromiumPath(chromium.executablePath()) } },
  webServer: published ? undefined : {
    command: "pnpm build && pnpm preview",
    url: "http://localhost:4174",
    timeout: 120_000,
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 800 } } },
    { name: "phone", use: { ...devices["Pixel 7"] } },
  ],
});
