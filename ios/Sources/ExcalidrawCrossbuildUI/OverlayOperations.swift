import ExcalidrawCrossbuild
import Foundation

/// The editor's interactive overlays of an `ExcalidrawDocument` as
/// `RenderOp`s, to replay after the scene with the same view transform: the
/// rubber band of a box selection, the selection borders, the
/// multi-selection box, the transform handles (rounded squares and the round
/// rotation handle), in the crop editor the faded uncropped image and the
/// crop marks, the focus points of a bound arrow, snap lines, the lasso
/// trail, and the line editor's point handles.
///
/// A port of the Android library's `ExcalidrawOverlayRenderer.draw`
/// (android/excalidraw/src/main/kotlin/excalidraw/crossbuild/
/// ExcalidrawOverlayRenderer.kt), itself a port of the web editor's
/// `paintOverlay` after upstream's `renderInteractiveScene`
/// (renderer/interactiveScene.ts): the same colours and shapes, with widths
/// and dashes in screen units (pt, CSS px) divided by `zoom`.
public enum OverlayOperations {
    /// Upstream's selection colour, `#6965db`.
    public static let accent = RGBA(r: 0x69, g: 0x65, b: 0xdb)
    static let white = RGBA(r: 255, g: 255, b: 255)
    static let selectionFill = RGBA(r: 0, g: 0, b: 200, a: 0x0a) // rgba(0, 0, 200, 0.04)
    static let lassoFill = RGBA(r: 0x69, g: 0x65, b: 0xdb, a: 0x0d) // rgba(105, 101, 219, 0.05)
    static let highlightFill = RGBA(r: 0x69, g: 0x65, b: 0xdb, a: 0x66) // rgba(105, 101, 219, 0.4)
    static let midpointFill = RGBA(r: 0xb1, g: 0x97, b: 0xfc, a: 0xb3) // rgba(177, 151, 252, 0.7)
    static let focusStroke = RGBA(r: 0x86, g: 0x83, b: 0xe2, a: 0x99) // rgba(134, 131, 226, 0.6)
    static let focusHovered = RGBA(r: 0x86, g: 0x83, b: 0xe2, a: 0xe6) // rgba(134, 131, 226, 0.9)
    static let focusFill = RGBA(r: 255, g: 255, b: 255, a: 0xe6) // rgba(255, 255, 255, 0.9)
    static let snapLight = RGBA(r: 0xff, g: 0x6b, b: 0x6b)
    static let snapDark = RGBA(r: 0xff, g: 0x90, b: 0x90)

    /// The operations painting `doc`'s overlays. `zoom`: screen units per
    /// scene unit (Android's `viewScale / screenDensity`); transform handles
    /// are those sized for `pointer` (see `selectionOverlay(pointer:)`);
    /// `dark` picks the dark theme's snap line colour.
    public static func operations(
        _ doc: ExcalidrawDocument, zoom: Double, pointer: PointerKind? = nil, dark: Bool = false
    ) -> [RenderOp] {
        let z = zoom > 0 && zoom.isFinite ? zoom : 1
        let w = 1 / z
        var ops: [RenderOp] = [.save]

        // the rubber band of a box selection (renderSelectionElement)
        if let b = doc.selectionBox() {
            let r = rectPath(b.x1, b.y1, b.x2, b.y2)
            ops.append(.fillPath(r, rule: .nonZero, color: selectionFill))
            ops.append(.strokePath(r, width: w, color: accent, dash: []))
        }

        let cropping = doc.croppingElementId()
        let image = cropping.flatMap { imageElement(doc, $0) }
        let cropEditor = cropping != nil && !doc.isCropping()
        if cropEditor, let image { appendUncropped(image, to: &ops) }

        let overlay = doc.selectionOverlay(pointer: pointer)
        for b in overlay.borders {
            ops.append(.save)
            if b.angle != 0 { ops.append(.rotate(angle: b.angle, cx: b.cx, cy: b.cy)) }
            // in the crop editor, the border hugs the image (interactiveScene.ts)
            let p = cropping != nil ? 0 : b.padding
            ops.append(.strokePath(rectPath(b.x1 - p, b.y1 - p, b.x2 + p, b.y2 + p), width: w, color: accent,
                                   dash: b.dashed ? [8 / z, 4 / z] : []))
            ops.append(.restore)
        }
        if let m = overlay.multiSelectionBox {
            let p = m.padding
            ops.append(.strokePath(rectPath(m.x1 - p, m.y1 - p, m.x2 + p, m.y2 + p), width: w, color: accent,
                                   dash: [2 / z, 2 / z]))
        }
        // upstream's renderTransformHandles: the rotation handle a circle,
        // the others rounded squares (not rotated with the selection), filled
        // white and stroked; in the crop editor, crop marks replace them
        if cropping == nil {
            for h in overlay.handles {
                let path: [PathCommand]
                if h.handle == "rotation" {
                    path = circlePath(cx: h.x + h.width / 2, cy: h.y + h.height / 2, r: h.width / 2)
                } else {
                    path = roundRectPath(x: h.x, y: h.y, width: h.width, height: h.height, radius: 2 / z)
                }
                ops.append(.fillPath(path, rule: .nonZero, color: white))
                ops.append(.strokePath(path, width: w, color: accent, dash: []))
            }
        }

        if cropEditor, let image { appendCropMarks(image, zoom: z, to: &ops) }
        appendFocusPoints(overlay.focusPoints, zoom: z, to: &ops)
        appendSnapLines(doc.snapLines(), zoom: z, dark: dark, to: &ops)
        appendLasso(doc.lassoPath(), zoom: z, to: &ops)
        appendLineHandles(doc.lineEditorHandles(), zoom: z, to: &ops)
        ops.append(.restore)
        return ops
    }

    /// The line editor's point handles and the hovered point's highlight.
    static func appendLineHandles(_ lines: LineEditorHandles?, zoom z: Double, to ops: inout [RenderOp]) {
        guard let lines else { return }
        for p in lines.handles {
            let c = circlePath(cx: p.x, cy: p.y, r: p.radius)
            if p.midpoint {
                ops.append(.fillPath(c, rule: .nonZero, color: midpointFill))
            } else {
                ops.append(.fillPath(c, rule: .nonZero, color: p.selected ? accent : white))
                ops.append(.strokePath(c, width: 1 / z, color: accent, dash: []))
            }
        }
        if let hx = lines.highlightX, let hy = lines.highlightY {
            ops.append(.fillPath(circlePath(cx: hx, cy: hy, r: 10 / z), rule: .nonZero, color: highlightFill))
        }
    }

    /// The lasso trail: upstream's `LassoTrail` (lasso/index.ts), stroked in
    /// the selection colour with dashes "7 7" and filled with it at alpha
    /// 0.05, 1 px wide.
    ///
    /// DEVIATION: upstream draws a tapered perfect-freehand outline whose
    /// dashes march; here, as in the web editor and on Android, a static
    /// dashed polyline. Android's dash phase (10 px) is not carried: a
    /// `RenderOp` dash has no phase.
    static func appendLasso(_ points: [ScenePoint]?, zoom z: Double, to ops: inout [RenderOp]) {
        guard let points, points.count >= 2 else { return }
        var path: [PathCommand] = [.moveTo(x: points[0].x, y: points[0].y)]
        for p in points.dropFirst() { path.append(.lineTo(x: p.x, y: p.y)) }
        ops.append(.fillPath(path, rule: .nonZero, color: lassoFill))
        ops.append(.strokePath(path, width: 1 / z, color: accent, dash: [7 / z, 7 / z]))
    }

    /// The snap lines of the drag in progress: upstream's `renderSnaps`
    /// (renderer/renderSnaps.ts), `#ff6b6b` (`#ff9090` dark), 1 px wide.
    static func appendSnapLines(_ lines: [SnapLineRecord], zoom z: Double, dark: Bool, to ops: inout [RenderOp]) {
        let segments = snapLineSegments(lines, zoom: z)
        if segments.isEmpty { return }
        var path: [PathCommand] = []
        for s in segments {
            path.append(.moveTo(x: s.0, y: s.1))
            path.append(.lineTo(x: s.2, y: s.3))
        }
        ops.append(.strokePath(path, width: 1 / z, color: dark ? snapDark : snapLight, dash: []))
    }

    /// The focus point handles of a selected bound arrow: upstream's
    /// `renderFocusPointIndicator` (renderer/interactiveScene.ts).
    static func appendFocusPoints(_ points: [FocusPointHandle], zoom z: Double, to ops: inout [RenderOp]) {
        for f in points {
            if f.highlighted {
                // POINT_HANDLE_SIZE
                ops.append(.fillPath(circlePath(cx: f.x, cy: f.y, r: 10 / z), rule: .nonZero, color: highlightFill))
            }
            ops.append(.strokePath([.moveTo(x: f.arrowX, y: f.arrowY), .lineTo(x: f.x, y: f.y)], width: 1 / z,
                                   color: focusStroke, dash: [4 / z, 4 / z]))
            let c = circlePath(cx: f.x, cy: f.y, r: f.radius)
            ops.append(.fillPath(c, rule: .nonZero, color: f.hovered ? focusHovered : focusFill))
            ops.append(.strokePath(c, width: 1 / z, color: focusStroke, dash: []))
        }
    }

    /// What the overlays need of an image element.
    struct ImageInfo {
        var x, y, width, height, angle, scaleX, scaleY: Double
        var fileId: String?
        var crop: [String: Any]?
    }

    /// The image element `id`, if it is one.
    static func imageElement(_ doc: ExcalidrawDocument, _ id: String) -> ImageInfo? {
        guard let json = doc.elementJson(id: id), let data = json.data(using: .utf8),
              let el = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              el["type"] as? String == "image" else { return nil }
        func num(_ v: Any?, _ fallback: Double) -> Double { (v as? NSNumber)?.doubleValue ?? fallback }
        let scale = el["scale"] as? [Any]
        let fileId = (el["fileId"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        return ImageInfo(
            x: num(el["x"], 0), y: num(el["y"], 0), width: num(el["width"], 0), height: num(el["height"], 0),
            angle: num(el["angle"], 0),
            scaleX: num(scale.flatMap { $0.count > 0 ? $0[0] : nil }, 1),
            scaleY: num(scale.flatMap { $0.count > 1 ? $0[1] : nil }, 1),
            fileId: fileId, crop: el["crop"] as? [String: Any]
        )
    }

    /// In the crop editor, a cropped image's whole picture at 10% opacity
    /// under the crop: upstream's `getUncroppedImageElement` drawn at
    /// `globalAlpha = 0.1` (renderElement.ts), in the element's frame
    /// (rotated about its centre, flipped by `scale`).
    static func appendUncropped(_ el: ImageInfo, to ops: inout [RenderOp]) {
        guard let crop = el.crop, let fileId = el.fileId else { return }
        func num(_ k: String) -> Double { (crop[k] as? NSNumber)?.doubleValue ?? 0 }
        guard let r = uncroppedRect(width: el.width, height: el.height, cropX: num("x"), cropY: num("y"),
                                    cropWidth: num("width"), cropHeight: num("height"),
                                    naturalWidth: num("naturalWidth"), naturalHeight: num("naturalHeight"))
        else { return }
        ops.append(.save)
        ops.append(.translate(x: el.x + el.width / 2, y: el.y + el.height / 2))
        if el.angle != 0 { ops.append(.rotate(angle: el.angle, cx: 0, cy: 0)) }
        if el.scaleX != 1 || el.scaleY != 1 { ops.append(.scale(sx: el.scaleX, sy: el.scaleY, cx: 0, cy: 0)) }
        ops.append(.beginLayer(alpha: Double(Int(0.1 * 255)) / 255))
        ops.append(.image(ImageDraw(fileId: fileId, x: r.x, y: r.y, width: r.width, height: r.height, crop: nil)))
        ops.append(.endLayer)
        ops.append(.restore)
    }

    /// The crop editor's marks: upstream's `renderCropHandles`
    /// (interactiveScene.ts), an "L" at each corner, 20 px long and 3 px
    /// wide, in the selection colour, rotated with the element.
    static func appendCropMarks(_ el: ImageInfo, zoom z: Double, to ops: inout [RenderOp]) {
        ops.append(.save)
        ops.append(.translate(x: el.x + el.width / 2, y: el.y + el.height / 2))
        if el.angle != 0 { ops.append(.rotate(angle: el.angle, cx: 0, cy: 0)) }
        for m in cropMarks(width: el.width, height: el.height, zoom: z) {
            ops.append(.strokePath([.moveTo(x: m[0], y: m[1]), .lineTo(x: m[2], y: m[3]), .lineTo(x: m[4], y: m[5])],
                                   width: cropMarkWidth(zoom: z), color: accent, dash: []))
        }
        ops.append(.restore)
    }

    // MARK: - geometry (OverlayGeometry.kt)

    /// The segments that draw the snap lines, `(x1, y1, x2, y2)` in scene
    /// coordinates: upstream's `renderSnaps` (renderer/renderSnaps.ts), as
    /// `OverlayGeometry.snapLineSegments`. Points: a line through first and
    /// last and a 2 px cross at each point; pointer: a cross at the first
    /// and a line to the second; gap: the "equal gap" mark.
    public static func snapLineSegments(_ lines: [SnapLineRecord], zoom: Double) -> [(Double, Double, Double, Double)] {
        var out: [(Double, Double, Double, Double)] = []
        func line(_ ax: Double, _ ay: Double, _ bx: Double, _ by: Double) { out.append((ax, ay, bx, by)) }
        func cross(_ x: Double, _ y: Double) {
            let s = 2.0 / zoom
            line(x - s, y - s, x + s, y + s)
            line(x + s, y - s, x - s, y + s)
        }
        for l in lines {
            let pts = l.points
            guard let first = pts.first, let last = pts.last else { continue }
            switch l.kind {
            case .points:
                if pts.count > 1 { line(first.x, first.y, last.x, last.y) }
                for p in pts { cross(p.x, p.y) }
            case .pointer:
                cross(first.x, first.y)
                if pts.count > 1 { line(first.x, first.y, pts[1].x, pts[1].y) }
            default:
                guard pts.count > 1 else { continue }
                // renderGapSnapLine
                let from = first
                let to = pts[1]
                let full = 8.0 / zoom
                let half = full / 2
                let quarter = full / 4
                if l.direction == .horizontal {
                    let midX = (from.x + to.x) / 2
                    line(from.x, from.y - full, from.x, from.y + full)
                    line(midX - quarter, from.y - half, midX - quarter, from.y + half)
                    line(midX + quarter, from.y - half, midX + quarter, from.y + half)
                    line(to.x, to.y - full, to.x, to.y + full)
                    line(from.x, from.y, to.x, to.y)
                } else {
                    let midY = (from.y + to.y) / 2
                    line(from.x - full, from.y, from.x + full, from.y)
                    line(from.x - half, midY - quarter, from.x + half, midY - quarter)
                    line(from.x - half, midY + quarter, from.x + half, midY + quarter)
                    line(to.x - full, to.y, to.x + full, to.y)
                    line(from.x, from.y, to.x, to.y)
                }
            }
        }
        return out
    }

    /// The crop marks' stroke width in scene units: 3 px on screen.
    public static func cropMarkWidth(zoom: Double) -> Double { 3 / zoom }

    /// One "L" per corner (top left, top right, bottom right, bottom left),
    /// each three points `x0, y0, x1, y1, x2, y2` in the element's frame
    /// centred on its centre: 20 px arms, the corner outside the image by
    /// half the 3 px width (`OverlayGeometry.cropMarks`).
    public static func cropMarks(width: Double, height: Double, zoom: Double) -> [[Double]] {
        let lw = cropMarkWidth(zoom: zoom)
        let len = 20 / zoom
        let hw = width / 2
        let hh = height / 2
        return [(-1.0, -1.0), (1, -1), (1, 1), (-1, 1)].map { sx, sy in
            let x = sx * (hw + lw / 2)
            let y = sy * (hh + lw / 2)
            return [x, y - sy * len, x, y, x - sx * len, y]
        }
    }

    /// Where a cropped image's whole picture goes under the crop, in the
    /// element's frame centred on its centre (`OverlayGeometry.uncroppedRect`,
    /// upstream's `getUncroppedImageElement`); nil for an empty crop.
    public static func uncroppedRect(
        width: Double, height: Double, cropX: Double, cropY: Double, cropWidth: Double, cropHeight: Double,
        naturalWidth: Double, naturalHeight: Double
    ) -> (x: Double, y: Double, width: Double, height: Double)? {
        if cropWidth <= 0 || cropHeight <= 0 || naturalWidth <= 0 || naturalHeight <= 0 { return nil }
        let w = (width * naturalWidth) / cropWidth
        let h = (height * naturalHeight) / cropHeight
        return (-width / 2 - (cropX * w) / naturalWidth, -height / 2 - (cropY * h) / naturalHeight, w, h)
    }

    /// An axis-aligned rectangle between two corners.
    static func rectPath(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double) -> [PathCommand] {
        [.moveTo(x: x1, y: y1), .lineTo(x: x2, y: y1), .lineTo(x: x2, y: y2), .lineTo(x: x1, y: y2), .close]
    }

    /// A circle in four cubic Béziers, clockwise from the top.
    public static func circlePath(cx: Double, cy: Double, r: Double) -> [PathCommand] {
        let k = r * 0.5522847498307936
        return [
            .moveTo(x: cx, y: cy - r),
            .cubicTo(x1: cx + k, y1: cy - r, x2: cx + r, y2: cy - k, x: cx + r, y: cy),
            .cubicTo(x1: cx + r, y1: cy + k, x2: cx + k, y2: cy + r, x: cx, y: cy + r),
            .cubicTo(x1: cx - k, y1: cy + r, x2: cx - r, y2: cy + k, x: cx - r, y: cy),
            .cubicTo(x1: cx - r, y1: cy - k, x2: cx - k, y2: cy - r, x: cx, y: cy - r),
            .close,
        ]
    }
}
