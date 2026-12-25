import ExcalidrawCrossbuild
import Foundation

/// One drawing operation of a platform-neutral replay of a `DisplayList`:
/// what the Android `ExcalidrawCanvasRenderer` does to its `Canvas`, with
/// every decision (skips, colors, alignment, clips, dash normalization)
/// already taken, so that a backend (`CoreGraphicsRenderer`) maps each case
/// onto one or two calls of its graphics API.
///
/// Coordinates are those of the current transform. `save`/`restore` nest as
/// a canvas's do; `beginLayer`/`endLayer` nest inside one `save`/`restore`
/// pair and must be closed explicitly (CoreGraphics transparency layers are
/// not closed by a restore).
public enum RenderOp: Equatable {
    /// Fill the whole clip with a color (the list's background).
    case fillBackground(RGBA)
    case save
    case restore
    case translate(x: Double, y: Double)
    /// Rotate by `angle` radians (clockwise on a y-down canvas) about `(cx, cy)`.
    case rotate(angle: Double, cx: Double, cy: Double)
    /// Scale by `(sx, sy)` about `(cx, cy)`.
    case scale(sx: Double, sy: Double, cx: Double, cy: Double)
    /// Intersect the clip with a closed path (non-zero winding).
    case clipPath([PathCommand])
    case clipRect(x: Double, y: Double, width: Double, height: Double)
    /// Remove a rectangle from the clip.
    case clipOutRect(x: Double, y: Double, width: Double, height: Double)
    /// Open a group composited with `alpha` (`0...1`, from a byte) when closed.
    case beginLayer(alpha: Double)
    case endLayer
    case fillPath([PathCommand], rule: FillRule, color: RGBA)
    /// Stroke with round caps and miter joins (limit 4). `dash`: lengths,
    /// even in number, positive in sum; empty for a solid line.
    case strokePath([PathCommand], width: Double, color: RGBA, dash: [Double])
    /// One line of text, left edge at `x`, alphabetic baseline at `y`.
    case text(TextRun)
    /// An image of the scene's files; draw nothing if it isn't loaded.
    case image(ImageDraw)
}

public struct TextRun: Equatable {
    public var text: String
    /// Left edge (after alignment).
    public var x: Double
    /// Alphabetic baseline.
    public var y: Double
    /// CSS `font-family` list.
    public var fontFamily: String
    public var fontSize: Double
    public var color: RGBA
    /// Right-to-left text: lay it out right to left from `x + width`.
    public var rtl: Bool
}

public struct ImageDraw: Equatable {
    public var fileId: String
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double
    /// With a crop, draw only this region of the file, mapped onto the
    /// rectangle (and clip to it): `cropSourceRect` gives it in pixels.
    public var crop: ImageCrop?

    /// The region of an image `pixelWidth` × `pixelHeight` to draw, in its
    /// pixels: the crop (made on the natural size) scaled to the loaded
    /// image, unrounded; nil when it is empty (draw nothing), or the whole
    /// image without a crop. As in `ExcalidrawCanvasRenderer.drawImage`.
    public func cropSourceRect(pixelWidth: Double, pixelHeight: Double) -> (x: Double, y: Double, width: Double, height: Double)? {
        guard let c = crop else { return (0, 0, pixelWidth, pixelHeight) }
        let fx = c.naturalWidth > 0 ? pixelWidth / c.naturalWidth : 1
        let fy = c.naturalHeight > 0 ? pixelHeight / c.naturalHeight : 1
        let left = c.x * fx
        let top = c.y * fy
        let w = (c.x + c.width) * fx - left
        let h = (c.y + c.height) * fy - top
        return w > 0 && h > 0 ? (left, top, w, h) : nil
    }
}

/// The advance of `text` in the first available face of `fontFamily` (a CSS
/// list) at `fontSize`, falling back per character as the platform does.
public typealias TextMeasure = (_ text: String, _ fontFamily: String, _ fontSize: Double) -> Double

/// Turns a `DisplayList` into `RenderOp`s, following
/// `ExcalidrawCanvasRenderer.kt` (`draw`, `drawItemWith`, `drawPrimitives`
/// and the per-primitive functions) step by step; and the replay rules in
/// crates/excalidraw-crossbuild-ffi/src/render.rs. Dark mode is already applied by
/// `displayList(dark:viewport:)`; nothing here depends on it.
public struct DisplayListTranslator {
    /// Text advances (see `TextMeasure`).
    public var measure: TextMeasure
    /// Screen units (pt, CSS px) per scene unit of the view: frame-name
    /// labels keep their size on screen. Android: `viewScale / screenDensity`.
    public var zoom: Double

    public init(zoom: Double = 1, measure: @escaping TextMeasure) {
        self.zoom = zoom
        self.measure = measure
    }

    /// The operations painting `list`; with `drawBackground`, a fill with
    /// its background color (white if it doesn't parse) first.
    public func operations(_ list: DisplayList, drawBackground: Bool = true) -> [RenderOp] {
        var ops: [RenderOp] = []
        if drawBackground { ops.append(.fillBackground(CssColor.parse(list.backgroundColor, fallback: .white))) }
        for item in list.items { append(item, to: &ops) }
        return ops
    }

    /// The operations painting one item: its frame clip (scene
    /// coordinates), transform, clip-out (local), opacity layer, primitives.
    public func append(_ item: DisplayItem, to ops: inout [RenderOp]) {
        if item.opacity <= 0 { return }
        ops.append(.save)
        if let clip = item.frameClip { ops.append(.clipPath(frameClipPath(clip))) }
        let t = item.transform
        ops.append(.translate(x: t.x, y: t.y))
        if t.angle != 0 { ops.append(.rotate(angle: t.angle, cx: t.cx, cy: t.cy)) }
        if let c = item.clipOut {
            ops.append(.clipOutRect(x: c.x, y: c.y, width: c.width, height: c.height))
        }
        let layer = item.opacity < 1
        if layer { ops.append(.beginLayer(alpha: Double(byte(item.opacity * 255)) / 255)) }
        appendPrimitives(item.primitives, to: &ops)
        if layer { ops.append(.endLayer) }
        ops.append(.restore)
    }

    /// Primitives in local coordinates.
    public func appendPrimitives(_ primitives: [DrawPrimitive], to ops: inout [RenderOp]) {
        for p in primitives {
            switch p {
            case let .path(commands, stroke, fill, clip):
                appendPath(commands, stroke: stroke, fill: fill, clip: clip, to: &ops)
            case let .text(text, x, y, fontFamily, fontSize, color, anchor, rtl):
                appendText(text, x: x, y: y, fontFamily: fontFamily, fontSize: fontSize, color: color,
                           anchor: anchor, rtl: rtl, to: &ops)
            case let .image(fileId, x, y, width, height, crop, scaleX, scaleY, cornerRadius):
                ops.append(.save)
                if cornerRadius > 0 {
                    ops.append(.clipPath(roundRectPath(x: x, y: y, width: width, height: height, radius: cornerRadius)))
                }
                if scaleX != 1 || scaleY != 1 {
                    ops.append(.scale(sx: scaleX, sy: scaleY, cx: x + width / 2, cy: y + height / 2))
                }
                ops.append(.image(ImageDraw(fileId: fileId, x: x, y: y, width: width, height: height, crop: crop)))
                ops.append(.restore)
            case let .frameName(text, x, y, maxWidth, fontFamily, fontSize, lineHeight, offsetY, baseline, color):
                appendFrameName(text, x: x, y: y, maxWidth: maxWidth, fontFamily: fontFamily, fontSize: fontSize,
                                lineHeight: lineHeight, offsetY: offsetY, baseline: baseline, color: color, to: &ops)
            }
        }
    }

    private func appendPath(
        _ commands: [PathCommand], stroke: DrawStroke?, fill: DrawFill?, clip: [PathCommand]?,
        to ops: inout [RenderOp]
    ) {
        if let clip {
            ops.append(.save)
            ops.append(.clipPath(clip))
        }
        if let f = fill {
            let color = withAlpha(CssColor.parse(f.color), f.alpha)
            if color.alphaByte != 0 { ops.append(.fillPath(commands, rule: f.rule, color: color)) }
        }
        if let s = stroke {
            let color = withAlpha(CssColor.parse(s.color), s.alpha)
            if color.alphaByte != 0 && s.width > 0 {
                ops.append(.strokePath(commands, width: s.width, color: color, dash: normalizedDash(s.dash)))
            }
        }
        if clip != nil { ops.append(.restore) }
    }

    private func appendText(
        _ text: String, x: Double, y: Double, fontFamily: String, fontSize: Double, color: String,
        anchor: TextAnchor, rtl: Bool, to ops: inout [RenderOp]
    ) {
        if text.isEmpty { return }
        let total = measure(text, fontFamily, fontSize)
        // SVG text-anchor is relative to the writing direction: for
        // right-to-left text, "start" is the right edge and "end" the left.
        let left: Double
        switch anchor {
        case .middle: left = x - total / 2
        case .start: left = rtl ? x - total : x
        case .end: left = rtl ? x : x - total
        }
        ops.append(.text(TextRun(text: text, x: left, y: y, fontFamily: fontFamily, fontSize: fontSize,
                                 color: CssColor.parse(color), rtl: rtl)))
    }

    /// A frame's name label, in screen units at the anchor: unrotated by
    /// the view, constant in size whatever the zoom.
    private func appendFrameName(
        _ text: String, x: Double, y: Double, maxWidth: Double, fontFamily: String, fontSize: Double,
        lineHeight: Double, offsetY: Double, baseline: Double, color: String, to ops: inout [RenderOp]
    ) {
        guard zoom > 0, zoom.isFinite else { return }
        let boxWidth = maxWidth * zoom
        let top = -offsetY - lineHeight
        guard boxWidth > 0, lineHeight > 0 else { return }
        ops.append(.save)
        ops.append(.translate(x: x, y: y))
        // local units to screen units
        ops.append(.scale(sx: 1 / zoom, sy: 1 / zoom, cx: 0, cy: 0))
        ops.append(.clipRect(x: 0, y: top, width: boxWidth, height: lineHeight))
        if !text.isEmpty {
            let shown = fitFrameName(text, maxWidth: boxWidth) { measure($0, fontFamily, fontSize) }
            ops.append(.text(TextRun(text: shown, x: 0, y: top + baseline, fontFamily: fontFamily,
                                     fontSize: fontSize, color: CssColor.parse(color), rtl: false)))
        }
        ops.append(.restore)
    }
}

/// Kotlin's `roundToInt` then `coerceIn(0, 255)`.
func byte(_ v: Double) -> Int {
    if v.isNaN { return 0 }
    return Int(min(max((v + 0.5).rounded(.down), 0), 255))
}

/// `color` with its alpha multiplied by `alpha` (clamped to `0...1`), as a byte.
func withAlpha(_ color: RGBA, _ alpha: Double) -> RGBA {
    var c = color
    let a = Double(color.alphaByte) * min(max(alpha, 0), 1)
    c.alpha = Double(byte(a)) / 255
    return c
}

/// Canvas `setLineDash` semantics: an odd list is repeated; an invalid or
/// all-zero list draws solid (empty).
public func normalizedDash(_ dash: [Double]) -> [Double] {
    if dash.isEmpty || dash.contains(where: { $0 < 0 || !$0.isFinite }) || dash.reduce(0, +) <= 0 { return [] }
    return dash.count % 2 == 1 ? dash + dash : dash
}

/// A rectangle with corners rounded by `radius` (clamped to half the
/// shorter side, as Skia's `addRoundRect` does for a uniform radius),
/// clockwise from the top-left, in cubic Béziers.
public func roundRectPath(x: Double, y: Double, width: Double, height: Double, radius: Double) -> [PathCommand] {
    let r = min(radius, width / 2, height / 2)
    let right = x + width
    let bottom = y + height
    if !(r > 0) {
        return [.moveTo(x: x, y: y), .lineTo(x: right, y: y), .lineTo(x: right, y: bottom), .lineTo(x: x, y: bottom), .close]
    }
    let k = r * 0.5522847498307936
    return [
        .moveTo(x: x + r, y: y),
        .lineTo(x: right - r, y: y),
        .cubicTo(x1: right - r + k, y1: y, x2: right, y2: y + r - k, x: right, y: y + r),
        .lineTo(x: right, y: bottom - r),
        .cubicTo(x1: right, y1: bottom - r + k, x2: right - r + k, y2: bottom, x: right - r, y: bottom),
        .lineTo(x: x + r, y: bottom),
        .cubicTo(x1: x + r - k, y1: bottom, x2: x, y2: bottom - r + k, x: x, y: bottom - r),
        .lineTo(x: x, y: y + r),
        .cubicTo(x1: x, y1: y + r - k, x2: x + r - k, y2: y, x: x + r, y: y),
        .close,
    ]
}

/// The frame's rounded rectangle, rotated about its center, in scene
/// coordinates (`ExcalidrawCanvasRenderer.frameClipPath`).
public func frameClipPath(_ c: FrameClip) -> [PathCommand] {
    let path = roundRectPath(x: c.x, y: c.y, width: c.width, height: c.height, radius: c.radius)
    if c.angle == 0 { return path }
    let cx = c.x + c.width / 2
    let cy = c.y + c.height / 2
    let cosA = cos(c.angle)
    let sinA = sin(c.angle)
    func rot(_ px: Double, _ py: Double) -> (Double, Double) {
        let dx = px - cx
        let dy = py - cy
        return (cx + dx * cosA - dy * sinA, cy + dx * sinA + dy * cosA)
    }
    return path.map { cmd in
        switch cmd {
        case let .moveTo(x, y):
            let p = rot(x, y)
            return .moveTo(x: p.0, y: p.1)
        case let .lineTo(x, y):
            let p = rot(x, y)
            return .lineTo(x: p.0, y: p.1)
        case let .cubicTo(x1, y1, x2, y2, x, y):
            let a = rot(x1, y1)
            let b = rot(x2, y2)
            let p = rot(x, y)
            return .cubicTo(x1: a.0, y1: a.1, x2: b.0, y2: b.1, x: p.0, y: p.1)
        case let .quadTo(x1, y1, x, y):
            let a = rot(x1, y1)
            let p = rot(x, y)
            return .quadTo(x1: a.0, y1: a.1, x: p.0, y: p.1)
        case .close:
            return .close
        }
    }
}
