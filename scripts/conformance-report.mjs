#!/usr/bin/env node
// One conformance report for every platform: combines the results the
// render comparisons write, in one shape, into a Markdown table.
//
//   android/build/render-compare/conformance.json   (RenderComparisonTest, emulator)
//   web/apps/demo/conformance-results/<browser>.json  (tests/conformance.spec.ts)
//
// Rows are the golden render steps ("case step"), columns the platforms:
// the share of pixels that differ from upstream's SVG as that platform's
// renderer (Chromium's, for Android) rasterizes it, and ok / KNOWN / FAIL.
// The last column says whether our exportSvg equals upstream's on every
// platform that checked it. A platform without results shows "—".
//
// Usage: node scripts/conformance-report.mjs [out.md]   (default build/conformance/report.md)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sources = [
  ["Android", "android/build/render-compare/conformance.json"],
  ["Chromium", "web/apps/demo/conformance-results/chromium.json"],
  ["Firefox", "web/apps/demo/conformance-results/firefox.json"],
  ["WebKit", "web/apps/demo/conformance-results/webkit.json"],
];
const out = path.resolve(process.argv[2] ?? path.join(repo, "build/conformance/report.md"));

const platforms = sources.map(([label, file]) => {
  const p = path.join(repo, file);
  if (!fs.existsSync(p)) return { label, file, results: null };
  const results = JSON.parse(fs.readFileSync(p, "utf8"));
  const date = fs.statSync(p).mtime.toISOString().slice(0, 16).replace("T", " ");
  return { label, file, results, date };
});

const key = (s) => `${s.name} ${s.step}`;
const order = [];
const seen = new Set();
for (const p of platforms) {
  for (const s of p.results?.steps ?? []) {
    if (!seen.has(key(s))) {
      seen.add(key(s));
      order.push({ name: s.name, step: s.step });
    }
  }
}
order.sort((a, b) => a.name.localeCompare(b.name) || a.step - b.step);
const byKey = platforms.map((p) => new Map((p.results?.steps ?? []).map((s) => [key(s), s])));

const cell = (s) => {
  if (!s) return "—";
  const pct = `${s.diffPercent.toFixed(3)} %`;
  if (s.pass) return `${pct} ok`;
  return s.known ? `${pct} KNOWN` : `**${pct} FAIL**`;
};

const lines = [];
lines.push("# Conformance against upstream Excalidraw", "");
lines.push(
  "Each golden render step (`golden/cases/render-*.json`), as our `exportCanvas` plus the platform's renderer, " +
    "against upstream's own SVG (`golden/expected/`) rasterized by that platform's browser (Chromium for Android). " +
    "A pixel differs when a channel differs by more than THRESHOLD from every pixel within RADIUS px; " +
    "a step passes at MAX % or less. KNOWN: a difference that is understood and not the renderer's (see below).",
  "",
);
const rule = platforms.find((p) => p.results)?.results;
if (rule) {
  lines[lines.length - 2] = lines[lines.length - 2]
    .replace("THRESHOLD", rule.threshold)
    .replace("RADIUS", rule.radius)
    .replace("MAX", rule.maxDiffPercent);
}
lines.push("| Platform | Environment | Results |", "|---|---|---|");
for (const p of platforms) {
  lines.push(
    p.results
      ? `| ${p.label} | ${p.results.environment} | \`${p.file}\` (${p.date}) |`
      : `| ${p.label} | — | not run (\`${p.file}\` missing) |`,
  );
}
lines.push("");
lines.push(`| Step | ${platforms.map((p) => p.label).join(" | ")} | SVG identical |`);
lines.push(`|---|${platforms.map(() => "---:").join("|")}|---|`);
let failures = 0;
for (const { name, step } of order) {
  const k = `${name} ${step}`;
  const steps = byKey.map((m) => m.get(k));
  failures += steps.filter((s) => s && !s.pass && !s.known).length;
  const svg = steps.filter((s) => s && typeof s.svgIdentical === "boolean");
  const svgCell = svg.length === 0 ? "—" : svg.every((s) => s.svgIdentical) ? "yes" : "**no**";
  lines.push(`| ${k} | ${steps.map(cell).join(" | ")} | ${svgCell} |`);
}
lines.push("");
const known = new Map();
platforms.forEach((p, i) => {
  for (const s of p.results?.steps ?? []) {
    if (s.known && !s.pass) {
      const k = `${key(s)}: ${s.known}`;
      known.set(k, [...(known.get(k) ?? []), p.label]);
    }
  }
});
if (known.size > 0) {
  lines.push("Known differences:", "");
  for (const [k, labels] of known) lines.push(`- ${k} (${labels.join(", ")})`);
  lines.push("");
}
lines.push(failures === 0 ? "No unexplained failures." : `**${failures} unexplained failure(s).**`, "");

const md = lines.join("\n");
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, md);
process.stdout.write(md);
process.exitCode = failures === 0 ? 0 : 1;
