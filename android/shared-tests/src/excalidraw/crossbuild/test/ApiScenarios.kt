package excalidraw.crossbuild.test

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.double
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import uniffi.excalidraw_crossbuild_ffi.ArrowBindMode
import uniffi.excalidraw_crossbuild_ffi.ArrowEnd
import uniffi.excalidraw_crossbuild_ffi.Bounds
import uniffi.excalidraw_crossbuild_ffi.DoubleTapOutcome
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawException
import uniffi.excalidraw_crossbuild_ffi.GridSettings
import uniffi.excalidraw_crossbuild_ffi.HistoryListener
import uniffi.excalidraw_crossbuild_ffi.ImageInsert
import uniffi.excalidraw_crossbuild_ffi.PathCommand
import uniffi.excalidraw_crossbuild_ffi.PointerAction
import uniffi.excalidraw_crossbuild_ffi.PointerKind
import uniffi.excalidraw_crossbuild_ffi.PointerModifiers
import uniffi.excalidraw_crossbuild_ffi.TextAnchor
import uniffi.excalidraw_crossbuild_ffi.TextMeasurer
import uniffi.excalidraw_crossbuild_ffi.Tool
import uniffi.excalidraw_crossbuild_ffi.TransformModifiers
import uniffi.excalidraw_crossbuild_ffi.UndoCapture
import uniffi.excalidraw_crossbuild_ffi.ZOrder
import uniffi.excalidraw_crossbuild_ffi.bundledFonts
import uniffi.excalidraw_crossbuild_ffi.fontLicenses
import uniffi.excalidraw_crossbuild_ffi.pathToSvg

/** Upstream test-mode metrics, implemented in Kotlin: 10px per UTF-16 code unit. */
class Mono : TextMeasurer {
    val calls = AtomicInteger()
    override fun lineWidth(text: String, font: String): Double {
        calls.incrementAndGet()
        return text.length * 10.0
    }
}

/**
 * Every scenario of crates/excalidraw-crossbuild-ffi/tests/api.rs, driven through the
 * generated Kotlin bindings, plus checks of what is specific to the foreign
 * side (exceptions, defaults, sealed classes, callbacks, threads). Runs on the
 * host JVM (jvm-tests) and on a device (excalidraw androidTest).
 */
abstract class ApiScenarios {
    /** A file under crates/excalidraw-crossbuild-core/tests/data, e.g. "embed/smiley.png". */
    abstract fun data(path: String): ByteArray

    /** Names of the files in a directory of crates/excalidraw-crossbuild-core/tests/data. */
    abstract fun dataDir(path: String): List<String>

    private fun fixture(name: String) = data("embed/$name")

    protected fun json(s: String): JsonElement = Json.parseToJsonElement(s)

    protected fun el(doc: ExcalidrawDocument, id: String): JsonObject =
        json(doc.elementJson(id) ?: error("no element $id")).jsonObject

    private fun JsonObject.num(key: String): Double = getValue(key).jsonPrimitive.double

    @Test
    fun openPngEditMoveSaveReopen() {
        val doc = ExcalidrawDocument.open(fixture("smiley_embedded_v2.png"), Mono())
        val ids = doc.elementIds()
        assertEquals(1, ids.size)
        val id = ids[0]

        val before = el(doc, id)
        assertTrue(doc.updateElement(id, """{"strokeColor": "#e03131"}"""))
        // same value again: no change, no version bump
        assertFalse(doc.updateElement(id, """{"strokeColor": "#e03131"}"""))
        doc.moveElements(listOf(id), 10.0, 5.0)

        val after = el(doc, id)
        assertEquals(before.num("x") + 10.0, after.num("x"), 0.0)
        assertEquals(
            before.getValue("version").jsonPrimitive.long + 2,
            after.getValue("version").jsonPrimitive.long,
        )

        val saved = doc.toJson(false)
        val reopened = ExcalidrawDocument.open(saved.toByteArray(), Mono())
        assertEquals(doc.elementJson(id), reopened.elementJson(id))
    }

    @Test
    fun reconcileTakesNewerRemoteVersion() {
        val doc = ExcalidrawDocument.open(fixture("smiley_embedded_v2.png"), Mono())
        val id = doc.elementIds()[0]
        val remote = el(doc, id).toMutableMap()
        remote["version"] = JsonPrimitive(remote.getValue("version").jsonPrimitive.long + 5)
        remote["x"] = JsonPrimitive(999)
        doc.reconcile(JsonArray(listOf(JsonObject(remote))).toString())
        assertEquals(999.0, el(doc, id).num("x"), 0.0)
    }

    @Test
    fun rejectsNonExcalidrawInput() {
        try {
            ExcalidrawDocument.open(fixture("smiley.png"), Mono())
            fail("a plain PNG opened")
        } catch (e: ExcalidrawException.InvalidFile) {
            assertTrue(e.message, e.message!!.isNotEmpty())
        }
        try {
            ExcalidrawDocument.open("""{"type":"other"}""".toByteArray(), Mono())
            fail("a non-Excalidraw JSON opened")
        } catch (e: ExcalidrawException) {
            // sealed class: the subtype tells what went wrong
            assertTrue(e is ExcalidrawException.InvalidFile)
        }
    }

    @Test
    fun createGroupReorderCopyPasteDelete() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        val b = doc.createElement("ellipse", """{"x":200,"y":0,"width":80,"height":80}""")
        assertEquals(listOf(a, b), doc.elementIds())

        val group = doc.group(listOf(a, b))
        assertNotNull("grouped", group)
        assertEquals(JsonArray(listOf(JsonPrimitive(group))), el(doc, a)["groupIds"])

        doc.ungroup(listOf(a))
        doc.reorder(listOf(a), ZOrder.BRING_TO_FRONT)
        assertEquals(listOf(b, a), doc.elementIds())

        val clip = doc.copy(listOf(a))
        val pasted = doc.paste(clip, 500.0, 500.0)
        assertEquals(1, pasted.size)
        assertNotEquals(a, pasted[0])

        assertEquals(listOf(b), doc.deleteElements(listOf(b)))
        val saved = json(doc.toJson(false)).jsonObject
        assertEquals(2, saved.getValue("elements").jsonArray.size)

        // indices stay strictly increasing in z-order
        val idx = json(doc.elementsJson(true)).jsonArray.map {
            it.jsonObject.getValue("index").jsonPrimitive.content
        }
        assertTrue(idx.toString(), idx.zipWithNext().all { (x, y) -> x < y })
    }

    @Test
    fun tapDragBoxSelectAndHandles() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val none = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
        fun tap(x: Double, y: Double, mods: PointerModifiers = none): List<String> {
            doc.pointerDown(x, y, PointerKind.TOUCH, mods)
            return doc.pointerUp(x, y, mods).selection.elementIds
        }
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}""")
        val b = doc.createElement("rectangle", """{"x":200,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}""")
        assertEquals(listOf(b), doc.selection().elementIds)

        assertEquals(listOf(a), tap(50.0, 50.0))
        assertEquals(listOf(a, b), tap(250.0, 50.0, none.copy(shift = true)))
        assertEquals(emptyList<String>(), tap(500.0, 500.0))
        assertEquals(a, doc.elementAt(50.0, 50.0))

        // drag
        doc.pointerDown(50.0, 50.0, PointerKind.TOUCH, none)
        assertEquals(PointerAction.Drag, doc.pointerMove(80.0, 50.0, none))
        doc.pointerUp(80.0, 50.0, none)
        assertEquals(30.0, el(doc, a).num("x"), 0.0)

        // box select both
        doc.pointerDown(-50.0, -50.0, PointerKind.TOUCH, none)
        doc.pointerMove(0.0, 0.0, none)
        assertEquals(PointerAction.BoxSelect, doc.pointerMove(350.0, 150.0, none))
        assertNotNull(doc.selectionBox())
        assertEquals(listOf(a, b), doc.pointerUp(350.0, 150.0, none).selection.elementIds)

        // actions default to the selection and select their result
        val group = doc.group()
        assertEquals(listOf(group), doc.selection().groupIds)
        val copies = doc.duplicateElements()
        assertEquals(copies.toSet(), doc.selection().elementIds.toSet())
        doc.deleteElements()
        assertTrue(doc.selection().elementIds.isEmpty())
        assertTrue(doc.undo())
        assertEquals(copies.toSet(), doc.selection().elementIds.toSet())

        // a touch on a handle resizes
        doc.select(listOf(a), deep = true) // inside its group
        assertEquals(listOf(a), doc.selection().elementIds)
        val se = doc.selectionOverlay(PointerKind.TOUCH).handles.first { it.handle == "se" }
        val (hx, hy) = se.x + se.width / 2 to se.y + se.height / 2
        assertEquals(PointerAction.Transform("se"), doc.pointerDown(hx, hy, PointerKind.TOUCH, none))
        doc.pointerMove(hx + 40.0, hy, none)
        doc.pointerUp(hx + 40.0, hy, none)
        assertEquals(140.0, el(doc, a).num("width"), 0.0)
    }

    @Test
    fun drawingWithTools() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val none = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
        doc.setCurrentItem("""{"currentItemStrokeColor":"#e03131","currentItemRoundness":"sharp"}""")

        // a rectangle dragged out is selected, and the tool reverts
        doc.setActiveTool(Tool.RECTANGLE, false)
        val down = doc.pointerDown(100.0, 100.0, PointerKind.TOUCH, none)
        val id = (down as PointerAction.Draw).elementId!!
        doc.pointerMove(150.0, 120.0, none)
        doc.pointerMove(200.0, 160.0, none)
        val up = doc.pointerUp(200.0, 160.0, none)
        assertEquals(listOf(id), up.selection.elementIds)
        assertEquals(Tool.SELECTION, up.activeTool.tool)
        val r = el(doc, id)
        assertEquals(100.0, r.num("width"), 0.0)
        assertEquals(60.0, r.num("height"), 0.0)
        assertEquals("#e03131", r.getValue("strokeColor").jsonPrimitive.content)
        assertTrue(doc.undo())
        assertTrue(json(doc.elementsJson(false)).jsonArray.isEmpty())

        // a freedraw stroke keeps the tool and selects nothing
        doc.setActiveTool(Tool.FREEDRAW, false)
        doc.pointerDown(0.0, 0.0, PointerKind.PEN, none, 0.3)
        doc.pointerMove(10.0, 5.0, none, 0.6)
        doc.pointerMove(20.0, 15.0, none, 0.8)
        val stroke = doc.pointerUp(20.0, 15.0, none)
        assertTrue(stroke.selection.elementIds.isEmpty())
        assertEquals(Tool.FREEDRAW, stroke.activeTool.tool)
        assertTrue(doc.penMode())
        val freedraw = json(doc.elementsJson(false)).jsonArray.single().jsonObject
        assertEquals(4, freedraw.getValue("points").jsonArray.size)
        assertEquals(
            listOf(0.3, 0.6, 0.8, 0.0),
            freedraw.getValue("pressures").jsonArray.map { it.jsonPrimitive.double },
        )

        // a sticky note asks the app to edit its label
        doc.setActiveTool(Tool.STICKY_NOTE, false)
        doc.pointerDown(300.0, 300.0, PointerKind.PEN, none)
        val note = doc.pointerUp(300.0, 300.0, none).editTextInContainer
        assertNotNull(note)
        assertEquals(250.0, el(doc, note!!).num("width"), 0.0)

        // an arrow drawn out of the note binds to it, unless Ctrl is held
        assertTrue(doc.bindingPreference())
        for (mods in listOf(none, none.copy(ctrlOrCmd = true))) {
            doc.setActiveTool(Tool.ARROW, false)
            doc.pointerDown(400.0, 400.0, PointerKind.MOUSE, mods)
            doc.pointerMove(700.0, 400.0, mods)
            val arrow = el(doc, doc.pointerUp(700.0, 400.0, mods).selection.elementIds.single())
            val start = arrow.getValue("startBinding")
            if (mods.ctrlOrCmd) {
                assertEquals(JsonNull, start)
            } else {
                assertEquals(note, start.jsonObject.getValue("elementId").jsonPrimitive.content)
            }
            assertEquals(JsonNull, arrow.getValue("endBinding"))
        }
        assertNull(doc.suggestedBinding())
    }

    @Test
    fun lineEditorMovesSelectsAndDeletesPoints() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val none = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
        fun click(x: Double, y: Double, mods: PointerModifiers = none): List<String> {
            doc.pointerDown(x, y, PointerKind.MOUSE, mods)
            return doc.pointerUp(x, y, mods).selection.elementIds
        }
        fun points(id: String) = el(doc, id).getValue("points").jsonArray.size
        val line = doc.createElement("line", """{"x":100,"y":100,"points":[[0,0],[100,0],[200,50]]}""")
        click(900.0, 900.0)
        doc.clearHistory()
        assertNull(doc.lineEditor())

        // a click gives the line point handles; dragging an end moves it
        assertEquals(listOf(line), click(150.0, 100.0))
        assertEquals(3, doc.lineEditorHandles()!!.handles.size)
        doc.pointerDown(300.0, 150.0, PointerKind.MOUSE, none)
        assertEquals(PointerAction.EditPoints, doc.pointerMove(320.0, 170.0, none))
        doc.pointerUp(320.0, 170.0, none)
        val end = el(doc, line).getValue("points").jsonArray[2].jsonArray.map { it.jsonPrimitive.double }
        assertEquals(listOf(220.0, 70.0), end)

        // Enter opens the editor, a click selects a point, delete removes it
        assertTrue(doc.enterLineEditor())
        assertTrue(doc.lineEditor()!!.isEditing)
        click(200.0, 100.0)
        assertEquals(listOf(1u), doc.lineEditor()!!.selectedPointsIndices)
        assertEquals(emptyList<String>(), doc.deleteElements(null))
        assertEquals(2, points(line))
        assertTrue(doc.undo())
        assertEquals(3, points(line))

        // Escape closes it; the line stays selected
        assertTrue(doc.exitLineEditor())
        assertFalse(doc.lineEditor()!!.isEditing)
        assertEquals(listOf(line), doc.selection().elementIds)
    }

    /** The listener is called after the document is unlocked: it can call back in. */
    private class Recorder(val doc: ExcalidrawDocument) : HistoryListener {
        val events = CopyOnWriteArrayList<Pair<Boolean, Boolean>>()
        override fun onHistoryChanged(canUndo: Boolean, canRedo: Boolean) {
            assertEquals(canUndo, doc.canUndo())
            assertEquals(canRedo, doc.canRedo())
            events += canUndo to canRedo
        }
    }

    @Test
    fun undoRedoEditsAndGestures() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val recorder = Recorder(doc)
        doc.setHistoryListener(recorder)
        assertFalse(doc.canUndo() || doc.canRedo())

        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        assertEquals(true to false, recorder.events.last())

        // a drag is one undo step: the drop captures the moves
        repeat(3) { doc.moveElements(listOf(a), 10.0, 0.0) }
        doc.dropElements(listOf(a), 80.0, 25.0)
        // so is a resize
        doc.beginTransform(listOf(a))
        for (x in listOf(150.0, 160.0, 170.0)) {
            doc.updateTransform("e", x, 25.0, TransformModifiers(false, false, false))
        }
        doc.endTransform()
        val resized = el(doc, a).num("width")
        doc.setProperty(listOf(a), "changeStrokeColor", """{"color":"#e03131"}""")

        assertTrue(doc.undo())
        assertEquals("#1e1e1e", el(doc, a).getValue("strokeColor").jsonPrimitive.content)
        assertEquals(resized, el(doc, a).num("width"), 0.0)
        assertTrue(doc.undo())
        assertEquals(100.0, el(doc, a).num("width"), 0.0)
        assertEquals(30.0, el(doc, a).num("x"), 0.0)
        assertTrue(doc.undo())
        assertEquals(0.0, el(doc, a).num("x"), 0.0)
        assertTrue(doc.undo())
        assertEquals(JsonPrimitive(true), el(doc, a)["isDeleted"])
        assertFalse(doc.canUndo())
        assertFalse(doc.undo())
        assertEquals(false to true, recorder.events.last())

        assertTrue(doc.redo())
        assertTrue(doc.redo())
        assertEquals(30.0, el(doc, a).num("x"), 0.0)

        // a new change clears the redo stack; updateElement defaults to EVENTUALLY
        doc.updateElement(a, """{"y":40}""", UndoCapture.IMMEDIATELY)
        assertFalse(doc.canRedo())
        doc.clearHistory()
        assertEquals(false to false, recorder.events.last())
    }

    @Test
    fun backgroundColorIsUndoable() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        fun background() = json(doc.toJson(false)).jsonObject.getValue("appState").jsonObject
            .getValue("viewBackgroundColor").jsonPrimitive.content
        doc.setViewBackgroundColor("#ffc9c9")
        assertEquals("#ffc9c9", background())
        assertTrue(doc.undo())
        assertEquals("#ffffff", background())
        assertTrue(doc.redo())
        assertEquals("#ffc9c9", background())
    }

    @Test
    fun remoteChangesAreNotUndone() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        doc.setProperty(listOf(a), "changeBackgroundColor", """{"color":"#ffc9c9"}""")
        val remote = JsonObject(el(doc, a) + mapOf(
            "version" to JsonPrimitive(el(doc, a).getValue("version").jsonPrimitive.long + 1),
            "y" to JsonPrimitive(300),
        ))
        doc.reconcile(JsonArray(listOf(remote)).toString())
        assertTrue(doc.undo())
        assertEquals("transparent", el(doc, a).getValue("backgroundColor").jsonPrimitive.content)
        assertEquals(300.0, el(doc, a).num("y"), 0.0)
    }

    @Test
    fun incrementsForSync() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        assertEquals("[]", doc.takeIncrements())
        doc.enableIncrements(true)
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        doc.moveElements(listOf(a), 5.0, 0.0)
        val types = json(doc.takeIncrements()).jsonArray.map {
            it.jsonObject.getValue("type").jsonPrimitive.content
        }
        assertEquals(listOf("durable", "ephemeral"), types)
        assertEquals("[]", doc.takeIncrements())
    }

    @Test
    fun labelStyleResizeAndBoundArrow() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val rect = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":60}""")
        val text = doc.createElement("text", """{"x":0,"y":0,"text":"hi"}""")
        assertTrue(doc.bindText(rect, text))
        assertEquals(JsonPrimitive(rect), el(doc, text)["containerId"])

        // A long label wraps inside the 100px box and grows it vertically.
        doc.setText(text, "a fairly long label that must wrap")
        assertTrue(el(doc, text).getValue("text").jsonPrimitive.content.contains('\n'))
        assertTrue(el(doc, rect).num("height") > 60.0)

        // Style change applies to the container and its label.
        val changed = doc.setProperty(listOf(rect), "changeStrokeColor", """{"color":"#e03131"}""")
        assertTrue(changed.toString(), changed.contains(rect) && changed.contains(text))

        // Resize gesture from the south-east handle.
        doc.beginTransform(listOf(rect))
        val h = el(doc, rect).num("height")
        doc.updateTransform("se", 300.0, h, TransformModifiers(false, false, false))
        doc.endTransform()
        assertEquals(300.0, el(doc, rect).num("width"), 0.0)

        // Arrow bound to the rectangle follows it when the rectangle moves.
        val arrow = doc.createElement("arrow", """{"x":400,"y":200,"points":[[0,0],[-50,-100]]}""")
        assertTrue(doc.bindArrow(arrow, ArrowEnd.END, rect, ArrowBindMode.ORBIT, 150.0, 30.0))
        assertEquals(
            JsonPrimitive(rect),
            el(doc, arrow).getValue("endBinding").jsonObject["elementId"],
        )
        val before = el(doc, arrow)["points"]
        doc.moveElements(listOf(rect), 0.0, 50.0)
        assertNotEquals("bound arrow end should follow its target", before, el(doc, arrow)["points"])
    }

    @Test
    fun droppingIntoAFrameAndOutAgain() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val frame = doc.createElement("frame", """{"x":0,"y":0,"width":400,"height":300}""")
        val rect = doc.createElement("rectangle", """{"x":500,"y":50,"width":50,"height":50}""")
        assertEquals(JsonNull, el(doc, rect)["frameId"])

        doc.moveElements(listOf(rect), -400.0, 0.0)
        assertEquals(frame, doc.dropElements(listOf(rect), 125.0, 75.0))
        assertEquals(JsonPrimitive(frame), el(doc, rect)["frameId"])

        doc.moveElements(listOf(rect), 600.0, 0.0)
        assertNull(doc.dropElements(listOf(rect), 725.0, 75.0))
        assertEquals(JsonNull, el(doc, rect)["frameId"])
    }

    @Test
    fun elbowArrowIsRoutedOnUpdate() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val arrow = doc.createElement(
            "arrow",
            """{"x":0,"y":0,"elbowed":true,"points":[[0,0],[100,100]]}""",
        )
        doc.updateElement(arrow, """{"points":[[0,0],[200,100]]}""")
        val points = el(doc, arrow).getValue("points").jsonArray
        assertTrue("routed into orthogonal segments: $points", points.size > 2)
        points.zipWithNext().forEach { (a, b) ->
            val (ax, ay) = a.jsonArray.map { it.jsonPrimitive.double }
            val (bx, by) = b.jsonArray.map { it.jsonPrimitive.double }
            assertTrue("segment not orthogonal: $a -> $b", ax == bx || ay == by)
        }
    }

    @Test
    fun obsidianMarkdownRoundTripAndEdit() {
        val original = String(data("obsidian/anasberka-mainmap.md"))
        val doc = ExcalidrawDocument.open(original.toByteArray(), Mono())
        assertTrue(doc.isObsidian())
        assertEquals(original, doc.toObsidianMarkdown(null))

        val id = doc.elementIds()[0]
        doc.moveElements(listOf(id), 10.0, 0.0)
        val edited = doc.toObsidianMarkdown(null)
        assertNotEquals(original, edited)
        val reopened = ExcalidrawDocument.open(edited.toByteArray(), Mono())
        assertEquals(el(doc, id)["x"], el(reopened, id)["x"])

        val fresh = ExcalidrawDocument.newEmpty(Mono())
        assertFalse(fresh.isObsidian())
        val md = fresh.toObsidianMarkdown(true)
        assertTrue(md.contains("```compressed-json"))
        assertTrue(ExcalidrawDocument.open(md.toByteArray(), Mono()).isObsidian())
    }

    @Test
    fun bundledFontsMeasureTextByDefault() {
        // default arguments: no measurer means the bundled fonts
        val doc = ExcalidrawDocument.newEmpty()
        val id = doc.createElement("text", """{"x":0,"y":0,"text":""}""")
        doc.setText(id, "Hello")
        val width = el(doc, id).num("width")
        // real Excalifont advances, not the 10px-per-character test metrics
        assertTrue("width $width", width > 0.0 && width != 50.0)

        // `i` is narrower than `W` in a real font
        doc.setText(id, "iiiii")
        val narrow = el(doc, id).num("width")
        doc.setText(id, "WWWWW")
        val wide = el(doc, id).num("width")
        assertTrue("$narrow < $wide", narrow < wide)
    }

    /** A rectangle labelled "hello", then an ellipse rotated by 0.5 rad. */
    private fun labelledRectAndRotatedEllipse(): List<Any> {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val rect = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":60}""")
        val text = doc.createElement("text", """{"x":0,"y":0,"text":"hello"}""")
        assertTrue(doc.bindText(rect, text))
        val ellipse = doc.createElement("ellipse", """{"x":200,"y":0,"width":80,"height":40}""")
        assertTrue(doc.updateElement(ellipse, """{"angle":0.5}"""))
        return listOf(doc, rect, text, ellipse)
    }

    @Test
    fun displayListItemsInPaintOrder() {
        val (d, rect, text, ellipse) = labelledRectAndRotatedEllipse()
        val doc = d as ExcalidrawDocument
        val list = doc.displayList(false)
        assertEquals("#ffffff", list.backgroundColor)
        assertEquals(listOf(rect, text, ellipse), list.items.map { it.elementId })

        // the rectangle: rough paths in local coordinates, unrotated
        val r = list.items[0]
        assertEquals(Triple(0.0, 0.0, 0.0), Triple(r.transform.x, r.transform.y, r.transform.angle))
        assertTrue(r.primitives.isNotEmpty())
        for (p in r.primitives) {
            val path = p as? DrawPrimitive.Path ?: error("expected a path, got $p")
            assertTrue(path.commands[0] is PathCommand.MoveTo)
            assertTrue(path.commands.size > 1)
        }

        // the label: one centered line of text
        val t = list.items[1].primitives.single() as DrawPrimitive.Text
        assertEquals("hello", t.text)
        assertEquals(TextAnchor.MIDDLE, t.anchor)

        // the ellipse: rotated about its center
        val e = list.items[2]
        assertEquals(0.5, e.transform.angle, 0.0)
        assertEquals(200.0 to 0.0, e.transform.x to e.transform.y)
        assertEquals(40.0 to 20.0, e.transform.cx to e.transform.cy)
        assertTrue((e.primitives[0] as DrawPrimitive.Path).commands.isNotEmpty())

        // dark mode filters the background
        assertNotEquals("#ffffff", doc.displayList(true).backgroundColor)
    }

    /** A viewport lists only what it shows; a label goes with its box. */
    @Test
    fun displayListCulledToTheViewport() {
        val (d, rect, text, ellipse) = labelledRectAndRotatedEllipse()
        val doc = d as ExcalidrawDocument
        val whole = doc.displayList(false)
        val left = doc.displayList(false, Bounds(-10.0, -10.0, 150.0, 100.0))
        assertEquals(listOf(rect, text), left.items.map { it.elementId })
        assertEquals(whole.items.take(2), left.items)
        val right = doc.displayList(false, Bounds(180.0, -10.0, 400.0, 100.0))
        assertEquals(listOf(ellipse), right.items.map { it.elementId })
        assertTrue(doc.displayList(false, Bounds(1000.0, 1000.0, 1100.0, 1100.0)).items.isEmpty())
        // a moved element follows the viewport
        doc.moveElements(listOf(ellipse as String), -150.0, 0.0)
        assertEquals(listOf(rect, text, ellipse), doc.displayList(false, Bounds(-10.0, -10.0, 150.0, 100.0)).items.map { it.elementId })
    }

    @Test
    fun pathToSvgFormatsCommands() {
        val d = pathToSvg(
            listOf(
                PathCommand.MoveTo(0.0, 1.5),
                PathCommand.LineTo(10.0, 0.0),
                PathCommand.CubicTo(1.0, 2.0, 3.0, 4.0, 5.0, 6.0),
                PathCommand.QuadTo(1.0, 2.0, 3.0, 4.0),
                PathCommand.Close,
            ),
        )
        assertEquals("M0 1.5 L10 0 C1 2, 3 4, 5 6 Q1 2, 3 4 Z", d)
    }

    @Test
    fun exportSvgDrawsTheElements() {
        val (d, rect, _, _) = labelledRectAndRotatedEllipse()
        val doc = d as ExcalidrawDocument
        val svg = doc.exportSvg()
        assertTrue(svg.take(80), svg.startsWith("<svg"))
        assertTrue(svg.contains(">hello</text>"))

        // The display list replays the shapes the export draws: the rectangle's
        // path appears in the SVG, which rounds coordinates to two decimals.
        val item = doc.displayList(false).items.first { it.elementId == rect }
        val path = item.primitives[0] as DrawPrimitive.Path
        // Math.round semantics of Rust's f64::round (half away from zero)
        fun r(v: Double) = Math.copySign(Math.floor(Math.abs(v) * 100.0 + 0.5), v) / 100.0
        val rounded = path.commands.map {
            when (it) {
                is PathCommand.MoveTo -> PathCommand.MoveTo(r(it.x), r(it.y))
                is PathCommand.CubicTo ->
                    PathCommand.CubicTo(r(it.x1), r(it.y1), r(it.x2), r(it.y2), r(it.x), r(it.y))
                else -> error("unexpected $it")
            }
        }
        val dAttr = pathToSvg(rounded)
        assertTrue("$dAttr not in $svg", svg.contains("d=\"$dAttr\""))
    }

    @Test
    fun exportSvgEmbedsTheScene() {
        val doc = labelledRectAndRotatedEllipse()[0] as ExcalidrawDocument
        assertFalse(doc.exportSvg("{}").contains("payload-start"))

        val svg = doc.exportSvg("""{"embedScene":true,"theme":"dark"}""")
        assertTrue(svg.contains("<metadata>"))
        assertTrue(svg.contains("payload-start"))
        val reopened = ExcalidrawDocument.open(svg.toByteArray(), Mono())
        assertEquals(doc.elementIds(), reopened.elementIds())
    }

    @Test
    fun exportSvgRejectsInvalidConfig() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        for (bad in listOf("{", "[1]", "true")) {
            try {
                doc.exportSvg(bad)
                fail("accepted $bad")
            } catch (e: ExcalidrawException.InvalidJson) {
                // expected
            }
        }
    }

    @Test
    fun bundledFontsAndLicenses() {
        val fonts = bundledFonts()
        assertTrue(fonts.any { it.family == "Excalifont" })
        assertTrue(fonts.all { it.data.size > 1000 && String(it.data.copyOf(4)) != "wOF2" })
        // the first Excalifont face covering 'A' is the Latin subset the browser uses
        val a = fonts.first { f ->
            f.family == "Excalifont" &&
                (f.unicodeRanges.isEmpty() || f.unicodeRanges.any { it.start <= 0x41u && 0x41u <= it.end })
        }
        assertTrue(a.name, a.name.startsWith("Excalifont-Regular-a88b72a2"))
        val licenses = fontLicenses()
        assertTrue(licenses.all { it.spdx == "OFL-1.1" || it.spdx == "MIT" })
        assertTrue(licenses.all { it.text.isNotEmpty() })
    }

    // ---- foreign-side specifics ------------------------------------------

    @Test
    fun errorsAreTypedExceptions() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        try {
            doc.updateElement("missing", "{}")
            fail()
        } catch (e: ExcalidrawException.NoSuchElement) {
            assertEquals("missing", e.id)
        }
        val id = doc.createElement("rectangle", """{"x":0,"y":0,"width":10,"height":10}""")
        try {
            doc.updateElement(id, "not json")
            fail()
        } catch (e: ExcalidrawException.InvalidJson) {
        }
        try {
            doc.updateTransform("se", 1.0, 1.0, TransformModifiers(false, false, false))
            fail("no gesture in progress")
        } catch (e: ExcalidrawException.Failed) {
            assertTrue(e.message!!.contains("begin_transform"))
        }
        try {
            doc.createElement("no-such-type", "{}")
            fail()
        } catch (e: ExcalidrawException) {
        }
        assertNull(doc.elementJson("missing"))
    }

    @Test
    fun foreignMeasurerIsCalled() {
        val mono = Mono()
        val doc = ExcalidrawDocument.newEmpty(mono)
        val id = doc.createElement("text", """{"x":0,"y":0,"text":""}""")
        doc.setText(id, "Hello")
        assertTrue(mono.calls.get() > 0)
        // 10px per UTF-16 unit, as the Kotlin measurer says
        assertEquals(50.0, el(doc, id).num("width"), 0.0)
    }

    /**
     * A measurer that throws fails that call (ExcalidrawException.Failed),
     * which changes nothing, and the document stays usable. The measurer
     * doesn't declare that it throws.
     */
    @Test
    fun throwingMeasurerLeavesDocumentUsable() {
        val doc = ExcalidrawDocument.newEmpty(object : TextMeasurer {
            override fun lineWidth(text: String, font: String): Double = throw IllegalStateException("boom")
        })
        try {
            doc.createElement("text", """{"x":0,"y":0,"text":"hi"}""")
            fail("the text was created")
        } catch (e: ExcalidrawException.Failed) {
            assertTrue(e.reason, e.reason.contains("boom"))
        }
        assertEquals(0, doc.elementIds().size)
        doc.createElement("rectangle", """{"x":0,"y":0,"width":1,"height":1}""")
        assertEquals(1, doc.elementIds().size)
    }

    @Test
    fun oneDocumentFromManyThreads() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val threads = 8
        val perThread = 25
        val start = CountDownLatch(1)
        val errors = CopyOnWriteArrayList<Throwable>()
        val created = CopyOnWriteArrayList<String>()
        val workers = (0 until threads).map { t ->
            thread {
                start.await()
                try {
                    repeat(perThread) { i ->
                        val id = doc.createElement(
                            "rectangle",
                            """{"x":${t * 100},"y":${i * 10},"width":50,"height":20}""",
                        )
                        created += id
                        doc.moveElements(listOf(id), 1.0, 1.0)
                        doc.setProperty(listOf(id), "changeStrokeColor", """{"color":"#e03131"}""")
                        if (i % 5 == 0) doc.displayList(false)
                        if (i % 7 == 0) doc.toJson(false)
                    }
                } catch (e: Throwable) {
                    errors += e
                }
            }
        }
        start.countDown()
        workers.forEach { it.join() }
        assertTrue(errors.toString(), errors.isEmpty())
        assertEquals(threads * perThread, created.toSet().size)
        assertEquals(created.toSet(), doc.elementIds().toSet())
        val items = doc.displayList(false).items
        assertEquals(threads * perThread, items.size)
        val idx = json(doc.elementsJson(true)).jsonArray.map {
            it.jsonObject.getValue("index").jsonPrimitive.content
        }
        assertTrue(idx.zipWithNext().all { (x, y) -> x < y })
    }

    @Test
    fun embeddedFixturesOpenAndSave() {
        for (name in listOf(
            "smiley_embedded_v2.png", "smiley_embedded_v2.svg",
            "test_embedded_v1.png", "test_embedded_v1.svg",
        )) {
            val doc = ExcalidrawDocument.open(fixture(name))
            assertTrue(name, doc.elementIds().isNotEmpty())
            val saved = doc.toJson(false)
            val again = ExcalidrawDocument.open(saved.toByteArray())
            assertEquals(name, doc.elementsJson(false), again.elementsJson(false))
            assertTrue(doc.exportSvg().startsWith("<svg"))
            assertTrue(doc.displayList(false).items.isNotEmpty())
        }
    }

    @Test
    fun obsidianFixturesOpenAndRoundTrip() {
        val names = dataDir("obsidian").filter { (it.endsWith(".md") && it != "SOURCES.md") || it.endsWith(".excalidraw") }
        assertTrue(names.size >= 10)
        var opened = 0
        for (name in names) {
            val bytes = data("obsidian/$name")
            val doc = try {
                ExcalidrawDocument.open(bytes)
            } catch (e: ExcalidrawException) {
                // Corrupt/Truncated fixtures are expected to be rejected
                assertTrue("$name: $e", name.startsWith("Corrupt") || name.startsWith("Truncated"))
                continue
            }
            opened++
            doc.displayList(false)
            if (doc.isObsidian()) {
                // Opening normalizes some files (version bumps, as upstream's
                // restore does), so the first save may differ from the input;
                // saving again what was saved must then be byte-identical.
                val md = doc.toObsidianMarkdown(null)
                val again = ExcalidrawDocument.open(md.toByteArray())
                assertEquals(name, doc.elementIds(), again.elementIds())
                assertEquals(name, md, again.toObsidianMarkdown(null))
            } else {
                ExcalidrawDocument.open(doc.toJson(false).toByteArray())
            }
        }
        assertTrue(opened >= names.size - 2)
    }

    @Test
    fun elementsJsonIsAJsonArrayOfObjects() {
        val doc = ExcalidrawDocument.newEmpty()
        doc.createElement("diamond", """{"x":1,"y":2,"width":3,"height":4}""")
        val arr = json(doc.elementsJson(false)).jsonArray
        assertEquals("diamond", arr[0].jsonObject.getValue("type").jsonPrimitive.content)
        assertEquals(1.0, arr[0].jsonObject.getValue("x").jsonPrimitive.doubleOrNull)
    }

    // app_state_files.rs

    @Test
    fun appStateBackgroundNameAndGrid() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        assertEquals("#ffffff", doc.viewBackgroundColor())
        assertNull(doc.name())
        assertEquals(GridSettings(20.0, 5.0, false), doc.grid())

        doc.setGridModeEnabled(true)
        assertEquals(13.0, doc.setGridStep(12.6), 0.0)
        assertEquals(100.0, doc.setGridSize(500.0), 0.0)
        assertFalse("the grid is not undoable", doc.canUndo())
        assertEquals(GridSettings(100.0, 13.0, true), doc.grid())

        doc.setViewBackgroundColor("#ffc9c9")
        assertTrue(doc.undo())
        assertEquals("#ffffff", doc.viewBackgroundColor())
        assertTrue(doc.redo())

        // a rename joins the next undo step
        doc.setName("plan")
        doc.createElement("rectangle", """{"x":0,"y":0,"width":10,"height":10}""")
        assertTrue(doc.undo())
        assertNull(doc.name())
        assertEquals("#ffc9c9", doc.viewBackgroundColor())
        assertTrue(doc.redo())
        assertEquals("plan", doc.name())

        val appState = json(doc.toJson(false)).jsonObject.getValue("appState").jsonObject
        assertFalse("name is not saved", appState.containsKey("name"))
        assertEquals(true, appState.getValue("gridModeEnabled").jsonPrimitive.content.toBoolean())
        val reopened = ExcalidrawDocument.open(doc.toJson(false).toByteArray(), Mono())
        assertEquals(doc.grid(), reopened.grid())
    }

    @Test
    fun filesAddReadAndSave() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val png = fixture("smiley_embedded_v2.png")
        val id = doc.addFile("image/png", png)
        assertEquals(40, id.length)
        assertEquals(listOf(id), doc.fileIds())
        val data = doc.fileData(id) ?: error("no file")
        assertEquals("image/png", data.mimeType)
        assertTrue(data.dataUrl.startsWith("data:image/png;base64,"))
        assertTrue(png.contentEquals(doc.fileBytes(id)))
        assertNull(doc.fileData("missing"))
        assertFalse(doc.canUndo())
        // an existing id is kept
        assertEquals(id, doc.addFile("image/jpeg", byteArrayOf(1, 2, 3), id))
        assertEquals("image/png", doc.fileData(id)?.mimeType)
        assertEquals(listOf("other"), doc.addFiles(listOf(data, data.copy(id = "other", version = 2L))))

        doc.createElement("image", """{"x":0,"y":0,"width":10,"height":10,"fileId":"$id"}""")
        val files = json(doc.toJson(false)).jsonObject.getValue("files").jsonObject
        assertEquals(setOf(id), files.keys)
        val reopened = ExcalidrawDocument.open(doc.toJson(false).toByteArray(), Mono())
        assertTrue(png.contentEquals(reopened.fileBytes(id)))
    }

    @Test
    fun aNewFrameAdoptsTheElementsInsideIt() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val inside = doc.createElement("rectangle", """{"x":50,"y":50,"width":50,"height":50}""")
        val across = doc.createElement("rectangle", """{"x":375,"y":50,"width":50,"height":50}""")
        val frame = doc.createElement("frame", """{"x":0,"y":0,"width":400,"height":300}""")
        assertEquals(JsonPrimitive(frame), el(doc, inside)["frameId"])
        assertEquals(JsonNull, el(doc, across)["frameId"])
        assertEquals(listOf(frame), doc.selection().elementIds)
        // one undo step: the frame goes and the rectangle leaves it
        assertTrue(doc.undo())
        assertEquals(JsonNull, el(doc, inside)["frameId"])
        assertEquals(JsonPrimitive(true), el(doc, frame)["isDeleted"])
    }

    @Test
    fun creatingThenTypingTextIsOneUndoStep() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val rect = doc.createElement("rectangle", """{"x":0,"y":0,"width":200,"height":100}""")
        val label = doc.createElement("text", """{"x":0,"y":0,"text":"label"}""", UndoCapture.EVENTUALLY)
        assertTrue(doc.bindText(rect, label))
        assertEquals(JsonPrimitive(rect), el(doc, label)["containerId"])
        assertTrue(doc.undo())
        assertEquals(JsonPrimitive(true), el(doc, label)["isDeleted"])
        assertEquals(JsonPrimitive(false), el(doc, rect)["isDeleted"])
    }

    @Test
    fun doubleTapSaysWhatToEdit() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val none = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
        val filled = doc.createElement(
            "rectangle",
            """{"x":0,"y":0,"width":200,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}""",
        )
        // empty canvas: a new text at the point, moved up half a line (a
        // lone selected shape would be the target wherever the tap lands)
        doc.select(listOf(), deep = false)
        var target = doc.doubleTap(500.0, 500.0, none).editText!!
        assertEquals(listOf(null, null), listOf(target.textId, target.containerId))
        assertEquals(500.0, target.x, 0.0)
        assertTrue(target.y < 500.0)
        // a filled shape: a new label at its centre
        doc.select(listOf(), deep = false)
        target = doc.doubleTap(20.0, 20.0, none).editText!!
        assertEquals(listOf(null, filled), listOf(target.textId, target.containerId))
        assertEquals(listOf(100.0, 50.0), listOf(target.x, target.y))
        // its label, once it has one
        val label = doc.createElement("text", """{"x":0,"y":0,"text":"hi"}""")
        assertTrue(doc.bindText(filled, label))
        doc.select(listOf(), deep = false)
        assertEquals(label, doc.doubleTap(20.0, 20.0, none).editText?.textId)
        // Alt does nothing; nothing was created by any of these taps
        assertEquals(
            DoubleTapOutcome(enteredGroup = null, editText = null, embeddable = null, cropping = null),
            doc.doubleTap(20.0, 20.0, none.copy(alt = true)),
        )
        assertEquals(2, json(doc.elementsJson(false)).jsonArray.size)
    }

    @Test
    fun insertImagesSizesCentersAndSelects() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        doc.setZoom(2.0)
        doc.setViewportSize(1200.0, 800.0)
        // a PNG header: 1000 x 500
        val png = intArrayOf(
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 3, 232, 0, 0, 1, 244, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ).map { it.toByte() }.toByteArray()
        val ids = doc.insertImages(listOf(ImageInsert("image/png", png)), 100.0, 50.0)
        assertEquals(1, ids.size)
        val image = el(doc, ids[0])
        // at most half the viewport (400px) on screen: 200 tall at zoom 2
        assertEquals(
            listOf(-100.0, -50.0, 400.0, 200.0),
            listOf("x", "y", "width", "height").map { image.num(it) },
        )
        assertEquals(listOf(image.getValue("fileId").jsonPrimitive.content), doc.fileIds())
        assertEquals(ids, doc.selection().elementIds)
        assertTrue(doc.undo())
        assertFalse(doc.canUndo())
        // a file that can't be read fails the call and changes nothing
        val before = doc.elementsJson(true)
        try {
            doc.insertImages(listOf(ImageInsert("image/png", byteArrayOf(1, 2, 3))), 0.0, 0.0)
            fail("an unreadable image was inserted")
        } catch (e: ExcalidrawException) {
        }
        assertEquals(before, doc.elementsJson(true))
    }

    @Test
    fun objectSnappingAndImageCropping() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val none = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
        fun square(x: Int) = doc.createElement(
            "rectangle",
            """{"x":$x,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}""",
        )
        val a = square(0)
        square(200)
        doc.select(listOf(), deep = false)
        // dragged to within the snap distance of the other square: aligned
        doc.setObjectsSnapModeEnabled(true)
        doc.pointerDown(50.0, 50.0, PointerKind.MOUSE, none, 0.5)
        doc.pointerMove(100.0, 51.0, none, 0.5)
        doc.pointerMove(145.0, 53.0, none, 0.5)
        assertTrue("snap lines while dragging", doc.snapLines().isNotEmpty())
        doc.pointerUp(145.0, 53.0, none)
        assertEquals(listOf(100.0, 0.0), listOf(el(doc, a).num("x"), el(doc, a).num("y")))
        assertTrue(doc.snapLines().isEmpty())

        // cropping an image starts and finishes
        val png = intArrayOf(
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ).map { it.toByte() }.toByteArray()
        val image = doc.insertImages(listOf(ImageInsert("image/png", png)), 500.0, 500.0).single()
        assertFalse("a rectangle can't be cropped", doc.startImageCropping(a))
        assertTrue(doc.startImageCropping(image))
        assertEquals(image, doc.croppingElementId())
        doc.finishImageCropping()
        assertNull(doc.croppingElementId())
    }
}
