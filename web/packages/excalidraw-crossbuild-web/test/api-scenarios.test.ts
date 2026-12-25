// Runs the shared API scenarios (api-scenarios.ts, ported from the Kotlin
// ApiScenarios.kt) against the built package in Node.js. The same list can run
// in a browser page; only this file uses node: APIs.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { beforeAll, describe, it } from "vitest";
import { init } from "../dist/index.js";
import { apiScenarios, type ScenarioIo } from "./api-scenarios";

// crates/excalidraw-crossbuild-core/tests/data, as android/jvm-tests sets excalidraw.testData
const dataRoot = fileURLToPath(new URL("../../../../crates/excalidraw-crossbuild-core/tests/data/", import.meta.url));

const io: ScenarioIo = {
  data(path: string): ArrayBuffer {
    const bytes = readFileSync(join(dataRoot, path));
    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  },
  dataDir(path: string): string[] {
    return readdirSync(join(dataRoot, path)).sort();
  },
};

describe("API scenarios (ApiScenarios.kt) in Node.js", () => {
  beforeAll(() => init());

  for (const scenario of apiScenarios(io)) {
    if (scenario.skip !== undefined) {
      it.skip(scenario.name, () => scenario.run());
    } else {
      it(scenario.name, () => scenario.run(), 60_000);
    }
  }
});
