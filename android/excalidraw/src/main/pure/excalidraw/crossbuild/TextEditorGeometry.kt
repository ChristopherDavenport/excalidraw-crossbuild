package excalidraw.crossbuild

import kotlin.math.sqrt

/**
 * The pure parts of [TextEditorController] (the Android port of the web
 * text editor, web/packages/excalidraw-crossbuild-lit/src/text-editor.ts):
 * the font tables, a label's text box, and where the edit box goes. Pure
 * Kotlin (no android.*), so the host JVM tests can run it.
 */
object TextEditorGeometry {
    /** upstream's `BOUND_TEXT_PADDING` (constants.ts). */
    const val BOUND_TEXT_PADDING = 5.0

    /** upstream's `FONT_FAMILY` (constants.ts): CSS family name by id. */
    private val FONT_FAMILY_NAMES = mapOf(
        1 to "Virgil",
        2 to "Helvetica",
        3 to "Cascadia",
        5 to "Excalifont",
        6 to "Nunito",
        7 to "Lilita One",
        8 to "Comic Shanns",
        9 to "Liberation Sans",
        10 to "Assistant",
    )

    /** Unitless line heights (`FONT_METADATA` metrics), for new text before it exists. */
    private val LINE_HEIGHTS = mapOf(
        1 to 1.25,
        2 to 1.15,
        3 to 1.2,
        5 to 1.25,
        6 to 1.35,
        7 to 1.15,
        8 to 1.25,
        9 to 1.15,
        10 to 1.25,
    )

    /** The line height of a new text in font [family] (an id; 1.25 for unknown ids). */
    fun lineHeightOf(family: Int?): Double = family?.let { LINE_HEIGHTS[it] } ?: 1.25

    /**
     * upstream's `getFontFamilyString` (utils.ts) with
     * `getFontFamilyFallbacks`: the CSS font-family for a font id, or for a
     * family [name] (a string `fontFamily`), as the web editor's
     * `fontFamilyCss`. [id] null and [name] null: Excalifont.
     */
    fun fontFamilyCss(id: Int?, name: String? = null): String {
        val i = id ?: 5
        val generic = if (i == 3 || i == 8) "monospace" else "sans-serif"
        val fallbacks = if (i == 5) listOf("Xiaolai", generic, "Segoe UI Emoji") else listOf(generic, "Segoe UI Emoji")
        val n = name ?: FONT_FAMILY_NAMES[i] ?: return "Segoe UI Emoji"
        val quoted = if (n.any { it.isWhitespace() }) "\"$n\"" else n
        return (listOf(quoted) + fallbacks).joinToString(", ")
    }

    /** JS `Math.round` (half up). */
    private fun jsRound(v: Double): Double = kotlin.math.floor(v + 0.5)

    /**
     * upstream's `getBoundTextMaxWidth` / `getBoundTextMaxHeight`
     * (textElement.ts / containerCache): the room for a label in a
     * container of [type] and size [width] × [height]; (width, height).
     */
    fun labelBox(type: String, width: Double, height: Double): Pair<Double, Double> {
        val p = BOUND_TEXT_PADDING * 2
        return when (type) {
            "ellipse" -> (jsRound(width / 2 * sqrt(2.0)) - p) to (jsRound(height / 2 * sqrt(2.0)) - p)
            "diamond" -> (jsRound(width / 2) - p) to (jsRound(height / 2) - p)
            else -> (width - p) to (height - p)
        }
    }

    /** Where the edit box goes, in view units: its box and the point it turns about. */
    data class Box(
        val left: Double,
        val top: Double,
        val width: Double,
        val height: Double,
        val pivotX: Double,
        val pivotY: Double,
    )

    /** A container's box, scene coordinates. */
    data class Container(val type: String, val x: Double, val y: Double, val width: Double, val height: Double)

    /**
     * upstream's `updateWysiwygStyle`, as the web editor's `layout`: the
     * edit box for a label of [container] (its width the label box, its
     * height [contentHeight], placed by [verticalAlign]), or for a free
     * text anchored at its left edge, center or right edge by [textAlign]
     * ([at]: the new text's point; otherwise the existing text's
     * [x], [y], [width], [height]), [contentWidth] × [contentHeight] big.
     * Content sizes are in view units; [lineHeightPx] is one line in view
     * units (the minimum height). [toView] maps a scene point to the view.
     */
    fun layout(
        zoom: Double,
        toView: (Double, Double) -> Pair<Double, Double>,
        container: Container?,
        at: Pair<Double, Double>?,
        existing: Boolean,
        x: Double,
        y: Double,
        width: Double,
        height: Double,
        textAlign: String,
        verticalAlign: String,
        lineHeightPx: Double,
        contentWidth: Double,
        contentHeight: Double,
    ): Box {
        val h = maxOf(lineHeightPx, contentHeight)
        if (container != null) {
            val (bw, bh) = labelBox(container.type, container.width, container.height)
            val w = maxOf(1.0, bw * zoom)
            val (cx, cy) = toView(container.x + container.width / 2, container.y + container.height / 2)
            val room = bh * zoom
            val top = when (verticalAlign) {
                "top" -> cy - room / 2
                "bottom" -> cy + room / 2 - h
                else -> cy - h / 2
            }
            return Box(cx - w / 2, top, w, h, cx, cy)
        }
        val w = maxOf(contentWidth, 1.0) + 1
        val k = when (textAlign) {
            "center" -> 0.5
            "right" -> 1.0
            else -> 0.0
        }
        val anchorX = at?.first ?: (x + width * k)
        val (vx, vy) = toView(anchorX, at?.second ?: y)
        val left = vx - w * k
        val top = vy
        if (existing) {
            // An existing text turns about its own center.
            val (px, py) = toView(x + width / 2, y + height / 2)
            return Box(left, top, w, h, px, py)
        }
        return Box(left, top, w, h, left + w / 2, top + h / 2)
    }
}
