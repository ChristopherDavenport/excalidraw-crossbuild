//! Port of `packages/element/tests/textWrapping.test.ts`.

use excalidraw_crossbuild_core::text::measurements::char_width;
use excalidraw_crossbuild_core::text::{
    get_wrapped_text_lines, parse_tokens, wrap_text, CharWidthCache, TestMeasurer, TextMeasurer,
    WrappedTextLine,
};

// the font is irrelevant: the test measurer reports 10px per UTF-16 unit
const FONT: &str = "10px Cascadia, Segoe UI Emoji";

fn wrap(text: &str, max_width: f64) -> String {
    wrap_text(text, FONT, max_width, &TestMeasurer::new())
}

fn line(text: &str, start: usize, end: usize) -> WrappedTextLine {
    WrappedTextLine {
        text: text.to_owned(),
        start,
        end,
    }
}

#[test]
fn wraps_when_word_length_is_exactly_max_width() {
    // "Excalidraw" is 100 wide, exactly the max width
    assert_eq!(wrap("Hello Excalidraw", 100.0), "Hello\nExcalidraw");
}

#[test]
fn returns_text_as_is_if_max_width_is_invalid() {
    let text = "Hello Excalidraw";
    assert_eq!(wrap(text, f64::NAN), text);
    assert_eq!(wrap(text, -1.0), text);
    assert_eq!(wrap(text, f64::INFINITY), text);
}

#[test]
fn shows_text_when_max_width_reached() {
    assert_eq!(wrap("Hello😀", 10.0), "H\ne\nl\nl\no\n😀");
}

#[test]
fn does_not_wrap_number() {
    assert_eq!(
        wrap("don't wrap this number 99,100.99", 300.0),
        "don't wrap this number\n99,100.99"
    );
}

#[test]
fn trims_all_trailing_whitespaces() {
    assert_eq!(wrap("Hello     ", 50.0), "Hello");
}

#[test]
fn trims_all_but_one_trailing_whitespaces() {
    assert_eq!(wrap("Hello     ", 60.0), "Hello ");
}

#[test]
fn keeps_preceding_and_trims_trailing_whitespaces() {
    assert_eq!(wrap("  Hello  World", 90.0), "  Hello\nWorld");
}

#[test]
fn keeps_trailing_whitespaces_that_fit_in_the_trailing_line() {
    assert_eq!(
        wrap("   Hello  World            ", 90.0),
        "   Hello\nWorld    "
    );
    assert_eq!(
        wrap("Hello   Wo rl  d                     ", 100.0),
        "Hello   Wo\nrl  d     "
    );
}

#[test]
fn supports_multi_codepoint_emojis() {
    assert_eq!(wrap("😀🗺🔥👩🏽‍🦰👨‍👩‍👧‍👦🇨🇿", 1.0), "😀\n🗺\n🔥\n👩🏽‍🦰\n👨‍👩‍👧‍👦\n🇨🇿");
}

#[test]
fn wraps_text_with_hyphens() {
    let text = "Wikipedia is hosted by Wikimedia- Foundation, a non-profit organization that also hosts a range-of other projects";
    assert_eq!(
        wrap(text, 110.0),
        "Wikipedia\nis hosted\nby\nWikimedia-\nFoundation,\na non-\nprofit\norganizatio\nn that also\nhosts a\nrange-of\nother\nprojects"
    );
    assert_eq!(
        wrap("Hello thereusing-now", 100.0),
        "Hello\nthereusing\n-now"
    );
}

#[test]
fn wraps_nested_lists() {
    let text = "\tA) one tab\t\t- two tabs        - 8 spaces";
    assert_eq!(
        wrap(text, 100.0),
        "\tA) one\ntab\t\t- two\ntabs\n- 8 spaces"
    );
    assert_eq!(
        wrap(text, 50.0),
        "\tA)\none\ntab\n- two\ntabs\n- 8\nspace\ns"
    );
}

#[test]
fn retains_original_offsets_for_wrapped_lines() {
    let m = TestMeasurer::new();
    assert_eq!(
        get_wrapped_text_lines("Hello World!", FONT, 60.0, &m),
        vec![line("Hello", 0, 5), line("World!", 6, 12)]
    );
}

#[test]
fn excludes_whitespace_trimmed_at_soft_wrap_boundaries_from_offsets() {
    let m = TestMeasurer::new();
    assert_eq!(
        get_wrapped_text_lines("  Hello  World", FONT, 90.0, &m),
        vec![line("  Hello", 0, 7), line("World", 9, 14)]
    );
}

#[test]
fn retains_offsets_when_wrapping_a_single_long_token() {
    let m = TestMeasurer::new();
    assert_eq!(
        get_wrapped_text_lines("Excalidraw", FONT, 50.0, &m),
        vec![line("Excal", 0, 5), line("idraw", 5, 10)]
    );
}

#[test]
fn preserves_empty_hard_lines_in_metadata() {
    let m = TestMeasurer::new();
    assert_eq!(
        get_wrapped_text_lines("A\n\nB", FONT, 100.0, &m),
        vec![line("A", 0, 1), line("", 2, 2), line("B", 3, 4)]
    );
}

mod cjk {
    use super::wrap;

    #[test]
    fn breaks_each_cjk_character_when_width_is_very_small() {
        let text = "안녕하세요こんにちは世界ｺﾝﾆﾁハ你好";
        assert_eq!(
            wrap(text, 10.0),
            "안\n녕\n하\n세\n요\nこ\nん\nに\nち\nは\n世\n界\nｺ\nﾝ\nﾆ\nﾁ\nハ\n你\n好"
        );
    }

    #[test]
    fn breaks_cjk_text_into_longer_segments_when_width_is_larger() {
        let text = "안녕하세요こんにちは世界ｺﾝﾆﾁハ你好";
        assert_eq!(
            wrap(text, 30.0),
            "안녕하\n세요こ\nんにち\nは世界\nｺﾝﾆ\nﾁハ你\n好"
        );
    }

    #[test]
    fn handles_cjk_latin_emojis_and_whitespaces() {
        let text = "a醫 醫      bb  你好  world-i-😀🗺🔥";
        assert_eq!(wrap(text, 150.0), "a醫 醫      bb  你\n好  world-i-😀🗺\n🔥");
        assert_eq!(wrap(text, 50.0), "a醫 醫\nbb  你\n好\nworld\n-i-😀\n🗺🔥");
        assert_eq!(
            wrap(text, 30.0),
            "a醫\n醫\nbb\n你好\nwor\nld-\ni-\n😀\n🗺\n🔥"
        );
    }

    #[test]
    fn breaks_before_and_after_a_regular_cjk_character() {
        let text = "HelloたWorld";
        assert_eq!(wrap(text, 50.0), "Hello\nた\nWorld");
        assert_eq!(wrap(text, 60.0), "Helloた\nWorld");
    }

    #[test]
    fn breaks_before_and_after_certain_cjk_symbols() {
        let text = "こんにちは〃世界";
        assert_eq!(wrap(text, 50.0), "こんにちは\n〃世界");
        assert_eq!(wrap(text, 60.0), "こんにちは〃\n世界");
    }

    #[test]
    fn breaks_after_not_before_for_certain_cjk_pairs() {
        assert_eq!(wrap("Hello た。", 70.0), "Hello\nた。");
    }

    #[test]
    fn breaks_before_not_after_for_certain_cjk_pairs() {
        assert_eq!(wrap("Hello「たWorld」", 60.0), "Hello\n「た\nWorld」");
    }

    #[test]
    fn breaks_after_not_before_for_certain_cjk_character_pairs() {
        assert_eq!(wrap("「Helloた」World", 70.0), "「Hello\nた」World");
    }

    #[test]
    fn breaks_chinese_sentences() {
        let text = "中国你好！这是一个测试。\n我们来看看：人民币¥1234「很贵」\n（括号）、逗号，句号。空格 换行　全角符号…—";
        assert_eq!(
            wrap(text, 80.0),
            "中国你好！这是一\n个测试。\n我们来看看：人民\n币¥1234「很\n贵」\n（括号）、逗号，\n句号。空格 换行\n全角符号…—"
        );
        assert_eq!(
            wrap(text, 50.0),
            "中国你好！\n这是一个测\n试。\n我们来看\n看：人民币\n¥1234\n「很贵」\n（括号）、\n逗号，句\n号。空格\n换行　全角\n符号…—"
        );
    }

    #[test]
    fn breaks_japanese_sentences() {
        let text = "日本こんにちは！これはテストです。\n  見てみましょう：円￥1234「高い」\n  （括弧）、読点、句点。\n  空白 改行　全角記号…ー";
        assert_eq!(
            wrap(text, 80.0),
            "日本こんにちは！\nこれはテストで\nす。\n  見てみましょ\nう：円￥1234\n「高い」\n  （括弧）、読\n点、句点。\n  空白 改行\n全角記号…ー"
        );
        assert_eq!(
            wrap(text, 50.0),
            "日本こんに\nちは！これ\nはテストで\nす。\n  見てみ\nましょう：\n円\n￥1234\n「高い」\n  （括\n弧）、読\n点、句点。\n  空白\n改行　全角\n記号…ー"
        );
    }

    #[test]
    fn breaks_korean_sentences() {
        let text = "한국 안녕하세요! 이것은 테스트입니다.\n우리 보자: 원화₩1234「비싸다」\n(괄호), 쉼표, 마침표.\n공백 줄바꿈　전각기호…—";
        assert_eq!(
            wrap(text, 80.0),
            "한국 안녕하세\n요! 이것은 테\n스트입니다.\n우리 보자: 원\n화₩1234「비\n싸다」\n(괄호), 쉼\n표, 마침표.\n공백 줄바꿈　전\n각기호…—"
        );
        assert_eq!(
            wrap(text, 60.0),
            "한국 안녕하\n세요! 이것\n은 테스트입\n니다.\n우리 보자:\n원화\n₩1234\n「비싸다」\n(괄호),\n쉼표, 마침\n표.\n공백 줄바꿈\n전각기호…—"
        );
    }
}

mod leading_whitespaces {
    use super::wrap;

    const TEXT: &str = "  \t   Hello world";

    #[test]
    fn preserves_leading_whitespaces() {
        assert_eq!(wrap(TEXT, 120.0), "  \t   Hello\nworld");
    }

    #[test]
    fn breaks_and_collapses_leading_whitespaces_when_line_breaks() {
        assert_eq!(wrap(TEXT, 60.0), "\nHello\nworld");
    }

    #[test]
    fn breaks_and_collapses_leading_whitespaces_when_words_break() {
        assert_eq!(wrap(TEXT, 30.0), "\nHel\nlo\nwor\nld");
    }
}

mod trailing_whitespaces {
    use super::wrap;

    #[test]
    fn does_not_add_new_lines_for_trailing_spaces() {
        let text = "Hello whats up     ";
        assert_eq!(wrap(text, 190.0), text);
    }

    #[test]
    fn ignores_trailing_whitespaces_when_line_breaks() {
        let text = "Hippopotomonstrosesquippedaliophobia        ??????";
        assert_eq!(
            wrap(text, 400.0),
            "Hippopotomonstrosesquippedaliophobia\n??????"
        );
    }

    #[test]
    fn does_not_ignore_trailing_whitespaces_when_word_breaks() {
        let text = "Hippopotomonstrosesquippedaliophobia        ??????";
        assert_eq!(
            wrap(text, 300.0),
            "Hippopotomonstrosesquippedalio\nphobia        ??????"
        );
    }

    #[test]
    fn ignores_trailing_whitespaces_when_word_breaks_and_line_breaks() {
        let text = "Hippopotomonstrosesquippedaliophobia        ??????";
        assert_eq!(
            wrap(text, 180.0),
            "Hippopotomonstrose\nsquippedaliophobia\n??????"
        );
    }
}

#[test]
fn text_without_new_lines() {
    let text = "Hello whats up";
    for (width, expected) in [
        // break all words when width of each word is less than container width
        (70.0, "Hello\nwhats\nup"),
        // break all characters when width of each character is less than container width
        (15.0, "H\ne\nl\nl\no\nw\nh\na\nt\ns\nu\np"),
        // break words as per the width
        (130.0, "Hello whats\nup"),
        // fit the container
        (240.0, "Hello whats up"),
        // push the word if its equal to max width
        (50.0, "Hello\nwhats\nup"),
    ] {
        assert_eq!(wrap(text, width), expected, "width {width}");
    }
}

#[test]
fn text_with_new_lines() {
    let text = "Hello\n  whats up";
    for (width, expected) in [
        (70.0, "Hello\n  whats\nup"),
        (15.0, "H\ne\nl\nl\no\n\nw\nh\na\nt\ns\nu\np"),
        (140.0, "Hello\n  whats up"),
    ] {
        assert_eq!(wrap(text, width), expected, "width {width}");
    }
}

#[test]
fn long_text() {
    let text = "hellolongtextthisiswhatsupwithyouIamtypingggggandtypinggg break it now";
    for (width, expected) in [
        (
            160.0,
            "hellolongtextthi\nsiswhatsupwithyo\nuIamtypingggggan\ndtypinggg break\nit now",
        ),
        (
            120.0,
            "hellolongtex\ntthisiswhats\nupwithyouIam\ntypingggggan\ndtypinggg\nbreak it now",
        ),
        (
            590.0,
            "hellolongtextthisiswhatsupwithyouIamtypingggggandtypinggg\nbreak it now",
        ),
    ] {
        assert_eq!(wrap(text, width), expected, "width {width}");
    }
}

/// A font which pulls a letter and a space 3px together, and "A" and "V"
/// 2px: a line is narrower than its characters measured one by one.
struct KerningMeasurer {
    cache: CharWidthCache,
}

impl TextMeasurer for KerningMeasurer {
    fn line_width(&self, text: &str, _font: &str) -> f64 {
        let kerning = |a: char, b: char| {
            if (a == ' ') != (b == ' ') {
                3.0
            } else if (a, b) == ('A', 'V') || (a, b) == ('V', 'A') {
                2.0
            } else {
                0.0
            }
        };
        let chars: Vec<char> = text.chars().collect();
        (0..chars.len()).fold(0.0, |width, i| {
            width + 10.0
                - if i > 0 {
                    kerning(chars[i - 1], chars[i])
                } else {
                    0.0
                }
        })
    }

    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        Some(&self.cache)
    }
}

mod kerning {
    use super::*;

    const KERNING_FONT: &str = "10px Kerning";

    fn measurer() -> KerningMeasurer {
        KerningMeasurer {
            cache: CharWidthCache::new(),
        }
    }

    #[test]
    fn breaks_a_line_of_single_letters_where_the_whole_line_stops_fitting() {
        // "A V A T A R A" is 13 characters and 94px wide: adding up the
        // letters' own widths would break it after "A V A T A"
        assert_eq!(
            wrap_text("A V A T A R A V A T A R", KERNING_FONT, 100.0, &measurer()),
            "A V A T A R A\nV A T A R"
        );
    }

    #[test]
    fn breaks_a_long_word_where_the_whole_line_stops_fitting() {
        // "AVAVAVAVAVAV" is 12 characters and 98px wide
        assert_eq!(
            wrap_text("AVAVAVAVAVAVAVAVAV", KERNING_FONT, 100.0, &measurer()),
            "AVAVAVAVAVAV\nAVAVAV"
        );
    }

    #[test]
    fn char_widths_are_cached_per_measurer() {
        let m = measurer();
        assert_eq!(char_width("A", KERNING_FONT, &m), 10.0);
        assert_eq!(
            m.cache.get_cache(KERNING_FONT).unwrap().get(&(b'A' as u16)),
            Some(&10.0)
        );
    }
}

mod parse_tokens {
    use super::parse_tokens;

    fn tokens(text: &str) -> Vec<String> {
        parse_tokens(text)
    }

    #[test]
    fn tokenizes_latin() {
        assert_eq!(
            tokens("Excalidraw is a virtual collaborative whiteboard"),
            [
                "Excalidraw",
                " ",
                "is",
                " ",
                "a",
                " ",
                "virtual",
                " ",
                "collaborative",
                " ",
                "whiteboard"
            ]
        );

        assert_eq!(
            tokens("Wikipedia is hosted by Wikimedia- Foundation, a non-profit organization that also hosts a range-of other projects"),
            [
                "Wikipedia",
                " ",
                "is",
                " ",
                "hosted",
                " ",
                "by",
                " ",
                "Wikimedia-",
                " ",
                "Foundation,",
                " ",
                "a",
                " ",
                "non-",
                "profit",
                " ",
                "organization",
                " ",
                "that",
                " ",
                "also",
                " ",
                "hosts",
                " ",
                "a",
                " ",
                "range-",
                "of",
                " ",
                "other",
                " ",
                "projects",
            ]
        );
    }

    #[test]
    fn does_not_tokenize_number() {
        assert_eq!(tokens("99,100.99"), ["99,100.99"]);
    }

    #[test]
    fn tokenizes_joined_emojis() {
        assert_eq!(
            tokens("😬🌍🗺🔥☂️👩🏽‍🦰👨‍👩‍👧‍👦👩🏾‍🔬🏳️‍🌈🧔‍♀️🧑‍🤝‍🧑🙅🏽‍♂️✅0️⃣🇨🇿🦅"),
            [
                "😬",
                "🌍",
                "🗺",
                "🔥",
                "☂️",
                "👩🏽‍🦰",
                "👨‍👩‍👧‍👦",
                "👩🏾‍🔬",
                "🏳️‍🌈",
                "🧔‍♀️",
                "🧑‍🤝‍🧑",
                "🙅🏽‍♂️",
                "✅",
                "0️⃣",
                "🇨🇿",
                "🦅",
            ]
        );
    }

    #[test]
    fn tokenizes_emojis_mixed_with_mixed_text() {
        assert_eq!(
            tokens("😬a🌍b🗺c🔥d☂️《👩🏽‍🦰》👨‍👩‍👧‍👦德👩🏾‍🔬こ🏳️‍🌈안🧔‍♀️g🧑‍🤝‍🧑h🙅🏽‍♂️e✅f0️⃣g🇨🇿10🦅#hash"),
            [
                "😬",
                "a",
                "🌍",
                "b",
                "🗺",
                "c",
                "🔥",
                "d",
                "☂️",
                "《",
                "👩🏽‍🦰",
                "》",
                "👨‍👩‍👧‍👦",
                "德",
                "👩🏾‍🔬",
                "こ",
                "🏳️‍🌈",
                "안",
                "🧔‍♀️",
                "g",
                "🧑‍🤝‍🧑",
                "h",
                "🙅🏽‍♂️",
                "e",
                "✅",
                // keycaps don't break, traded for hash and numbers not breaking
                "f0️⃣g",
                "🇨🇿",
                // numbers don't break, though matched by \p{Emoji}
                "10",
                "🦅",
                "#hash",
            ]
        );
    }

    #[test]
    fn tokenizes_decomposed_chars_into_their_composed_variants() {
        // each character in decomposed form
        let text = "c\u{30c}\u{3066}\u{3099}a\u{308}\u{3072}\u{309a}\u{3b5}\u{301}\u{1103}\u{1161}\u{438}\u{306}\u{1112}\u{1161}\u{11ab}";
        let t = tokens(text);
        assert_eq!(t.len(), 8);
        assert_eq!(t, ["č", "で", "ä", "ぴ", "έ", "다", "й", "한"]);
    }

    #[test]
    fn tokenizes_artificial_cjk() {
        let text = "《道德經》醫-醫こんにちは世界！안녕하세요세계；요』,다.다...원/달(((다)))[[1]]〚({((한))>)〛(「た」)た…[Hello] \t　World？ニューヨーク・￥3700.55す。090-1234-5678￥1,000〜＄5,000「素晴らしい！」〔重要〕＃１：Taro君30％は、（たなばた）〰￥110±￥570で20℃〜9:30〜10:00【一番】";
        let t = tokens(text);
        // the full tokenization, as upstream's comment lists it
        let expected = [
            "《道",
            "德",
            "經》",
            "醫-",
            "醫",
            "こ",
            "ん",
            "に",
            "ち",
            "は",
            "世",
            "界！",
            "안",
            "녕",
            "하",
            "세",
            "요",
            "세",
            "계；",
            "요』,",
            "다.",
            "다...",
            "원/",
            "달",
            "(((다)))",
            "[[1]]",
            "〚({((한))>)〛",
            "(「た」)",
            "た…",
            "[Hello]",
            " ",
            "\t",
            "　",
            "World？",
            "ニ",
            "ュ",
            "ー",
            "ヨ",
            "ー",
            "ク・",
            "￥3700.55",
            "す。",
            "090-",
            "1234-",
            "5678",
            "￥1,000〜",
            "＄5,000",
            "「素",
            "晴",
            "ら",
            "し",
            "い！」",
            "〔重",
            "要〕",
            "＃",
            "１：",
            "Taro",
            "君",
            "30％",
            "は、",
            "（た",
            "な",
            "ば",
            "た）",
            "〰",
            "￥110±",
            "￥570",
            "で",
            "20℃〜",
            "9:30〜",
            "10:00",
            "【一",
            "番】",
        ];
        assert_eq!(t, expected);

        for token in [
            // Latin
            "[[1]]",
            "[Hello]",
            "World？",
            "Taro",
            // Chinese
            "《道",
            "德",
            "經》",
            "醫-",
            "醫",
            // Japanese
            "こ",
            "ん",
            "に",
            "ち",
            "は",
            "世",
            "ク・",
            "界！",
            "た…",
            "す。",
            "ュ",
            "「素",
            "晴",
            "ら",
            "し",
            "い！」",
            "君",
            "は、",
            "（た",
            "な",
            "ば",
            "た）",
            "で",
            "【一",
            "番】",
            // Korean
            "안",
            "녕",
            "하",
            "세",
            "요",
            "계；",
            "요』,",
            "다.",
            "다...",
            "원/",
            "달",
            "(((다)))",
            "〚({((한))>)〛",
            "(「た」)",
            // numbers and units
            "￥3700.55",
            "090-",
            "1234-",
            "5678",
            "￥1,000〜",
            "＄5,000",
            "１：",
            "30％",
            "￥110±",
            "20℃〜",
            "9:30〜",
            "10:00",
            // punctuation and symbols
            " ",
            "\t",
            "　",
            "ニ",
            "ー",
            "ヨ",
            "〰",
            "＃",
        ] {
            assert!(t.iter().any(|x| x == token), "missing token {token:?}");
        }
    }
}
