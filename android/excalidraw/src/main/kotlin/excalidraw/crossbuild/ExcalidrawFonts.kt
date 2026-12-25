package excalidraw.crossbuild

import android.graphics.Paint
import android.graphics.Typeface
import uniffi.excalidraw_crossbuild_ffi.FontFile
import uniffi.excalidraw_crossbuild_ffi.bundledFonts
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/**
 * Typefaces for display-list text, built from [bundledFonts] (the same files
 * the core measured the text with), chosen per character the way a browser
 * applies `@font-face` `unicode-range`: for each character, the first face of
 * the first family in the CSS family list whose range includes it and that
 * has a glyph for it. `sans-serif` and `Helvetica` stand for Liberation Sans
 * and `monospace` for Cascadia, as in the bundled measurer. Characters no
 * bundled face covers (emoji, scripts without a bundled font) use the system
 * fallback.
 *
 * The font files are written once to [cacheDir] (Typeface needs a file
 * before API 29).
 */
class ExcalidrawFonts(
    private val cacheDir: File,
    fonts: List<FontFile> = bundledFonts(),
) {
    /** One `@font-face`: its family, ranges and lazily created typeface. */
    inner class Face(val file: FontFile) {
        private val ranges = file.unicodeRanges.map { it.start.toInt()..it.end.toInt() }
        val typeface: Typeface by lazy {
            val dir = File(cacheDir, "excalidraw-crossbuild-fonts").apply { mkdirs() }
            val f = File(dir, "${file.name}.ttf")
            if (!f.exists() || f.length() != file.data.size.toLong()) {
                val tmp = File(dir, "${file.name}.tmp")
                tmp.writeBytes(file.data)
                tmp.renameTo(f)
            }
            Typeface.createFromFile(f)
        }
        private val glyphPaint by lazy { Paint().apply { typeface = this@Face.typeface } }
        private val glyphCache = ConcurrentHashMap<Int, Boolean>()

        fun inRange(cp: Int) = ranges.isEmpty() || ranges.any { cp in it }

        fun hasGlyph(cp: Int): Boolean = glyphCache.getOrPut(cp) {
            synchronized(glyphPaint) { glyphPaint.hasGlyph(String(Character.toChars(cp))) }
        }
    }

    private val byFamily: Map<String, List<Face>> =
        fonts.groupBy { it.family.lowercase() }.mapValues { (_, files) -> files.map { Face(it) } }

    private val chains = ConcurrentHashMap<String, List<Face>>()

    /** The faces to try, in order, for a CSS `font-family` list. */
    fun faces(fontFamily: String): List<Face> = chains.getOrPut(fontFamily) {
        fontFamily.split(',').map { it.trim().trim('"', '\'').lowercase() }.flatMap { name ->
            when (name) {
                "sans-serif", "helvetica", "arial" -> byFamily["liberation sans"].orEmpty()
                "monospace" -> byFamily["cascadia"].orEmpty()
                else -> byFamily[name].orEmpty()
            }
        }.distinct()
    }

    /** A run of text drawn with one typeface (`null`: system fallback). */
    class Run(val text: String, val typeface: Typeface?)

    /** Splits [text] into runs by the face each character is drawn with. */
    fun runs(text: String, fontFamily: String): List<Run> {
        val chain = faces(fontFamily)
        val out = ArrayList<Run>(1)
        var start = 0
        var current: Face? = null
        var i = 0
        var first = true
        while (i < text.length) {
            val cp = text.codePointAt(i)
            val face = pick(chain, cp, current)
            if (!first && face !== current) {
                out += Run(text.substring(start, i), current?.typeface)
                start = i
            }
            current = face
            first = false
            i += Character.charCount(cp)
        }
        if (text.isNotEmpty()) out += Run(text.substring(start), current?.typeface)
        return out
    }

    private fun pick(chain: List<Face>, cp: Int, current: Face?): Face? {
        // Combining marks and joiners stay with the preceding run, as
        // browsers keep a cluster in one font where they can.
        val type = Character.getType(cp)
        if (current != null && (type == Character.NON_SPACING_MARK.toInt() ||
                type == Character.ENCLOSING_MARK.toInt() || cp == 0x200D || cp in 0xFE00..0xFE0F)
        ) return current
        return chain.firstOrNull { it.inRange(cp) && it.hasGlyph(cp) }
    }
}
