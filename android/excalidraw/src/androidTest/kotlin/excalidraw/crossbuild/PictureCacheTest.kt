package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.services.storage.TestStorage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.Bounds
import uniffi.excalidraw_crossbuild_ffi.DisplayList
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument

/**
 * [ExcalidrawCanvasRenderer.drawCached] gives the same pixels as
 * [ExcalidrawCanvasRenderer.draw], and a [DisplayListMirror] fed a session's
 * deltas holds what `displayList` returns.
 *
 * Scenes: every golden render scene (packed as assets by
 * :jvm-tests:renderReferences, when generated: frames, rotation, opacity,
 * arrow labels with clip-out, text, images, embeds) and one built here.
 * Each is drawn directly, then cached twice (the first cached draw draws
 * directly, the second replays pictures), then edited and drawn again, with
 * bitmaps required to be identical. Mismatches are written to
 * render-compare/cache-*.png.
 */
@RunWith(AndroidJUnit4::class)
class PictureCacheTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val assets = instrumentation.context.assets
    private val fonts = ExcalidrawFonts(instrumentation.targetContext.cacheDir)

    private fun element(id: String, type: String, x: Double, y: Double, w: Double, h: Double) = JSONObject()
        .put("id", id).put("type", type).put("x", x).put("y", y).put("width", w).put("height", h)
        .put("strokeColor", "#1e1e1e").put("backgroundColor", "#a5d8ff").put("fillStyle", "hachure")
        .put("strokeWidth", 2).put("roughness", 1).put("opacity", 100).put("seed", id.hashCode())

    /** A scene with rotation, opacity, text, a dashed stroke and a line drawn up and left. */
    private fun codedScene(): ByteArray {
        val els = JSONArray()
            .put(element("rect", "rectangle", 20.0, 20.0, 200.0, 120.0).put("angle", 0.4))
            .put(element("ellipse", "ellipse", 260.0, 40.0, 160.0, 100.0).put("opacity", 40).put("fillStyle", "solid"))
            .put(element("diamond", "diamond", 60.0, 200.0, 140.0, 140.0).put("strokeStyle", "dashed").put("fillStyle", "cross-hatch"))
            .put(
                element("text", "text", 260.0, 220.0, 160.0, 50.0).put("text", "Hello, picture\ncache ✓")
                    .put("originalText", "Hello, picture\ncache ✓").put("fontSize", 20).put("fontFamily", 5)
                    .put("textAlign", "center").put("verticalAlign", "top").put("lineHeight", 1.25).put("angle", -0.2),
            )
            .put(upLeftLine())
        return JSONObject().put("type", "excalidraw").put("version", 2).put("elements", els)
            .put("appState", JSONObject().put("viewBackgroundColor", "#fffce8")).toString().toByteArray()
    }

    /** A line from (500, 500) to (200, 200): its local coordinates are all ≤ 0. */
    private fun upLeftLine() = element("line", "line", 500.0, 500.0, 300.0, 300.0).put("roughness", 0)
        .put("points", JSONArray().put(JSONArray().put(0).put(0)).put(JSONArray().put(-300).put(-300)))

    private fun scenes(): List<Pair<String, ByteArray>> {
        val golden = assets.list("render/scenes").orEmpty().sorted().map { name ->
            name to assets.open("render/scenes/$name").use { it.readBytes() }
        }
        return golden + ("coded" to codedScene())
    }

    /** A bitmap of [doc]'s export size and placement, painted by [paint]. */
    private fun render(doc: ExcalidrawDocument, paint: (Canvas) -> Unit): Bitmap {
        val export = doc.exportCanvas(null)
        val bitmap = Bitmap.createBitmap(export.width.toInt(), export.height.toInt(), Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.scale(export.scale.toFloat(), export.scale.toFloat())
        canvas.translate(export.scrollX.toFloat(), export.scrollY.toFloat())
        paint(canvas)
        return bitmap
    }

    private fun assertSamePixels(what: String, expected: Bitmap, actual: Bitmap) {
        if (expected.sameAs(actual)) return
        val w = expected.width
        val h = expected.height
        val a = IntArray(w * h).also { expected.getPixels(it, 0, w, 0, 0, w, h) }
        val b = IntArray(w * h).also { actual.getPixels(it, 0, w, 0, 0, w, h) }
        val differing = a.indices.count { a[it] != b[it] }
        val name = what.replace(Regex("[^A-Za-z0-9.-]+"), "_")
        val storage = TestStorage()
        storage.openOutputFile("render-compare/cache-$name-direct.png").use { expected.compress(Bitmap.CompressFormat.PNG, 100, it) }
        storage.openOutputFile("render-compare/cache-$name-cached.png").use { actual.compress(Bitmap.CompressFormat.PNG, 100, it) }
        fail("$what: cached drawing differs from direct drawing in $differing of ${w * h} pixels")
    }

    /** [list] without element ids, which placeholder labels draw anew on every build. */
    private fun withoutIds(list: DisplayList) = list.copy(items = list.items.map { it.copy(elementId = "") })

    @Test
    fun cachedDrawingMatchesDirectDrawing() {
        val scenes = scenes()
        var replayed = 0
        for ((name, bytes) in scenes) {
            val doc = ExcalidrawDocument.open(bytes)
            try {
                val renderer = ExcalidrawCanvasRenderer(fonts, SceneImages.fromDocument(doc))
                val session = doc.displayListSession(false)
                val mirror = DisplayListMirror()
                val first = session.update()
                assertTrue("$name: the first update is a reset", first.reset)
                mirror.apply(first)
                assertTrue(mirror.wasReset)
                assertEquals("$name: the mirror's list", withoutIds(doc.displayList(false)), withoutIds(mirror.list))
                assertEquals(first.order, mirror.keys)

                val direct = render(doc) { renderer.draw(it, mirror.list) }
                assertSamePixels("$name first cached draw", direct, render(doc) { renderer.drawCached(it, mirror.list) })
                assertEquals("$name: nothing is recorded on first sight", 0, renderer.cachedPictures)
                assertSamePixels("$name replayed", direct, render(doc) { renderer.drawCached(it, mirror.list) })
                val recordable = mirror.list.items.count { i -> i.opacity > 0 && i.primitives.none { it is DrawPrimitive.Image || it is DrawPrimitive.FrameName } }
                assertEquals("$name: items recorded on second sight (images never)", recordable, renderer.cachedPictures)
                replayed += renderer.cachedPictures

                // an edit: only what changed is sent, and the rest is replayed
                val id = doc.elementIds().first()
                doc.moveElements(listOf(id), 7.0, 3.0)
                val delta = session.update()
                assertFalse(delta.reset)
                mirror.apply(delta)
                assertEquals(delta.changed.map { it.key }.toSet(), mirror.changedKeys)
                val fresh = doc.displayList(false)
                assertEquals("$name: the mirror after an edit", withoutIds(fresh), withoutIds(mirror.list))
                val directAfter = render(doc) { renderer.draw(it, fresh) }
                assertSamePixels("$name after an edit", directAfter, render(doc) { renderer.drawCached(it, mirror.list) })
                assertSamePixels("$name after an edit, replayed", directAfter, render(doc) { renderer.drawCached(it, mirror.list) })
                session.destroy()
            } finally {
                doc.destroy()
            }
        }
        assertTrue("pictures were replayed", replayed > 0)
    }

    /**
     * A picture's cull rectangle starts at (0, 0); content only at negative
     * local coordinates must still be played back (see
     * ExcalidrawCanvasRenderer.record).
     */
    @Test
    fun picturesAreNotCulledAtNegativeLocalCoordinates() {
        val scene = JSONObject().put("type", "excalidraw").put("version", 2)
            .put("elements", JSONArray().put(upLeftLine())).toString().toByteArray()
        val doc = ExcalidrawDocument.open(scene)
        try {
            val renderer = ExcalidrawCanvasRenderer(fonts)
            val mirror = DisplayListMirror()
            mirror.apply(doc.displayListSession(false).update())
            assertTrue(
                "the line's primitives are at negative coordinates",
                ExcalidrawCanvasRenderer.localBounds(mirror.list.items.single()).right <= 1f,
            )
            // the scene from (250, 250) to (450, 450): local -250 to -50
            fun draw(paint: (Canvas) -> Unit) = Bitmap.createBitmap(200, 200, Bitmap.Config.ARGB_8888).also {
                val c = Canvas(it)
                c.translate(-250f, -250f)
                paint(c)
            }
            val direct = draw { renderer.draw(it, mirror.list) }
            assertSamePixels("negative first", direct, draw { renderer.drawCached(it, mirror.list) })
            assertSamePixels("negative replayed", direct, draw { renderer.drawCached(it, mirror.list) })
            assertEquals(1, renderer.cachedPictures)
            val px = IntArray(200 * 200).also { direct.getPixels(it, 0, 200, 0, 0, 200, 200) }
            assertTrue("the line is drawn", px.any { it != Color.WHITE })
        } finally {
            doc.destroy()
        }
    }

    /** The mirror follows the viewport: items leave and come back, as `displayList(dark, viewport)`. */
    @Test
    fun mirrorFollowsTheViewport() {
        val doc = ExcalidrawDocument.open(codedScene())
        try {
            val session = doc.displayListSession(false)
            val mirror = DisplayListMirror()
            val views = listOf(null, Bounds(0.0, 0.0, 240.0, 160.0), Bounds(240.0, 0.0, 600.0, 600.0), null)
            for (vp in views) {
                mirror.update(session, vp)
                assertEquals("viewport $vp", doc.displayList(false, vp), mirror.list)
            }
            val all = mirror.list.items.size
            session.reset()
            mirror.clear()
            assertEquals(0, mirror.list.items.size)
            mirror.update(session)
            assertTrue(mirror.wasReset)
            assertEquals(all, mirror.changedKeys.size)
            // a delta out of step: a key the mirror has no item for
            val other = DisplayListMirror()
            doc.moveElements(listOf("rect"), 1.0, 1.0)
            val partial = session.update()
            assertTrue(partial.changed.size < partial.order.size)
            try {
                other.apply(partial)
                fail("applying a non-reset delta to an empty mirror must throw")
            } catch (expected: IllegalStateException) {
            }
            session.destroy()
        } finally {
            doc.destroy()
        }
    }
}
