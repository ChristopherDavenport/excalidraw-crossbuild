#!/usr/bin/env python3
"""Summarize acceptance/out/upstream-results.json: element field diffs grouped
by (element type, field path, change), load errors, console output, export
results. Usage: summarize.py [results.json] [--detail PATTERN]"""
import json, re, sys
from collections import defaultdict

args = sys.argv[1:]
path = args[0] if args and not args[0].startswith("--") else "acceptance/out/upstream-results.json"
detail = args[args.index("--detail") + 1] if "--detail" in args else None
r = json.load(open(path))

def show(v):
    s = "(absent)" if v is None and False else json.dumps(v)
    return s if len(s) < 90 else s[:90] + "…"

def norm(p):
    return re.sub(r"\[\d+\]", "[i]", p)

files = r["files"]
print(f"load: {len(files)} files, {sum(1 for f in files if f.get('error'))} errors, "
      f"{sum(1 for f in files if f.get('console'))} with console output, "
      f"{sum(1 for f in files if not f.get('error') and not f.get('elementDiffs') and not f.get('sceneDiffs') and not f.get('console'))} clean")
for f in files:
    if f.get("error"):
        print("  ERROR", f["file"], f["error"])
    for c in f.get("console", []):
        print("  CONSOLE", f["file"], c[:200])

groups = defaultdict(list)
for f in files:
    for d in f.get("elementDiffs", []):
        key = (d["type"], norm(d["path"]) + ("  [known]" if d.get("known") else ""))
        groups[key].append(d)
    for d in f.get("sceneDiffs", []):
        groups[("scene", norm(d["path"]))].append({**d, "file": f["file"], "id": "-"})
print(f"\nrestore diffs: {sum(len(v) for v in groups.values())} fields in {len(groups)} groups")
for (t, p), ds in sorted(groups.items(), key=lambda kv: -len(kv[1])):
    scenes = sorted({d["file"].split(".")[0] for d in ds})
    ex = ds[0]
    print(f"  {len(ds):4d}  {t}.{p}   e.g. ours {show(ex.get('ours'))} -> upstream {show(ex.get('upstream'))}   [{', '.join(scenes)}]")
    if detail and re.search(detail, f"{t}.{p}"):
        for d in ds:
            print(f"        {d['file']} {d['id']}: {show(d.get('ours'))} -> {show(d.get('upstream'))}")

ex = r["exports"]
print(f"\nexport: {len(ex)} SVGs, {sum(1 for e in ex if e.get('identical'))} identical, "
      f"{sum(1 for e in ex if e.get('payloadDiffs'))} with embedded-scene diffs")
for e in ex:
    if not e.get("identical"):
        fd = e.get("firstDifference", {})
        print(f"  DIFF {e['file']} at {fd.get('at')}\n     ours:     {fd.get('ours','')[:240]!r}\n     upstream: {fd.get('upstream','')[:240]!r}")
    for d in e.get("payloadDiffs", [])[:5]:
        print(f"  PAYLOAD {e['file']} {d['path']}: {show(d.get('ours'))} -> {show(d.get('upstream'))}")
