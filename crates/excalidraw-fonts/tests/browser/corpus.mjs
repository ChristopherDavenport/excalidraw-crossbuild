// The measurement corpus: font strings x sizes x texts. Written to
// tests/data/corpus.json by measure.mjs; the Rust tests read it from there.

// as getFontString builds them (packages/common/src/utils.ts), plus chains
// of bundled families only, which exercise per-character fallback without
// depending on the machine's system fonts
export const FONTS = [
  "Excalifont, Xiaolai, sans-serif, Segoe UI Emoji",
  "Virgil, sans-serif, Segoe UI Emoji",
  "Nunito, sans-serif, Segoe UI Emoji",
  "Lilita One, sans-serif, Segoe UI Emoji",
  "Comic Shanns, monospace, Segoe UI Emoji",
  "Liberation Sans, sans-serif, Segoe UI Emoji",
  "Cascadia, monospace, Segoe UI Emoji",
  "Assistant, sans-serif, Segoe UI Emoji",
  "Excalifont, Liberation Sans",
  "Comic Shanns, Cascadia, Liberation Sans",
  "Lilita One, Nunito, Liberation Sans",
  "Virgil, Assistant",
];

// whole, half and arbitrary fractional sizes: zoomed or scaled text gets
// sizes like 100/7 px, which no engine can represent exactly in 26.6
export const SIZES = [
  16, 20, 28, 36, 27.5, 13.37, 27.4, 9.333333333333334, 14.285714285714286,
  17.123456789, 26.407766990291265, 33.33333333333333, 11.764705882352942,
  19.047619047619047, 22.22222222222222, 41.37931034482759,
];

const ascii = [];
for (let c = 0x21; c < 0x7f; c++) ascii.push(String.fromCharCode(c));

export const TEXTS = [
  // single characters (what charWidth caches)
  ...ascii,
  " ",
  " ",
  "é",
  "ß",
  "Ж",
  "λ",
  "€",
  "—",
  "…",
  // all of ASCII
  ascii.join(""),
  // words and sentences
  "Hello, world!",
  "The quick brown fox jumps over the lazy dog.",
  "Sphinx of black quartz, judge my vow",
  "0123456789",
  "3.14159 + 2.71828 = 5.85987",
  "excalidraw",
  "Excalidraw is a virtual collaborative whiteboard tool",
  // kerning
  "AV",
  "AVA",
  "To",
  "Ty",
  "Wa",
  "We",
  "Yo",
  "LT",
  "P.",
  "F,",
  "r.",
  "y.",
  "AVATAR",
  "A V A T A R",
  "WAVE",
  "Toyota",
  "VAT LTD",
  "\"Yes,\" Tom said.",
  "(f) [j] {y}",
  "T. Y. V. W.",
  // ligatures / contextual alternates
  "fi fl ffi ffl",
  "office afflict",
  "--> <= != == === => ->",
  "www ... ---",
  "1/2 1st 2nd",
  // spaces
  "   ",
  "a  b",
  "a b",
  " leading",
  "trailing ",
  // Latin beyond ASCII
  "Café déjà vu, naïve façade",
  "Zażółć gęślą jaźń",
  "Ærøskøbing Œuvre Straße",
  "Ångström İstanbul ıi",
  "Đặng Thị Hồng Nhung",
  "Ünïcödé ñ ç ğ ş",
  // Greek, Cyrillic
  "Καλημέρα κόσμε",
  "Привет, мир!",
  "Съешь же ещё этих мягких французских булок",
  "Ґанок їжак Єва",
  "№ 5",
  // mixed scripts (separate runs)
  "Hello Привет Γειά",
  "AБ aя ТоТо",
  "Version 2.0 (бета)",
  // combining marks
  "é ñ ä",
  "café",
  // punctuation and symbols
  "“Quotes” ‘single’ «guillemets»",
  "— – … • · ‰ † ‡",
  "€ £ ¥ ¢ ™ © ® ° ± × ÷",
  "← → ↑ ↓ ≤ ≥ ≠ ∑ √ ∞ ½ ¼",
  "!@#$%^&*()_+-=[]{};':\",./<>?\\|`~",
  // long lines
  "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
  "WAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWAWA",
  "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii",
  "The 5 boxing wizards jump quickly; Pack my box with five dozen liquor jugs! How vexingly quick daft zebras jump. Bright vixens jump; dozy fowl quack.",
  // CJK (Xiaolai, with the cjk feature)
  "你好，世界",
  "中文English混合",
  "こんにちは",
  "日本語のテキスト",
  "漢字かなカナ",
  "繁體中文測試",
  // not covered by any bundled font (system fallback in browsers)
  "😀",
  "Hi 👋🏽",
  "한국어",
  "שלום",
  "مرحبا",
];
