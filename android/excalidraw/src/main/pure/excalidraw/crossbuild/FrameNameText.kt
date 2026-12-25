package excalidraw.crossbuild

import java.text.BreakIterator

/**
 * The text a frame's name label shows (`DrawPrimitive.FrameName`): CSS
 * `white-space: nowrap; overflow: hidden; text-overflow: ellipsis` in a box
 * [maxWidth] wide. [text] when it fits; otherwise the longest prefix of
 * whole grapheme clusters that fits with "…" appended; otherwise "…" alone
 * (which the caller clips to the box).
 *
 * [measure] is the advance of a string, in the units of [maxWidth]. Pure
 * Kotlin/JDK (no android.*), so the host JVM tests can run it.
 */
fun fitFrameName(text: String, maxWidth: Float, measure: (String) -> Float): String {
    if (text.isEmpty() || measure(text) <= maxWidth) return text
    val breaks = BreakIterator.getCharacterInstance()
    breaks.setText(text)
    // grapheme boundaries after the first cluster, excluding the full text
    val ends = ArrayList<Int>()
    var b = breaks.next()
    while (b != BreakIterator.DONE && b < text.length) {
        ends += b
        b = breaks.next()
    }
    // a prefix's width grows with its length: binary search the longest that fits
    var lo = 0
    var hi = ends.size
    while (lo < hi) {
        val mid = (lo + hi + 1) / 2
        if (measure(text.substring(0, ends[mid - 1]) + ELLIPSIS) <= maxWidth) lo = mid else hi = mid - 1
    }
    return if (lo == 0) ELLIPSIS else text.substring(0, ends[lo - 1]) + ELLIPSIS
}

/** What [fitFrameName] appends to a cut label. */
const val ELLIPSIS = "…"
