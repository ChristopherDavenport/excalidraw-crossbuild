// Paints with `CoreGraphicsRenderer` into a bitmap and looks at the pixels.
// Apple platforms only: it runs in CI (.github/workflows/swift.yml).
#if canImport(CoreGraphics) && canImport(CoreText) && canImport(ImageIO)
import CoreGraphics
import CoreText
import ExcalidrawMobile
@testable import ExcalidrawMobileRendering
import ImageIO
import XCTest

/// An sRGB bitmap whose context is y-down, as UIKit's are.
final class Bitmap {
    let width: Int
    let height: Int
    let ctx: CGContext

    init(_ width: Int, _ height: Int) {
        self.width = width
        self.height = height
        ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: 1, y: -1)
    }

    /// Red, green, blue at (x, y), from the top left.
    func rgb(_ x: Int, _ y: Int) -> [Int] {
        let p = ctx.data!.assumingMemoryBound(to: UInt8.self) + y * ctx.bytesPerRow + x * 4
        return [Int(p[0]), Int(p[1]), Int(p[2])]
    }

    func isInk(_ x: Int, _ y: Int) -> Bool { rgb(x, y).reduce(0, +) < 3 * 128 }

    /// The box around the dark pixels; `maxX` and `maxY` are exclusive.
    func inkBox() -> (minX: Int, minY: Int, maxX: Int, maxY: Int)? {
        var box: (minX: Int, minY: Int, maxX: Int, maxY: Int)?
        for y in 0..<height {
            for x in 0..<width where isInk(x, y) {
                let b = box ?? (x, y, x + 1, y + 1)
                box = (min(b.minX, x), min(b.minY, y), max(b.maxX, x + 1), max(b.maxY, y + 1))
            }
        }
        return box
    }
}

func assertColor(_ expected: [Int], _ b: Bitmap, _ x: Int, _ y: Int, _ message: String = "",
                 file: StaticString = #filePath, line: UInt = #line) {
    let got = b.rgb(x, y)
    XCTAssertTrue(zip(expected, got).allSatisfy { abs($0 - $1) <= 3 },
                  "(\(x), \(y)) is \(got), not \(expected). \(message)", file: file, line: line)
}

let red = [255, 0, 0], green = [0, 255, 0], blue = [0, 0, 255], yellow = [255, 255, 0], white = [255, 255, 255]

/// A 40×40 PNG: red and green above, blue and yellow below.
func quadrantsPng() throws -> Data {
    let b = Bitmap(40, 40)
    for (x, y, c) in [(0, 0, red), (20, 0, green), (0, 20, blue), (20, 20, yellow)] {
        b.ctx.setFillColor(CGColor(srgbRed: CGFloat(c[0]) / 255, green: CGFloat(c[1]) / 255, blue: CGFloat(c[2]) / 255, alpha: 1))
        b.ctx.fill(CGRect(x: x, y: y, width: 20, height: 20))
    }
    let data = NSMutableData()
    let out = try XCTUnwrap(CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil))
    CGImageDestinationAddImage(out, try XCTUnwrap(b.ctx.makeImage()), nil)
    XCTAssertTrue(CGImageDestinationFinalize(out))
    return data as Data
}

final class CoreGraphicsRendererTests: XCTestCase {
    private func paint(_ doc: ExcalidrawDocument, _ width: Int = 100, _ height: Int = 100) -> Bitmap {
        let b = Bitmap(width, height)
        let images = SceneImages(document: doc)
        CoreGraphicsRenderer(images: { images.image($0) }).draw(b.ctx, list: doc.displayList(dark: false, viewport: nil), zoom: 1)
        return b
    }

    private func replay(_ ops: [RenderOp]) -> Bitmap {
        let b = Bitmap(100, 100)
        CoreGraphicsRenderer().replay([.fillBackground(.white)] + ops, in: b.ctx)
        return b
    }

    private func box(_ x: Double, _ y: Double, _ w: Double, _ h: Double) -> [PathCommand] {
        roundRectPath(x: x, y: y, width: w, height: h, radius: 0)
    }

    private let redInk = RGBA(r: 255, g: 0, b: 0)

    // ---- shapes ----

    func testShapesOpacityAndBackground() throws {
        let doc = ExcalidrawDocument.newEmpty()
        try DrawingScenes.rectangle(doc, x: 10, y: 10, width: 30, height: 20, color: "#ff0000")
        try DrawingScenes.rectangle(doc, x: 60, y: 60, width: 30, height: 30, color: "#0000ff", opacity: 50)
        let b = paint(doc)
        assertColor(white, b, 2, 2, "background")
        assertColor(red, b, 25, 20)
        assertColor(white, b, 25, 80, "not mirrored")
        assertColor([127, 127, 255], b, 75, 75, "half opacity over white")
    }

    func testFramesClipTheirChildren() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let frame = try doc.createElement(elementType: "frame", optsJson: #"{"x":10,"y":30,"width":50,"height":50}"#)
        let child = try DrawingScenes.rectangle(doc, x: 30, y: 40, width: 60, height: 20, color: "#ff0000")
        _ = try doc.updateElement(id: child, updatesJson: "{\"frameId\":\"\(frame)\"}")
        let b = paint(doc)
        assertColor(red, b, 45, 50, "inside the frame")
        assertColor(white, b, 75, 50, "outside the frame")
    }

    func testPathOperations() {
        // a layer's shapes are blended once, as a group
        let layer = replay([
            .save, .beginLayer(alpha: 0.5), .fillPath(box(10, 10, 50, 50), rule: .nonZero, color: redInk),
            .fillPath(box(30, 30, 50, 50), rule: .nonZero, color: redInk), .endLayer, .restore,
            .fillPath(box(90, 90, 10, 10), rule: .nonZero, color: redInk),
        ])
        assertColor([255, 127, 127], layer, 20, 20)
        assertColor([255, 127, 127], layer, 45, 45, "the overlap")
        assertColor(red, layer, 95, 95, "after the layer")

        let nested = box(10, 10, 80, 80) + box(30, 30, 40, 40)
        assertColor(white, replay([.fillPath(nested, rule: .evenOdd, color: redInk)]), 50, 50)
        assertColor(red, replay([.fillPath(nested, rule: .nonZero, color: redInk)]), 50, 50)

        let hole = replay([.save, .clipOutRect(x: 40, y: 40, width: 20, height: 20),
                           .fillPath(box(0, 0, 100, 100), rule: .nonZero, color: redInk), .restore])
        assertColor(white, hole, 50, 50, "clipped out")
        assertColor(red, hole, 20, 50)

        // 10 on, 30 off; the round caps reach 5 further
        let dashed = replay([.strokePath([.moveTo(x: 10, y: 50), .lineTo(x: 90, y: 50)], width: 10, color: redInk, dash: [10, 30])])
        assertColor(red, dashed, 15, 50)
        assertColor(white, dashed, 35, 50, "between the dashes")
        assertColor(red, dashed, 55, 50)
    }

    // ---- images ----

    func testImagesAreUpright() throws {
        let doc = ExcalidrawDocument.newEmpty()
        _ = try DrawingScenes.image(doc, png: try quadrantsPng(), x: 10, y: 10, width: 80, height: 80)
        let b = paint(doc)
        assertColor(white, b, 5, 5)
        assertColor(red, b, 30, 30)
        assertColor(green, b, 70, 30)
        assertColor(blue, b, 30, 70)
        assertColor(yellow, b, 70, 70)
    }

    func testImagesCropFlipAndRotate() throws {
        let png = try quadrantsPng()
        var doc = ExcalidrawDocument.newEmpty()
        // the right half, green over yellow, fills the rectangle and no more
        _ = try DrawingScenes.image(doc, png: png, x: 50, y: 10, width: 40, height: 80, updates: DrawingScenes.rightHalf)
        var b = paint(doc)
        assertColor(green, b, 55, 30)
        assertColor(green, b, 85, 30)
        assertColor(yellow, b, 70, 70)
        assertColor(white, b, 30, 30, "the cropped-away half")

        doc = ExcalidrawDocument.newEmpty()
        _ = try DrawingScenes.image(doc, png: png, x: 10, y: 10, width: 80, height: 80, updates: #""scale":[-1,1]"#)
        b = paint(doc)
        assertColor(green, b, 30, 30, "mirrored")
        assertColor(yellow, b, 30, 70, "mirrored")

        // a quarter turn clockwise: the top left goes to the top right
        doc = ExcalidrawDocument.newEmpty()
        _ = try DrawingScenes.image(doc, png: png, x: 10, y: 10, width: 80, height: 80, updates: "\"angle\":\(Double.pi / 2)")
        b = paint(doc)
        assertColor(red, b, 70, 30, "turned")
        assertColor(blue, b, 30, 30, "turned")
    }

    func testAnImageThatDoesNotDecodeIsSkipped() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let images = SceneImages(document: doc)
        XCTAssertNil(images.image("missing"))
        XCTAssertNil(images.image(doc.addFile(mimeType: "image/png", bytes: Data([1, 2, 3]))))
        let id = doc.addFile(mimeType: "image/png", bytes: try quadrantsPng())
        XCTAssertEqual(40, images.image(id)?.width)
        XCTAssertTrue(images.image(id) === images.image(id), "decoded once")
        assertColor(white, replay([.image(ImageDraw(fileId: "missing", x: 0, y: 0, width: 50, height: 50, crop: nil))]), 20, 20)
    }

    // ---- text ----

    func testTextIsUprightOnItsBaseline() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let id = try DrawingScenes.text(doc, "L", x: 20, y: 10, size: 100, family: 9)
        let b = paint(doc, 120, 150)
        let ink = try XCTUnwrap(b.inkBox(), "nothing drawn")
        XCTAssertEqual(try DrawingScenes.run(doc, id).baseline, Double(ink.maxY), accuracy: 2, "stands on the baseline")
        XCTAssertGreaterThan(ink.maxY - ink.minY, 50)
        XCTAssertTrue(b.isInk(ink.minX + 3, ink.minY + 3), "the stem's top")
        XCTAssertFalse(b.isInk(ink.maxX - 4, ink.minY + 3), "nothing at the top right")
        XCTAssertTrue(b.isInk(ink.maxX - 4, ink.maxY - 4), "the foot")
    }

    /// The names of the fonts CoreText draws `text` with.
    private func fontsDrawing(_ text: String, css: String) -> Set<String> {
        let line = CoreGraphicsRenderer.line(text, family: css, size: 40, color: CGColor(gray: 0, alpha: 1))
        let runs = CTLineGetGlyphRuns(line) as! [CTRun]
        return Set(runs.map { run in
            let attrs = CTRunGetAttributes(run) as! [String: Any]
            return CTFontCopyPostScriptName(attrs[kCTFontAttributeName as String] as! CTFont) as String
        })
    }

    /// Each family draws with the bundled face the layout was measured
    /// with, not a system font, and so as wide as the document measured.
    func testTextUsesTheBundledFonts() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let measure = CoreGraphicsRenderer().translator(zoom: 1).measure
        let cases: [(Int, String, String)] = [
            (1, "Hamburg", "Virgil-Regular"),
            (3, "Hamburg", "ExcalidrawMobileCode-Regular"),
            (5, "Hamburg", "Excalifont-Regular"),
            (5, "Привет", "Excalifont-Regular"),
            (5, "Hi Привет", "Excalifont-Regular"),
            (5, "cafe\u{301}", "Excalifont-Regular"),
            (6, "Hamburg", "NunitoExtraLight-Medium"),
            (6, "Привет", "NunitoExtraLight-Medium"),
            (7, "Hamburg", "ExcalidrawMobileHeading-Regular"),
            (8, "Hamburg", "ComicShanns-Regular"),
            (9, "Hamburg", "LiberationSans"),
        ]
        for (family, text, postScript) in cases {
            let id = try DrawingScenes.text(doc, text, size: 40, family: family)
            let css = try DrawingScenes.run(doc, id).family
            XCTAssertEqual([postScript], fontsDrawing(text, css: css), "\(css): \(text)")
            XCTAssertEqual(try DrawingScenes.number(doc, id, "width"), measure(text, css, 40), accuracy: 1, "\(css): \(text)")
        }
    }

    func testTextOutsideTheBundledFontsFallsBack() {
        let css = "Excalifont, sans-serif"
        XCTAssertEqual(["Excalifont-Regular"], fontsDrawing("cafe\u{301}", css: css), "a letter and its accent")
        let mixed = fontsDrawing("a\u{1F600}b", css: css)
        XCTAssertEqual(2, mixed.count, "\(mixed)")
        XCTAssertTrue(mixed.contains("Excalifont-Regular"), "\(mixed)")
        XCTAssertEqual(["Helvetica"], fontsDrawing("Hamburg", css: "Helvetica, sans-serif"))
        XCTAssertEqual([], fontsDrawing("", css: css))
    }

    /// A text field has one font: its other faces come by cascading.
    func testATextFieldsFontCascadesToTheOtherFaces() {
        let font = BundledFonts.font(css: "Excalifont, sans-serif", size: 20)
        XCTAssertEqual("Excalifont-Regular", CTFontCopyPostScriptName(font) as String)
        for text in ["Hamburg", "Привет"] {
            let used = CTFontCreateForString(font, text as CFString, CFRange(location: 0, length: text.utf16.count))
            XCTAssertEqual("Excalifont-Regular", CTFontCopyPostScriptName(used) as String, text)
        }
    }
}
#endif
