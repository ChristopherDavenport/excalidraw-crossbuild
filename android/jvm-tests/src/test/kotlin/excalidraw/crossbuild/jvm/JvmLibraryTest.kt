package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.test.Mono
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawException
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawLibrary
import uniffi.excalidraw_crossbuild_ffi.Tool
import uniffi.excalidraw_crossbuild_ffi.convertToExcalidrawElements

/**
 * Libraries (`ExcalidrawLibrary`, `addToLibrary`, `insertLibraryItems`) and
 * the skeleton API (`convertToExcalidrawElements`, `insertSkeleton`) through
 * the generated Kotlin bindings, on the host JVM.
 */
class JvmLibraryTest {
    private val root = File(System.getProperty("excalidraw.testData") ?: error("excalidraw.testData not set"))

    private fun fixtureLibrary(): String =
        File(root, "library/fixture_library.excalidrawlib").readText()

    private fun elements(json: String): List<JsonObject> =
        Json.parseToJsonElement(json).jsonArray.map { it.jsonObject }

    /** The ids of the non-deleted elements, in z-order (`elementIds()` includes deleted ones). */
    private fun ids(doc: ExcalidrawDocument): List<String> =
        elements(doc.elementsJson(false)).map { it.str("id")!! }

    private fun JsonObject.str(key: String): String? = get(key)?.jsonPrimitive?.contentOrNull

    @Test
    fun loadsTheV1FixtureAndSavesItAsV2() {
        val library = ExcalidrawLibrary.fromJson(fixtureLibrary())
        val items = library.items()
        assertEquals(1, items.size)
        val item = items[0]
        assertEquals("unpublished", item.status)
        assertTrue(item.elementCount > 0u)
        assertTrue(item.id.isNotEmpty())

        val saved = library.toJson()
        val file = Json.parseToJsonElement(saved).jsonObject
        assertEquals("excalidrawlib", file.getValue("type").jsonPrimitive.content)
        assertEquals(2, file.getValue("version").jsonPrimitive.content.toInt())

        // saving what was loaded from the save gives the same file and hash
        val reloaded = ExcalidrawLibrary.fromJson(saved)
        assertEquals(saved, reloaded.toJson())
        assertEquals(library.hash(), reloaded.hash())
        assertEquals(items, reloaded.items())

        val elementsJson = library.itemElementsJson(item.id) ?: error("no elements for ${item.id}")
        assertEquals(item.elementCount.toInt(), elements(elementsJson).size)
    }

    @Test
    fun rejectsWhatIsNotALibrary() {
        for (bad in listOf("not json", """{"type":"excalidraw","version":2}""", """{"type":"excalidrawlib","version":3}""")) {
            try {
                ExcalidrawLibrary.fromJson(bad)
                fail("loaded $bad")
            } catch (e: ExcalidrawException) {
                // expected
            }
        }
        val published = ExcalidrawLibrary.fromJson(fixtureLibrary(), "published")
        assertEquals("published", published.items()[0].status)
    }

    @Test
    fun addsTheSelectionAsANewFirstItem() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        val b = doc.createElement("ellipse", """{"x":200,"y":0,"width":80,"height":80}""")
        val library = ExcalidrawLibrary.fromJson(fixtureLibrary())
        val before = doc.toJson(false)

        doc.select(listOf(a), false)
        val first = doc.addToLibrary(library)
        val second = doc.addToLibrary(library, listOf(a, b))

        val items = library.items()
        assertEquals(listOf(second, first), items.take(2).map { it.id })
        assertEquals(3, items.size)
        assertEquals(1u, items[1].elementCount)
        assertEquals(2u, items[0].elementCount)
        assertEquals("unpublished", items[0].status)
        // the scene doesn't change
        assertEquals(before, doc.toJson(false))
    }

    @Test
    fun refusesImagesAndAnEmptySelection() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val png = File(root, "embed/smiley.png").readBytes()
        val fileId = doc.addFile("image/png", png, null)
        val image = doc.createElement("image", """{"x":0,"y":0,"width":10,"height":10,"fileId":"$fileId"}""")
        val library = ExcalidrawLibrary.newEmpty()

        try {
            doc.addToLibrary(library, listOf(image))
            fail("an image was added to the library")
        } catch (e: ExcalidrawException.Failed) {
            // expected
        }
        doc.select(emptyList(), false)
        try {
            doc.addToLibrary(library)
            fail("an empty selection was added to the library")
        } catch (e: ExcalidrawException.Failed) {
            // expected
        }
        assertTrue(library.items().isEmpty())
    }

    @Test
    fun insertingIsOneUndoStepAndSelectsTheNewElements() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        doc.createElement("rectangle", """{"x":-500,"y":-500,"width":10,"height":10}""")
        doc.setActiveTool(Tool.RECTANGLE, false)
        val before = ids(doc)

        val library = ExcalidrawLibrary.fromJson(fixtureLibrary())
        val item = library.items()[0]
        val libraryIds = elements(library.itemElementsJson(item.id)!!).map { it.str("id") }

        val inserted = doc.insertLibraryItems(library, listOf(item.id), 1000.0, 1000.0)
        assertEquals(item.elementCount.toInt(), inserted.size)
        // new ids, none taken from the library or the scene
        assertTrue(inserted.none { it in libraryIds || it in before })
        assertEquals(before + inserted, ids(doc))

        // the inserted elements are selected, the selection tool is active
        assertEquals(inserted.sorted(), doc.selection().elementIds.sorted())
        assertEquals(Tool.SELECTION, doc.activeTool().tool)

        // centred on (1000, 1000)
        val placed = elements(doc.elementsJson(false)).filter { it.str("id") in inserted }
        val minX = placed.minOf { it.getValue("x").jsonPrimitive.content.toDouble() }
        val minY = placed.minOf { it.getValue("y").jsonPrimitive.content.toDouble() }
        assertTrue("minX $minX", minX < 1000.0 && minX > 0.0)
        assertTrue("minY $minY", minY < 1000.0 && minY > 0.0)

        // one undo removes them all
        assertTrue(doc.undo())
        assertEquals(before, ids(doc))
        assertTrue(doc.redo())
        assertEquals(before + inserted, ids(doc))

        try {
            doc.insertLibraryItems(library, listOf("no-such-item"), 0.0, 0.0)
            fail("inserted an unknown item")
        } catch (e: ExcalidrawException) {
            // expected
        }
    }

    @Test
    fun mergePutsNewItemsFirstAndSkipsKnownOnes() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        val a = doc.createElement("rectangle", """{"x":0,"y":0,"width":100,"height":50}""")
        val local = ExcalidrawLibrary.fromJson(fixtureLibrary())
        val other = ExcalidrawLibrary.fromJson(local.toJson())
        val added = doc.addToLibrary(other, listOf(a))

        val hashBefore = local.hash()
        local.merge(other)
        val merged = local.items()
        assertEquals(2, merged.size)
        assertEquals(added, merged[0].id)
        assertNotEquals(hashBefore, local.hash())

        // merging again (or with itself) adds nothing
        local.merge(other)
        local.merge(local)
        assertEquals(merged, local.items())

        // renaming changes the hash; renaming back restores it
        val hash = local.hash()
        local.setItemName(added, "Box")
        assertEquals("Box", local.items()[0].name)
        assertNotEquals(hash, local.hash())
        local.setItemName(added, null)
        assertEquals(hash, local.hash())

        assertEquals(1u, local.removeItems(listOf(added, "missing")))
        assertEquals(1, local.items().size)
    }

    /** A labelled rectangle, and an arrow from it to a new ellipse. */
    private val skeleton = """
        [
          {"id":"box","type":"rectangle","x":0,"y":0,"width":200,"height":100,"label":{"text":"Hello"}},
          {"type":"arrow","x":210,"y":50,"width":200,"start":{"id":"box"},"end":{"type":"ellipse"}}
        ]
    """.trimIndent()

    private fun checkConverted(els: List<JsonObject>) {
        fun ofType(t: String) = els.filter { it.str("type") == t }
        assertEquals(1, ofType("rectangle").size)
        assertEquals(1, ofType("text").size)
        assertEquals(1, ofType("arrow").size)
        assertEquals(1, ofType("ellipse").size)
        val rect = ofType("rectangle")[0]
        val text = ofType("text")[0]
        val arrow = ofType("arrow")[0]
        val ellipse = ofType("ellipse")[0]
        assertEquals("Hello", text.str("text"))
        assertEquals(rect.str("id"), text.str("containerId"))
        assertEquals(
            rect.str("id"),
            arrow.getValue("startBinding").jsonObject.str("elementId"),
        )
        assertEquals(
            ellipse.str("id"),
            arrow.getValue("endBinding").jsonObject.str("elementId"),
        )
        fun bound(e: JsonObject) = e.getValue("boundElements").jsonArray.map { it.jsonObject.str("id") }
        assertTrue(bound(rect).containsAll(listOf(text.str("id"), arrow.str("id"))))
        assertEquals(listOf(arrow.str("id")), bound(ellipse))
        assertTrue(els.all { it.str("index") != null })
    }

    @Test
    fun convertsLabelsAndArrowBindings() {
        val els = elements(convertToExcalidrawElements(skeleton, measurer = Mono()))
        assertEquals(4, els.size)
        checkConverted(els)
        // ids are regenerated by default
        assertTrue(els.none { it.str("id") == "box" })

        val kept = elements(convertToExcalidrawElements(skeleton, false, Mono()))
        assertTrue(kept.any { it.str("id") == "box" })

        try {
            convertToExcalidrawElements("""{"type":"rectangle"}""")
            fail("converted a non-array")
        } catch (e: ExcalidrawException) {
            // expected
        }
    }

    @Test
    fun insertSkeletonIsOneUndoStep() {
        val doc = ExcalidrawDocument.newEmpty(Mono())
        doc.createElement("rectangle", """{"x":-500,"y":-500,"width":10,"height":10}""")
        doc.setActiveTool(Tool.ELLIPSE, false)
        val before = ids(doc)

        val inserted = doc.insertSkeleton(skeleton, 1000.0, 1000.0)
        assertEquals(4, inserted.size)
        val placed = elements(doc.elementsJson(false)).filter { it.str("id") in inserted }
        checkConverted(placed)
        assertEquals(Tool.SELECTION, doc.activeTool().tool)
        // the label comes with its container
        val expected = placed.filter { it.str("type") != "text" }.map { it.str("id") }
        assertEquals(expected.sortedBy { it }, doc.selection().elementIds.sorted())

        assertTrue(doc.undo())
        assertEquals(before, ids(doc))
    }
}
