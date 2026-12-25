import ExcalidrawCrossbuild
import Foundation

/// The pure parts of the editor's input handling: the pan-and-zoom math and
/// the event mappings of the web editor
/// (web/packages/excalidraw-crossbuild-lit/src/excalidraw-editor.ts), a port of
/// the Android library's `EditorInput`
/// (android/excalidraw/src/main/pure/excalidraw/crossbuild/EditorInput.kt):
/// same rules and constants, view units in points instead of dp.
public enum EditorInput {
    /// Upstream's zoom limits (`MIN_ZOOM`, `MAX_ZOOM`).
    public static let minZoom = 0.1
    public static let maxZoom = 30.0

    /// Two taps within this many seconds (and `doubleTapDistance`) are a double tap.
    public static let doubleTapInterval: TimeInterval = 0.3
    /// Points.
    public static let doubleTapDistance = 30.0

    /// The pressure to report: the pen's (UIKit's `force / maximumPossibleForce`)
    /// for a pen, 0.5 for the others (a mouse's or finger's pressure says
    /// nothing about the stroke, as the browsers' `PointerEvent.pressure` of 0.5).
    public static func pressureOf(_ kind: PointerKind, _ pressure: Double) -> Double {
        kind == .pen && pressure > 0 && pressure.isFinite ? min(pressure, 1) : 0.5
    }

    /// The web editor's `syncDocView` form factor (upstream's `getFormFactor`)
    /// from the view's size in points: a phone below 600 pt or a landscape
    /// phone, a tablet up to 1180 pt, else desktop; a fine pointer (no touch
    /// screen) is always desktop.
    public static func formFactorOf(width: Double, height: Double, touchScreen: Bool) -> FormFactor {
        if !touchScreen { return .desktop }
        if width <= 599 || (height < 500 && width < 1000) { return .phone }
        if min(width, height) >= 600 && max(width, height) <= 1180 { return .tablet }
        return .desktop
    }

    /// The zoom clamped to `minZoom...maxZoom`.
    public static func clampZoom(_ zoom: Double) -> Double { min(max(zoom, minZoom), maxZoom) }

    /// Two taps within 300 ms and 30 pt: the web editor's double tap.
    public static func isDoubleTap(
        lastTime: TimeInterval, lastX: Double, lastY: Double, time: TimeInterval, x: Double, y: Double
    ) -> Bool {
        let dt = time - lastTime
        return dt >= 0 && dt < doubleTapInterval && hypot(x - lastX, y - lastY) < doubleTapDistance
    }

    /// A view: `zoom` (points per scene unit) and the scene point at the top
    /// left (`scrollX`, `scrollY`).
    public struct View: Equatable {
        public var zoom: Double
        public var scrollX: Double
        public var scrollY: Double

        public init(zoom: Double, scrollX: Double, scrollY: Double) {
            self.zoom = zoom
            self.scrollX = scrollX
            self.scrollY = scrollY
        }

        public func toScene(_ vx: Double, _ vy: Double) -> (x: Double, y: Double) {
            (vx / zoom + scrollX, vy / zoom + scrollY)
        }

        public func toView(_ x: Double, _ y: Double) -> (x: Double, y: Double) {
            ((x - scrollX) * zoom, (y - scrollY) * zoom)
        }
    }

    /// A two-finger pan and zoom: the web editor's `startPinch` / `movePinch`
    /// (upstream's `updateMultiTouchGesture`), in view coordinates. The zoom
    /// is the starting zoom times the change in the fingers' distance, and
    /// the scene point under the fingers' last centre moves to their new
    /// centre.
    ///
    /// DEVIATION (as the web editor): upstream pans by twice the centre's
    /// movement; here the scene stays under the fingers.
    public final class Pinch {
        private var lastX: Double
        private var lastY: Double
        private let initialDistance: Double
        private let initialZoom: Double

        public init(ax: Double, ay: Double, bx: Double, by: Double, initialZoom: Double) {
            lastX = (ax + bx) / 2
            lastY = (ay + by) / 2
            initialDistance = hypot(ax - bx, ay - by)
            self.initialZoom = initialZoom
        }

        /// The view after the fingers moved to (a, b) from `view`.
        public func move(_ view: View, ax: Double, ay: Double, bx: Double, by: Double) -> View {
            let cx = (ax + bx) / 2
            let cy = (ay + by) / 2
            let s = view.toScene(lastX, lastY)
            lastX = cx
            lastY = cy
            let distance = hypot(ax - bx, ay - by)
            let zoom = initialDistance > 0 ? EditorInput.clampZoom(initialZoom * distance / initialDistance) : view.zoom
            return View(zoom: zoom, scrollX: s.x - cx / zoom, scrollY: s.y - cy / zoom)
        }
    }
}
