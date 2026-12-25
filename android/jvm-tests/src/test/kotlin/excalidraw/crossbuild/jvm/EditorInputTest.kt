package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.EditorInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.excalidraw_crossbuild_ffi.FormFactor
import uniffi.excalidraw_crossbuild_ffi.PointerKind
import uniffi.excalidraw_crossbuild_ffi.PointerModifiers

/** [EditorInput]: ExcalidrawEditorView's input mappings and pinch math (the web editor's). */
class EditorInputTest {
    @Test
    fun pointerKinds() {
        assertEquals(PointerKind.TOUCH, EditorInput.pointerKindOf(EditorInput.TOOL_TYPE_FINGER))
        assertEquals(PointerKind.PEN, EditorInput.pointerKindOf(EditorInput.TOOL_TYPE_STYLUS))
        assertEquals(PointerKind.PEN, EditorInput.pointerKindOf(EditorInput.TOOL_TYPE_ERASER))
        assertEquals(PointerKind.MOUSE, EditorInput.pointerKindOf(EditorInput.TOOL_TYPE_MOUSE))
        assertEquals(PointerKind.TOUCH, EditorInput.pointerKindOf(0))
    }

    @Test
    fun modifiersFromMetaState() {
        assertEquals(PointerModifiers(false, false, false), EditorInput.modifiersOf(0))
        assertEquals(PointerModifiers(true, false, false), EditorInput.modifiersOf(EditorInput.META_SHIFT_ON or 0x40))
        assertEquals(PointerModifiers(false, true, false), EditorInput.modifiersOf(EditorInput.META_CTRL_ON or 0x2000))
        assertEquals(PointerModifiers(false, true, false), EditorInput.modifiersOf(EditorInput.META_META_ON))
        assertEquals(PointerModifiers(false, false, true), EditorInput.modifiersOf(EditorInput.META_ALT_ON or 0x10))
    }

    @Test
    fun pressureOnlyForPens() {
        assertEquals(0.5, EditorInput.pressureOf(PointerKind.TOUCH, 0.9f), 0.0)
        assertEquals(0.5, EditorInput.pressureOf(PointerKind.MOUSE, 1f), 0.0)
        assertEquals(0.25, EditorInput.pressureOf(PointerKind.PEN, 0.25f), 0.0)
        assertEquals(1.0, EditorInput.pressureOf(PointerKind.PEN, 1.4f), 0.0)
        assertEquals(0.5, EditorInput.pressureOf(PointerKind.PEN, 0f), 0.0)
    }

    @Test
    fun formFactors() {
        assertEquals(FormFactor.PHONE, EditorInput.formFactorOf(400.0, 800.0, true))
        assertEquals(FormFactor.PHONE, EditorInput.formFactorOf(800.0, 400.0, true))
        assertEquals(FormFactor.TABLET, EditorInput.formFactorOf(800.0, 1100.0, true))
        assertEquals(FormFactor.DESKTOP, EditorInput.formFactorOf(1400.0, 900.0, true))
        assertEquals(FormFactor.DESKTOP, EditorInput.formFactorOf(400.0, 800.0, false))
    }

    @Test
    fun doubleTapWithin300MsAnd30Dp() {
        assertTrue(EditorInput.isDoubleTap(1000, 10.0, 10.0, 1200, 20.0, 20.0))
        assertFalse(EditorInput.isDoubleTap(1000, 10.0, 10.0, 1300, 10.0, 10.0))
        assertFalse(EditorInput.isDoubleTap(1000, 10.0, 10.0, 1100, 40.0, 10.0))
    }

    @Test
    fun pinchZoomsAboutTheCentreAndKeepsTheSceneUnderTheFingers() {
        var view = EditorInput.View(1.0, 0.0, 0.0)
        // fingers 100 dp apart about (100, 100)
        val pinch = EditorInput.Pinch(50.0, 100.0, 150.0, 100.0, view.zoom)
        val anchor = view.toScene(100.0, 100.0)
        // spread to 200 dp apart about the same centre: 2x, the centre stays
        view = pinch.move(view, 0.0, 100.0, 200.0, 100.0)
        assertEquals(2.0, view.zoom, 1e-12)
        val (x, y) = view.toScene(100.0, 100.0)
        assertEquals(anchor.first, x, 1e-9)
        assertEquals(anchor.second, y, 1e-9)
        // move both fingers 30 dp right: the scene point follows
        view = pinch.move(view, 30.0, 100.0, 230.0, 100.0)
        val (x2, _) = view.toScene(130.0, 100.0)
        assertEquals(anchor.first, x2, 1e-9)
    }

    @Test
    fun pinchZoomIsClamped() {
        val view = EditorInput.View(1.0, 0.0, 0.0)
        val pinch = EditorInput.Pinch(0.0, 0.0, 100.0, 0.0, 1.0)
        assertEquals(EditorInput.MAX_ZOOM, pinch.move(view, 0.0, 0.0, 10000.0, 0.0).zoom, 0.0)
        assertEquals(EditorInput.MIN_ZOOM, EditorInput.Pinch(0.0, 0.0, 100.0, 0.0, 1.0).move(view, 0.0, 0.0, 1.0, 0.0).zoom, 0.0)
    }
}
