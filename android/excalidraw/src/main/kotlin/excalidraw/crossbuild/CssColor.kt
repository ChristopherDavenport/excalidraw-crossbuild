package excalidraw.crossbuild

import kotlin.math.roundToInt

/**
 * CSS color strings, as they appear in Excalidraw scenes and display lists,
 * to Android ARGB ints. Handles `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
 * `rgb()`/`rgba()`, `hsl()`/`hsla()`, the CSS named colors and
 * `transparent`. Note that `android.graphics.Color.parseColor` is not a
 * substitute: it reads `#aarrggbb` and its `green`/`gray` differ from CSS.
 */
object CssColor {
    private val cache = java.util.concurrent.ConcurrentHashMap<String, Int>()

    /** ARGB of [css], or [fallback] if it does not parse (as a canvas ignores an invalid color). */
    fun parse(css: String, fallback: Int = 0xFF000000.toInt()): Int =
        cache.getOrPut(css) { parseOrNull(css) ?: return fallback }

    fun parseOrNull(css: String): Int? {
        val s = css.trim().lowercase()
        if (s.isEmpty()) return null
        if (s.startsWith("#")) return hex(s.substring(1))
        val open = s.indexOf('(')
        if (open > 0 && s.endsWith(")")) {
            val fn = s.substring(0, open).trim()
            val args = s.substring(open + 1, s.length - 1)
                .replace("/", " ").replace(",", " ").split(' ').filter { it.isNotBlank() }
            return when (fn) {
                "rgb", "rgba" -> rgbFn(args)
                "hsl", "hsla" -> hslFn(args)
                else -> null
            }
        }
        if (s == "transparent") return 0
        return NAMED[s]?.let { 0xFF000000.toInt() or it }
    }

    private fun hex(h: String): Int? {
        if (!h.all { it in '0'..'9' || it in 'a'..'f' }) return null
        fun d(c: Char) = Character.digit(c, 16)
        return when (h.length) {
            3, 4 -> {
                val r = d(h[0]) * 17
                val g = d(h[1]) * 17
                val b = d(h[2]) * 17
                val a = if (h.length == 4) d(h[3]) * 17 else 255
                argb(a, r, g, b)
            }
            6, 8 -> {
                val r = h.substring(0, 2).toInt(16)
                val g = h.substring(2, 4).toInt(16)
                val b = h.substring(4, 6).toInt(16)
                val a = if (h.length == 8) h.substring(6, 8).toInt(16) else 255
                argb(a, r, g, b)
            }
            else -> null
        }
    }

    private fun channel(v: String): Int? = if (v.endsWith("%")) {
        v.dropLast(1).toDoubleOrNull()?.let { (it * 2.55).roundToInt() }
    } else {
        v.toDoubleOrNull()?.roundToInt()
    }?.coerceIn(0, 255)

    private fun alpha(v: String?): Int? = when {
        v == null -> 255
        v.endsWith("%") -> v.dropLast(1).toDoubleOrNull()?.let { (it * 2.55).roundToInt() }
        else -> v.toDoubleOrNull()?.let { (it * 255).roundToInt() }
    }?.coerceIn(0, 255)

    private fun rgbFn(a: List<String>): Int? {
        if (a.size != 3 && a.size != 4) return null
        return argb(
            alpha(a.getOrNull(3)) ?: return null,
            channel(a[0]) ?: return null,
            channel(a[1]) ?: return null,
            channel(a[2]) ?: return null,
        )
    }

    private fun hslFn(a: List<String>): Int? {
        if (a.size != 3 && a.size != 4) return null
        val h = (a[0].removeSuffix("deg").toDoubleOrNull() ?: return null).mod(360.0) / 360.0
        val s = (a[1].removeSuffix("%").toDoubleOrNull() ?: return null).coerceIn(0.0, 100.0) / 100.0
        val l = (a[2].removeSuffix("%").toDoubleOrNull() ?: return null).coerceIn(0.0, 100.0) / 100.0
        val q = if (l < 0.5) l * (1 + s) else l + s - l * s
        val p = 2 * l - q
        fun hue(t0: Double): Int {
            var t = t0
            if (t < 0) t += 1.0
            if (t > 1) t -= 1.0
            val v = when {
                t < 1.0 / 6 -> p + (q - p) * 6 * t
                t < 1.0 / 2 -> q
                t < 2.0 / 3 -> p + (q - p) * (2.0 / 3 - t) * 6
                else -> p
            }
            return (v * 255).roundToInt().coerceIn(0, 255)
        }
        return argb(alpha(a.getOrNull(3)) ?: return null, hue(h + 1.0 / 3), hue(h), hue(h - 1.0 / 3))
    }

    private fun argb(a: Int, r: Int, g: Int, b: Int) = (a shl 24) or (r shl 16) or (g shl 8) or b

    /** CSS Color Module Level 4 named colors. */
    private val NAMED: Map<String, Int> = """
        aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc
        bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a
        burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50
        cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b
        darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b
        darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000
        darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f
        darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff
        dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0
        forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700
        goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0
        hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa
        lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080
        lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3
        lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa
        lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00
        limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa
        mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371
        mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585
        midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead
        navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500
        orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093
        papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6
        purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1
        saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee
        sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090
        snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8
        tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5
        yellow ffff00 yellowgreen 9acd32
    """.trim().split(Regex("\\s+")).chunked(2).associate { (n, v) -> n to v.toInt(16) }
}
