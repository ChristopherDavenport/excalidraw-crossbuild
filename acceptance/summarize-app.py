#!/usr/bin/env python3
"""Summarize app results: acceptance/out/app/app-results.json (corpus mode)
or app-reopen-results.json. Usage: summarize-app.py <results.json> [--detail PATTERN]"""
import json, re, sys
from collections import defaultdict

args = sys.argv[1:]
path = args[0]
detail = args[args.index("--detail") + 1] if "--detail" in args else None
r = json.load(open(path))

def show(v):
    s = json.dumps(v)
    return s if len(s) < 90 else s[:90] + "…"

files = r["files"]
bad = [f for f in files if f.get("error")]
noisy = [f for f in files if f.get("console")]
print(f"open in app: {len(files)} files, {len(bad)} failed, {len(noisy)} with console errors/warnings")
for f in bad:
    print("  ERROR", f["file"], f["error"][:300])
for f in noisy:
    for c in f["console"][:5]:
        print("  CONSOLE", f["file"], c[:240])
blocked = sorted({u for f in files for u in f.get("blockedRequests", [])})
if blocked:
    print(f"  blocked external requests: {blocked[:6]}")
groups = defaultdict(list)
for f in files:
    for d in f.get("diffs", []):
        key = (d["type"], re.sub(r"\[\d+\]", "[i]", d["path"]) + ("  [known]" if d.get("known") else ""))
        groups[key].append({**d, "f": f["file"]})
unknown = sum(len(v) for k, v in groups.items() if "[known]" not in k[1])
print(f"\nfile vs scene in app: {sum(len(v) for v in groups.values())} differing fields ({unknown} unexplained) in {len(groups)} groups")
for (t, p), ds in sorted(groups.items(), key=lambda kv: -len(kv[1])):
    scenes = sorted({d["f"].split(".")[0] for d in ds})
    ex = ds[0]
    print(f"  {len(ds):4d}  {t}.{p}   e.g. file {show(ex.get('file'))} -> app {show(ex.get('app'))}   [{', '.join(scenes)}]")
    if detail and re.search(detail, f"{t}.{p}"):
        for d in ds:
            print(f"        {d['f']} {d['id']}: {show(d.get('file'))} -> {show(d.get('app'))}")
tc = [(f["file"], t) for f in files for t in f.get("textCheck", [])]
n_text = sum(1 for f in files if "textCheck" in f)
print(f"\ntext re-measured/re-wrapped by the app: {len(tc)} mismatches in {n_text} files")
for fname, t in tc:
    if fname.endswith(".excalidraw") or fname.endswith(".edited.excalidraw"):
        print(f"  {fname} {t['check']} {t['font']!r} {show(t.get('text', '')[:30]) if t['check']=='width' else ''} stored {show(t['stored'])} app {show(t['app'])}")
ex = r.get("exports", [])
if ex:
    print(f"\nbrowser exportScene vs ours: {len(ex)} SVGs, {sum(1 for e in ex if e.get('identical'))} identical")
    for e in ex:
        if e.get("error"):
            print(f"  ERROR {e['file']}: {e['error'][:200]}")
        elif not e.get("identical"):
            fd = e["firstDifference"]
            print(f"  DIFF {e['file']} at {fd['at']}\n     ours: {fd['ours']!r}\n     app:  {fd['app']!r}")
