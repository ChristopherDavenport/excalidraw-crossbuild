// Compiled by the macOS CI (.github/workflows/swift.yml), but NO TEST RUNS IT
// yet: it builds only where CoreGraphics exists, and was written on Linux.
//
// The CoreGraphics backend of `DisplayListTranslator`: a mechanical mapping
// of each `RenderOp` onto a `CGContext`. The context must be y-down (UIKit's
// `UIGraphicsGetCurrentContext()` in `draw(_:)`, or a flipped bitmap
// context), with the view transform (scene to points) already applied.
//
// Text uses the bundled Excalidraw fonts (`BundledFonts`, AppleResources.swift,
// registered on first use), else the font named first in the CSS family
// list, with CoreText's fallback. Images: `SceneImages(document:).image`.
#if canImport(CoreGraphics) && canImport(CoreText)
import CoreGraphics
import CoreText
import ExcalidrawMobile
import Foundation

public final class CoreGraphicsRenderer {
    /// The decoded image of a scene file, or nil while it isn't loaded.
    public var images: (String) -> CGImage?

    public init(images: @escaping (String) -> CGImage? = { _ in nil }) {
        self.images = images
    }

    /// A translator measuring text with CoreText as `draw` lays it out.
    public func translator(zoom: Double) -> DisplayListTranslator {
        DisplayListTranslator(zoom: zoom) { text, family, size in
            let line = Self.line(text, family: family, size: size, color: Self.cg(.black))
            return Double(CTLineGetTypographicBounds(line, nil, nil, nil))
        }
    }

    /// Paints `list` onto `ctx`; `zoom` is points per scene unit of the view.
    public func draw(_ ctx: CGContext, list: DisplayList, zoom: Double, drawBackground: Bool = true) {
        replay(translator(zoom: zoom).operations(list, drawBackground: drawBackground), in: ctx)
    }

    public func replay(_ ops: [RenderOp], in ctx: CGContext) {
        for op in ops { apply(op, ctx) }
    }

    private func apply(_ op: RenderOp, _ ctx: CGContext) {
        switch op {
        case let .fillBackground(c):
            ctx.setFillColor(Self.cg(c))
            ctx.fill(ctx.boundingBoxOfClipPath)
        case .save:
            ctx.saveGState()
        case .restore:
            ctx.restoreGState()
        case let .translate(x, y):
            ctx.translateBy(x: x, y: y)
        case let .rotate(angle, cx, cy):
            ctx.translateBy(x: cx, y: cy)
            ctx.rotate(by: angle)
            ctx.translateBy(x: -cx, y: -cy)
        case let .scale(sx, sy, cx, cy):
            ctx.translateBy(x: cx, y: cy)
            ctx.scaleBy(x: sx, y: sy)
            ctx.translateBy(x: -cx, y: -cy)
        case let .clipPath(commands):
            ctx.addPath(Self.path(commands))
            ctx.clip(using: .winding)
        case let .clipRect(x, y, w, h):
            ctx.clip(to: CGRect(x: x, y: y, width: w, height: h))
        case let .clipOutRect(x, y, w, h):
            let r = CGRect(x: x, y: y, width: w, height: h)
            ctx.addRect(ctx.boundingBoxOfClipPath.union(r))
            ctx.addRect(r)
            ctx.clip(using: .evenOdd)
        case let .beginLayer(alpha):
            ctx.setAlpha(alpha)
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            ctx.setAlpha(1)
        case .endLayer:
            ctx.endTransparencyLayer()
        case let .fillPath(commands, rule, color):
            ctx.addPath(Self.path(commands))
            ctx.setFillColor(Self.cg(color))
            ctx.fillPath(using: rule == .evenOdd ? .evenOdd : .winding)
        case let .strokePath(commands, width, color, dash):
            ctx.addPath(Self.path(commands))
            ctx.setStrokeColor(Self.cg(color))
            ctx.setLineWidth(width)
            ctx.setLineCap(.round)
            ctx.setLineJoin(.miter)
            ctx.setMiterLimit(4)
            ctx.setLineDash(phase: 0, lengths: dash.map { CGFloat($0) })
            ctx.strokePath()
        case let .text(run):
            drawText(run, ctx)
        case let .image(image):
            drawImage(image, ctx)
        }
    }

    private func drawText(_ run: TextRun, _ ctx: CGContext) {
        let line = Self.line(run.text, family: run.fontFamily, size: run.fontSize, color: Self.cg(run.color))
        ctx.saveGState()
        // CoreText draws y-up: flip the glyphs in this y-down context
        ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        ctx.textPosition = CGPoint(x: run.x, y: run.y)
        CTLineDraw(line, ctx)
        ctx.restoreGState()
    }

    private func drawImage(_ d: ImageDraw, _ ctx: CGContext) {
        guard let img = images(d.fileId) else { return }
        guard let src = d.cropSourceRect(pixelWidth: Double(img.width), pixelHeight: Double(img.height)) else { return }
        let dst = CGRect(x: d.x, y: d.y, width: d.width, height: d.height)
        let sx = d.width / src.width
        let sy = d.height / src.height
        // the whole image placed so that `src` falls on `dst`
        let full = CGRect(x: d.x - src.x * sx, y: d.y - src.y * sy,
                          width: Double(img.width) * sx, height: Double(img.height) * sy)
        ctx.saveGState()
        if d.crop != nil { ctx.clip(to: dst) }
        ctx.interpolationQuality = .high
        // CGContext.draw puts the image's first row at the bottom: flip
        ctx.translateBy(x: 0, y: full.maxY + full.minY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(img, in: full)
        ctx.restoreGState()
    }

    static func path(_ commands: [PathCommand]) -> CGPath {
        let p = CGMutablePath()
        for c in commands {
            switch c {
            case let .moveTo(x, y): p.move(to: CGPoint(x: x, y: y))
            case let .lineTo(x, y): p.addLine(to: CGPoint(x: x, y: y))
            case let .cubicTo(x1, y1, x2, y2, x, y):
                p.addCurve(to: CGPoint(x: x, y: y), control1: CGPoint(x: x1, y: y1), control2: CGPoint(x: x2, y: y2))
            case let .quadTo(x1, y1, x, y):
                p.addQuadCurve(to: CGPoint(x: x, y: y), control: CGPoint(x: x1, y: y1))
            case .close: p.closeSubpath()
            }
        }
        return p
    }

    static func cg(_ c: RGBA) -> CGColor {
        CGColor(srgbRed: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
    }

    /// The first family of a CSS `font-family` list, unquoted.
    static func firstFamily(_ css: String) -> String {
        let first = css.split(separator: ",").first.map(String.init) ?? ""
        return first.trimmingCharacters(in: CharacterSet(charactersIn: "\"' ").union(.whitespaces))
    }

    static func line(_ text: String, family: String, size: Double, color: CGColor) -> CTLine {
        let font = BundledFonts.font(css: family, size: size)
        let attrs: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        ]
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attrs))
    }
}
#endif
