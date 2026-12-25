package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.fitFrameName
import org.junit.Assert.assertEquals
import org.junit.Test

/** The frame-name label's ellipsis cut (`fitFrameName`, the renderer's helper). */
class FrameNameTextTest {
    // every UTF-16 unit 10 wide, as upstream's test measurer
    private val measure: (String) -> Float = { it.length * 10f }

    @Test
    fun fitsUnchanged() {
        assertEquals("Frame", fitFrameName("Frame", 50f, measure))
        assertEquals("", fitFrameName("", 0f, measure))
    }

    @Test
    fun longestPrefixWithEllipsis() {
        // "Fra…" = 40 fits in 45; "Fram…" = 50 doesn't
        assertEquals("Fra…", fitFrameName("Frame name", 45f, measure))
        assertEquals("Frame name"[0] + "…", fitFrameName("Frame name", 20f, measure))
    }

    @Test
    fun onlyEllipsisWhenNothingFits() {
        assertEquals("…", fitFrameName("Frame", 15f, measure))
        assertEquals("…", fitFrameName("Frame", 0f, measure))
    }

    @Test
    fun cutsWholeGraphemes() {
        // "é" as e + combining acute, and a surrogate pair: never split
        val text = "e\u0301\uD83D\uDE00xyz"
        assertEquals("e\u0301…", fitFrameName(text, 35f, measure))
        assertEquals("…", fitFrameName(text, 25f, measure))
        assertEquals("e\u0301\uD83D\uDE00…", fitFrameName(text, 55f, measure))
    }
}
