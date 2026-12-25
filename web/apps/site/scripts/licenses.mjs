// The licence files the page must carry, in public/licenses/ (gitignored), as
// .txt so that browsers show them.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const out = path.join(site, "public/licenses");
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
// LICENSE, THIRD_PARTY_NOTICES.md, licenses/ (the fonts)
execFileSync(process.execPath, [path.join(site, "../../scripts/package-licenses.mjs"), "--fonts"], { cwd: out });
const text = (from, name) => fs.renameSync(path.join(out, from), path.join(out, name));
text("LICENSE", "excalidraw-crossbuild.txt");
text("THIRD_PARTY_NOTICES.md", "third-party.txt");
text("licenses/FONTS.md", "fonts.txt");
for (const f of fs.readdirSync(path.join(out, "licenses"))) text(`licenses/${f}`, f);
fs.rmdirSync(path.join(out, "licenses"));
fs.copyFileSync(path.join(site, "node_modules/lit/LICENSE"), path.join(out, "lit.txt"));
