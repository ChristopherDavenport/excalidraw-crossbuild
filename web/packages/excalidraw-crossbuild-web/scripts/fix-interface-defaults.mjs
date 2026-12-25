// Post-generation fix for ubrn 0.31 (run by `pnpm generate`): a UniFFI
// default argument (`#[uniffi::method(default(...))]`) becomes a default
// parameter on the generated class (`capture: UndoCapture | undefined =
// undefined`), but the `<Class>Like` interface keeps it required. Objects
// returned by the API are typed as the interface (`ExcalidrawDocument.open`
// returns `ExcalidrawDocumentLike`), so `doc.createElement(type, opts)` failed
// to type-check. This marks those parameters optional in the interface, as
// they are in the class. Remove once ubrn generates them so.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const file = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../src/generated/excalidraw_crossbuild_ffi.ts",
);
const lines = fs.readFileSync(file, "utf8").split("\n");

/** `name(params)` of a method line, or undefined. */
const methodOf = (line) => {
  const m = /^ {4}(?:static )?(\w+)\((.*)\)/.exec(line);
  return m ? { name: m[1], params: m[2] } : undefined;
};

// class name -> method name -> names of the parameters with a default
const defaults = new Map();
let current;
for (const line of lines) {
  const cls = /^export class (\w+) /.exec(line);
  if (cls) {
    current = new Map();
    defaults.set(cls[1], current);
    continue;
  }
  // (method bodies close at column 0: a class ends at the next export)
  if (/^export /.test(line)) current = undefined;
  const m = current && methodOf(line);
  if (!m) continue;
  // only the trailing run of defaulted parameters: TypeScript allows no
  // required parameter after an optional one (`reorder(ids = undefined,
  // order)` keeps `ids` required)
  const params = m.params.split(/,(?![^<(]*[>)])/).map((p) => p.trim());
  const names = [];
  for (const p of params.reverse()) {
    const d = /^(\w+)\??: [^=]+ = .+$/.exec(p);
    if (!d) break;
    names.push(d[1]);
  }
  if (names.length) current.set(m.name, names);
}

let fixed = 0;
let methods;
for (let i = 0; i < lines.length; i++) {
  const iface = /^export interface (\w+)Like /.exec(lines[i]);
  if (iface) {
    methods = defaults.get(iface[1]);
    continue;
  }
  if (/^export /.test(lines[i])) methods = undefined;
  const m = methods && methodOf(lines[i]);
  const names = m && methods.get(m.name);
  if (!names) continue;
  let line = lines[i];
  for (const name of names) {
    line = line.replace(new RegExp(`([(,] ?)${name}: `), `$1${name}?: `);
  }
  if (line !== lines[i]) {
    lines[i] = line;
    fixed++;
  }
}
fs.writeFileSync(file, lines.join("\n"));
console.log(`fix-interface-defaults: ${fixed} interface methods`);
