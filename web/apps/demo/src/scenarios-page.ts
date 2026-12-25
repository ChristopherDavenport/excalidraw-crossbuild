// Runs the shared API scenarios (web/packages/excalidraw-crossbuild-web/test/api-scenarios.ts)
// in the browser, and publishes the results on `window.scenarios` for the
// Playwright tests.
import { init } from "excalidraw-crossbuild-web";
import { apiScenarios } from "../../../packages/excalidraw-crossbuild-web/test/api-scenarios";

declare global {
  interface Window {
    scenarios?: { done: boolean; results: Array<{ name: string; status: "pass" | "fail" | "skip"; message?: string }> };
  }
}

// crates/excalidraw-crossbuild-core/tests/data, as URLs the dev server and the build serve
const prefix = "../../../../crates/excalidraw-crossbuild-core/tests/data/";
const files = import.meta.glob("../../../../crates/excalidraw-crossbuild-core/tests/data/**/*", {
  query: "?url",
  import: "default",
  eager: true,
}) as Record<string, string>;

const io = {
  async data(path: string): Promise<ArrayBuffer> {
    const url = files[prefix + path];
    if (!url) throw new Error(`no test data ${path}`);
    return (await fetch(url)).arrayBuffer();
  },
  dataDir(path: string): string[] {
    const dir = prefix + path + "/";
    return Object.keys(files)
      .filter((k) => k.startsWith(dir) && !k.slice(dir.length).includes("/"))
      .map((k) => k.slice(dir.length))
      .sort();
  },
};

const tbody = document.querySelector("#results tbody")!;
const status = document.querySelector("#status")!;
window.scenarios = { done: false, results: [] };

(async () => {
  await init();
  for (const s of apiScenarios(io)) {
    let result: { status: "pass" | "fail" | "skip"; message?: string };
    if (s.skip !== undefined) {
      result = { status: "skip", message: s.skip };
    } else {
      try {
        await s.run();
        result = { status: "pass" };
      } catch (e) {
        result = { status: "fail", message: e instanceof Error ? `${e.message}\n${e.stack ?? ""}` : String(e) };
      }
    }
    window.scenarios!.results.push({ name: s.name, ...result });
    const tr = document.createElement("tr");
    const name = document.createElement("td");
    name.textContent = s.name;
    const r = document.createElement("td");
    r.className = result.status === "pass" ? "ok" : result.status === "skip" ? "known" : "bad";
    r.textContent = result.status + (result.message ? `: ${result.message.split("\n")[0]}` : "");
    tr.append(name, r);
    tbody.append(tr);
  }
  const all = window.scenarios!.results;
  status.textContent = `${all.filter((r) => r.status === "pass").length} passed, ` +
    `${all.filter((r) => r.status === "fail").length} failed, ` +
    `${all.filter((r) => r.status === "skip").length} skipped.`;
  window.scenarios!.done = true;
})();
