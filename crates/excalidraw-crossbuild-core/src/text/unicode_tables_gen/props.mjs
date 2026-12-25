// Step 1 of regenerating ../unicode_tables.rs, see tables.py.
// Dumps code point ranges for the regex properties used by textWrapping.ts,
// plus normalization data, as JSON. Runs under the same V8/ICU as upstream tests.
const ranges = (re) => {
  const out = [];
  let start = -1;
  for (let cp = 0; cp <= 0x10ffff; cp++) {
    if (cp >= 0xd800 && cp <= 0xdfff) { if (start >= 0) { out.push([start, cp - 1]); start = -1; } continue; }
    const m = re.test(String.fromCodePoint(cp));
    if (m && start < 0) start = cp;
    if (!m && start >= 0) { out.push([start, cp - 1]); start = -1; }
  }
  if (start >= 0) out.push([start, 0x10ffff]);
  return out;
};
const props = {
  CJK_SCRIPT: ranges(/^[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]$/u),
  EMOJI: ranges(/^[\p{Emoji}]$/u),
  EMOJI_MOST: ranges(/^[\p{Extended_Pictographic}\p{Emoji_Presentation}]$/u),
  EMOJI_MODIFIER: ranges(/^\p{Emoji_Modifier}$/u),
  REGIONAL_INDICATOR: ranges(/^\p{RI}$/u),
  JS_WHITESPACE: ranges(/^\s$/u),
};
// normalization
const isHangulSyllable = (cp) => cp >= 0xac00 && cp <= 0xd7a3;
const decomp = [];
const composites = [];
const stable = [];
for (let cp = 0; cp <= 0x10ffff; cp++) {
  if (cp >= 0xd800 && cp <= 0xdfff) continue;
  if (isHangulSyllable(cp)) continue;
  const s = String.fromCodePoint(cp);
  const d = s.normalize("NFD");
  if (d !== s) {
    decomp.push([cp, Array.from(d).map((c) => c.codePointAt(0))]);
    if (s.normalize("NFC") === s) composites.push(cp);
  } else {
    stable.push(cp);
  }
}
// combining (non-starter) detection among NFD-stable chars
const swaps = (a, b) => ("a" + a + b).normalize("NFD") !== "a" + a + b;
const marks = stable.filter((cp) => {
  const c = String.fromCodePoint(cp);
  return swaps(c, "̴") || swaps("ͅ", c);
});
const sorted = marks.map((cp) => String.fromCodePoint(cp)).sort((a, b) => (swaps(a, b) ? 1 : swaps(b, a) ? -1 : 0));
const groups = [];
for (const c of sorted) {
  const last = groups[groups.length - 1];
  if (last && !swaps(last[0], c) && !swaps(c, last[0])) last.push(c);
  else groups.push([c]);
}
console.log(JSON.stringify({
  unicode: process.versions.unicode,
  props,
  decomp,
  composites,
  cccGroups: groups.map((g) => g.map((c) => c.codePointAt(0))),
}));
