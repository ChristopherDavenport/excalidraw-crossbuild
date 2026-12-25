package excalidraw.crossbuild

import uniffi.excalidraw_crossbuild_ffi.FormFactor
import uniffi.excalidraw_crossbuild_ffi.PointerKind
import uniffi.excalidraw_crossbuild_ffi.PointerModifiers
import kotlin.math.hypot

/**
 * The pure parts of [ExcalidrawEditorView]'s input handling: the mappings
 * from `MotionEvent` values and the pan-and-zoom math of the web editor
 * (web/packages/excalidraw-crossbuild-lit/src/excalidraw-editor.ts). Pure
 * Kotlin (no android.*), so the host JVM tests can run it; the Android
 * constants are repeated here as numbers.
 */
object EditorInput {
    /** Upstream's zoom limits (`MIN_ZOOM`, `MAX_ZOOM`). */
    const val MIN_ZOOM = 0.1
    const val MAX_ZOOM = 30.0

    // android.view.MotionEvent.TOOL_TYPE_*
    const val TOOL_TYPE_FINGER = 1
    const val TOOL_TYPE_STYLUS = 2
    const val TOOL_TYPE_MOUSE = 3
    const val TOOL_TYPE_ERASER = 4

    // android.view.KeyEvent.META_*
    const val META_SHIFT_ON = 0x1
    const val META_ALT_ON = 0x2
    const val META_CTRL_ON = 0x1000
    const val META_META_ON = 0x10000

    /** The web editor's `pointerKindOf`, from `MotionEvent.getToolType`: a stylus or eraser is a pen. */
    fun pointerKindOf(toolType: Int): PointerKind = when (toolType) {
        TOOL_TYPE_FINGER -> PointerKind.TOUCH
        TOOL_TYPE_STYLUS, TOOL_TYPE_ERASER -> PointerKind.PEN
        TOOL_TYPE_MOUSE -> PointerKind.MOUSE
        // TOOL_TYPE_UNKNOWN: a touch screen's
        else -> PointerKind.TOUCH
    }

    /** The web editor's `modifiersOf`, from `MotionEvent.getMetaState`: Ctrl or Meta is "ctrl or cmd". */
    fun modifiersOf(metaState: Int): PointerModifiers = PointerModifiers(
        shift = metaState and META_SHIFT_ON != 0,
        ctrlOrCmd = metaState and (META_CTRL_ON or META_META_ON) != 0,
        alt = metaState and META_ALT_ON != 0,
    )

    /**
     * The pressure to report: `MotionEvent.getPressure` for a pen, 0.5 for
     * the others (a mouse's or finger's pressure says nothing about the
     * stroke, as the browsers' `PointerEvent.pressure` of 0.5).
     */
    fun pressureOf(kind: PointerKind, pressure: Float): Double =
        if (kind == PointerKind.PEN && pressure > 0f && pressure.isFinite()) pressure.toDouble().coerceAtMost(1.0) else 0.5

    /**
     * The web editor's `syncDocView` form factor (upstream's `getFormFactor`)
     * from the view's size in dp: a phone below 600 dp or a landscape phone,
     * a tablet up to 1180 dp, else desktop; a fine pointer (no touch screen)
     * is always desktop.
     */
    fun formFactorOf(width: Double, height: Double, touchScreen: Boolean): FormFactor {
        if (!touchScreen) return FormFactor.DESKTOP
        if (width <= 599 || (height < 500 && width < 1000)) return FormFactor.PHONE
        if (minOf(width, height) >= 600 && maxOf(width, height) <= 1180) return FormFactor.TABLET
        return FormFactor.DESKTOP
    }

    /** The zoom clamped to [MIN_ZOOM]..[MAX_ZOOM]. */
    fun clampZoom(zoom: Double): Double = zoom.coerceIn(MIN_ZOOM, MAX_ZOOM)

    /** Two taps within 300 ms and 30 dp: the web editor's double tap. */
    fun isDoubleTap(lastTime: Long, lastX: Double, lastY: Double, time: Long, x: Double, y: Double): Boolean =
        time - lastTime in 0 until 300 && hypot(x - lastX, y - lastY) < 30

    /** A view: [zoom] (scene units to dp) and the scene point at the top left ([scrollX], [scrollY]). */
    data class View(val zoom: Double, val scrollX: Double, val scrollY: Double) {
        fun toScene(vx: Double, vy: Double): Pair<Double, Double> = (vx / zoom + scrollX) to (vy / zoom + scrollY)
        fun toView(x: Double, y: Double): Pair<Double, Double> = ((x - scrollX) * zoom) to ((y - scrollY) * zoom)
    }

    /**
     * A two-finger pan and zoom: the web editor's `startPinch` / `movePinch`
     * (upstream's `updateMultiTouchGesture`), in view coordinates (dp).
     * The zoom is the starting zoom times the change in the fingers'
     * distance, and the scene point under the fingers' last centre moves to
     * their new centre.
     *
     * DEVIATION (as the web editor): upstream pans by twice the centre's
     * movement; here the scene stays under the fingers.
     */
    class Pinch(ax: Double, ay: Double, bx: Double, by: Double, private val initialZoom: Double) {
        private var lastX = (ax + bx) / 2
        private var lastY = (ay + by) / 2
        private val initialDistance = hypot(ax - bx, ay - by)

        /** The view after the fingers moved to (a, b) from [view]. */
        fun move(view: View, ax: Double, ay: Double, bx: Double, by: Double): View {
            val cx = (ax + bx) / 2
            val cy = (ay + by) / 2
            val (sx, sy) = view.toScene(lastX, lastY)
            lastX = cx
            lastY = cy
            val distance = hypot(ax - bx, ay - by)
            val zoom = if (initialDistance > 0) clampZoom(initialZoom * distance / initialDistance) else view.zoom
            return View(zoom, sx - cx / zoom, sy - cy / zoom)
        }
    }
}
