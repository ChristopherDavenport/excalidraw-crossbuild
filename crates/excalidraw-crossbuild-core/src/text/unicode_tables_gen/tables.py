# Builds ../unicode_tables.rs from props.json (written by props.mjs):
#   node props.mjs > props.json && python3 tables.py && mv unicode_tables.rs ..
# node supplies the regex property classes and the canonical ordering (its
# Unicode version is the one upstream runs on); python supplies combining-class
# values and single-level decompositions for the composition pairs.
import json, unicodedata, sys
d = json.load(open('props.json'))

# --- ccc: node gives the order groups (Unicode 16), python the numeric values (Unicode 15)
ccc = {}
prev = 0
for g in d['cccGroups']:
    vals = {unicodedata.combining(chr(c)) for c in g if unicodedata.name(chr(c), None)}
    vals.discard(0)
    assert len(vals) == 1, (g[:5], vals)
    v = vals.pop()
    assert v > prev, (v, prev)
    prev = v
    for c in g:
        ccc[c] = v
# python's non-zero ccc chars must all be in node's set (python is older)
for cp in range(0x110000):
    if 0xd800 <= cp <= 0xdfff: continue
    c = unicodedata.combining(chr(cp))
    if c and unicodedata.decomposition(chr(cp)) == '' :
        assert ccc.get(cp) == c, (hex(cp), c, ccc.get(cp))

# --- compositions
comp = []
node_only = []
for cp in d['composites']:
    raw = unicodedata.decomposition(chr(cp))
    if raw and not raw.startswith('<'):
        parts = [int(x, 16) for x in raw.split()]
        assert len(parts) == 2, hex(cp)
        comp.append((parts[0], parts[1], cp))
    elif not raw and unicodedata.name(chr(cp), None) is None:
        node_only.append(cp)
    else:
        raise SystemExit(f"unexpected composite {cp:x} {raw!r}")
# new in Unicode 16: derive from node's full decomposition (all are base + one mark)
decomp = dict((cp, seq) for cp, seq in d['decomp'])
for cp in node_only:
    seq = decomp[cp]
    prefix = seq[:-1]
    if len(prefix) == 1:
        l = prefix[0]
    else:
        cands = [c for c in d['composites'] if decomp[c] == prefix]
        assert len(cands) == 1, (hex(cp), seq, cands)
        l = cands[0]
    comp.append((l, seq[-1], cp))
print("node-only composites:", [hex(c) for c in node_only], file=sys.stderr)
comp.sort()

def ranges(name, rs):
    body = ",".join(f"(0x{a:X},0x{b:X})" for a, b in rs)
    return f"pub(super) static {name}: &[(u32, u32)] = &[{body}];\n"

out = []
out.append("//! Generated from V8 (Unicode %s) and Python's `unicodedata` by\n//! `unicode_tables_gen/` (`node props.mjs > props.json && python3 tables.py`); do not edit.\n" % d['unicode'])
out.append("//! Character classes used by `textWrapping.ts` regexes, and the data for NFC.\n\n")
for k, v in d['props'].items():
    out.append(ranges(k, v))
cc = sorted(ccc.items())
out.append("/// Canonical combining class of every non-starter (NFD-stable chars only).\n")
out.append("pub(super) static CANONICAL_COMBINING_CLASS: &[(u32, u8)] = &[" + ",".join(f"(0x{a:X},{b})" for a, b in cc) + "];\n")
out.append("/// Full canonical decomposition (Hangul syllables excluded: algorithmic).\n")
out.append("pub(super) static CANONICAL_DECOMPOSITION: &[(u32, &[u32])] = &[" + ",".join(f"(0x{a:X},&[{','.join(f'0x{x:X}' for x in s)}])" for a, s in sorted(decomp.items())) + "];\n")
out.append("/// Primary composites: (starter, combining, composite), sorted.\n")
out.append("pub(super) static CANONICAL_COMPOSITION: &[(u32, u32, u32)] = &[" + ",".join(f"(0x{a:X},0x{b:X},0x{c:X})" for a, b, c in comp) + "];\n")
open('unicode_tables.rs', 'w').write("".join(out))
print(len(cc), len(decomp), len(comp), file=sys.stderr)
