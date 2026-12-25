import ExcalidrawCrossbuild
@testable import ExcalidrawCrossbuildUI
import XCTest

/// Every UTF-16 unit 10 wide, as upstream's test measurer.
private func tenPerUnit(_ text: String, _: String, _: Double) -> Double { Double(text.utf16.count * 10) }

final class CssColorTests: XCTestCase {
    func testHex() {
        XCTAssertEqual(RGBA(r: 0x1e, g: 0x1e, b: 0x1e), CssColor.parse("#1e1e1e"))
        XCTAssertEqual(RGBA(r: 0xff, g: 0x00, b: 0x33, a: 0x80), CssColor.parse("#FF003380"))
        XCTAssertEqual(RGBA(r: 0xaa, g: 0xbb, b: 0xcc), CssColor.parse("  #abc "))
        XCTAssertEqual(RGBA(r: 0xaa, g: 0xbb, b: 0xcc, a: 0xdd), CssColor.parse("#abcd"))
        XCTAssertNil(CssColor.parseOrNil("#abcde"))
        XCTAssertNil(CssColor.parseOrNil("#ggg"))
        XCTAssertNil(CssColor.parseOrNil("#"))
    }

    func testFunctions() {
        XCTAssertEqual(RGBA(r: 255, g: 128, b: 0), CssColor.parse("rgb(255, 128, 0)"))
        XCTAssertEqual(RGBA(r: 255, g: 0, b: 0, a: 128), CssColor.parse("rgba(255,0,0,0.5)"))
        // 50 × 2.55 is 127.4999… in doubles, as in the Kotlin original
        XCTAssertEqual(RGBA(r: 255, g: 0, b: 0, a: 127), CssColor.parse("rgb(100% 0% 0% / 50%)"))
        XCTAssertEqual(RGBA(r: 255, g: 0, b: 0), CssColor.parse("rgb(300, -5, 0)"), "clamped")
        XCTAssertEqual(RGBA(r: 255, g: 0, b: 0), CssColor.parse("hsl(0, 100%, 50%)"))
        XCTAssertEqual(RGBA(r: 0, g: 255, b: 0), CssColor.parse("hsl(120deg 100% 50%)"))
        XCTAssertEqual(RGBA(r: 255, g: 0, b: 255), CssColor.parse("hsl(-60, 100%, 50%)"))
        XCTAssertNil(CssColor.parseOrNil("rgb(1, 2)"))
        XCTAssertNil(CssColor.parseOrNil("foo(1, 2, 3)"))
    }

    func testNamesAndFallback() {
        XCTAssertEqual(RGBA(r: 0, g: 128, b: 0), CssColor.parse("green"), "CSS green, not Android's")
        XCTAssertEqual(RGBA(r: 0x66, g: 0x33, b: 0x99), CssColor.parse("RebeccaPurple"))
        XCTAssertEqual(.transparent, CssColor.parse("transparent"))
        XCTAssertEqual(.black, CssColor.parse("nonsense"))
        XCTAssertEqual(.white, CssColor.parse("", fallback: .white))
    }
}

final class FrameNameTextTests: XCTestCase {
    private let measure: (String) -> Double = { Double($0.utf16.count * 10) }

    func testFitsUnchanged() {
        XCTAssertEqual("Frame", fitFrameName("Frame", maxWidth: 50, measure: measure))
        XCTAssertEqual("", fitFrameName("", maxWidth: 0, measure: measure))
    }

    func testLongestPrefixWithEllipsis() {
        XCTAssertEqual("Fra…", fitFrameName("Frame name", maxWidth: 45, measure: measure))
        XCTAssertEqual("F…", fitFrameName("Frame name", maxWidth: 20, measure: measure))
    }

    func testOnlyEllipsisWhenNothingFits() {
        XCTAssertEqual("…", fitFrameName("Frame", maxWidth: 15, measure: measure))
        XCTAssertEqual("…", fitFrameName("Frame", maxWidth: 0, measure: measure))
    }

    func testCutsWholeGraphemes() {
        let text = "e\u{0301}\u{1F600}xyz"
        XCTAssertEqual("e\u{0301}…", fitFrameName(text, maxWidth: 35, measure: measure))
        XCTAssertEqual("…", fitFrameName(text, maxWidth: 25, measure: measure))
        XCTAssertEqual("e\u{0301}\u{1F600}…", fitFrameName(text, maxWidth: 55, measure: measure))
    }
}

final class RenderOperationTests: XCTestCase {
    private func paths(_ p: DrawPrimitive) -> [PathCommand] {
        guard case let .path(commands, _, _, _) = p else { XCTFail("not a path: \(p)"); return [] }
        return commands
    }

    /// A rectangle (50% opacity, solid fill) labelled "hi", a frame named
    /// "My frame" with an ellipse in it, and an image: each item's
    /// operations, in `ExcalidrawCanvasRenderer`'s order. Frame names come
    /// after every element.
    func testSceneOperations() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let rect = try doc.createElement(elementType: "rectangle", optsJson: ##"{"x":0,"y":0,"width":100,"height":60,"backgroundColor":"#ffc9c9","fillStyle":"solid","opacity":50}"##)
        let text = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"hi"}"#)
        XCTAssertTrue(doc.bindText(containerId: rect, textId: text))
        let frame = try doc.createElement(elementType: "frame", optsJson: #"{"x":200,"y":0,"width":300,"height":200,"name":"My frame"}"#)
        let child = try doc.createElement(elementType: "ellipse", optsJson: #"{"x":250,"y":50,"width":50,"height":50}"#)
        _ = try doc.updateElement(id: child, updatesJson: "{\"frameId\":\"\(frame)\"}")
        // a 4×2 PNG header is enough for the library to size it
        let png = Data([
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 4, 0, 0, 0, 2, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ] as [UInt8])
        let image = try XCTUnwrap(try doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: png)], x: 0, y: 400).first)

        let list = doc.displayList(dark: false, viewport: nil)
        XCTAssertEqual([rect, text, frame, child, image, frame], list.items.map(\.elementId))
        let tr = DisplayListTranslator(zoom: 2, measure: tenPerUnit)
        XCTAssertEqual(.fillBackground(.white), tr.operations(list).first)
        XCTAssertEqual(tr.operations(list, drawBackground: false).count + 1, tr.operations(list).count)
        func ops(_ i: Int) -> [RenderOp] {
            var out: [RenderOp] = []
            tr.append(list.items[i], to: &out)
            return out
        }
        let items = list.items

        // rectangle: an opacity layer (50% as a byte) around fill then stroke
        let r = items[0].primitives
        XCTAssertEqual(2, r.count)
        guard case let .path(_, _, fill?, _) = r[0], case let .path(_, stroke?, _, _) = r[1] else {
            return XCTFail("rectangle: \(r)")
        }
        XCTAssertEqual([
            .save, .translate(x: 0, y: 0), .beginLayer(alpha: 128.0 / 255),
            .fillPath(paths(r[0]), rule: fill.rule, color: CssColor.parse("#ffc9c9")),
            .strokePath(paths(r[1]), width: stroke.width, color: CssColor.parse(stroke.color), dash: []),
            .endLayer, .restore,
        ], ops(0))

        // label: "hi" centered on its x, 20 wide by the measure
        guard case let .text(_, x, y, family, size, _, anchor, _) = try XCTUnwrap(items[1].primitives.first) else {
            return XCTFail("label: \(items[1].primitives)")
        }
        XCTAssertEqual(.middle, anchor)
        let t = items[1].transform
        XCTAssertEqual([
            .save, .translate(x: t.x, y: t.y),
            .text(TextRun(text: "hi", x: x - 10, y: y, fontFamily: family, fontSize: size,
                          color: CssColor.parse("#1e1e1e"), rtl: false)),
            .restore,
        ], ops(1))

        // the child: clipped to the frame (scene coordinates) before its transform
        let clip = try XCTUnwrap(items[3].frameClip)
        XCTAssertEqual(FrameClip(x: 200, y: 0, width: 300, height: 200, angle: 0, radius: 8), clip)
        let childOps = ops(3)
        XCTAssertEqual([.save, .clipPath(frameClipPath(clip)), .translate(x: 250, y: 50)], Array(childOps.prefix(3)))
        XCTAssertEqual(.restore, childOps.last)
        XCTAssertEqual(.moveTo(x: 208, y: 0), frameClipPath(clip).first)

        // the frame's name: screen units at zoom 2, clipped to its box
        guard case let .frameName(name, _, _, maxWidth, nameFamily, nameSize, lineHeight, offsetY, baseline, color) =
            try XCTUnwrap(items[5].primitives.first) else { return XCTFail("frame name: \(items[5].primitives)") }
        XCTAssertEqual("My frame", name)
        let top = -offsetY - lineHeight
        XCTAssertEqual([
            .save, .translate(x: 200, y: 0),
            .save, .translate(x: 0, y: 0), .scale(sx: 0.5, sy: 0.5, cx: 0, cy: 0),
            .clipRect(x: 0, y: top, width: maxWidth * 2, height: lineHeight),
            .text(TextRun(text: "My frame", x: 0, y: top + baseline, fontFamily: nameFamily, fontSize: nameSize,
                          color: CssColor.parse(color), rtl: false)),
            .restore, .restore,
        ], ops(5))
        // too narrow a zoom cuts the name
        let narrow = DisplayListTranslator(zoom: 0.1, measure: tenPerUnit)
        var cut: [RenderOp] = []
        narrow.append(items[5], to: &cut)
        guard case let .text(run) = cut[6] else { return XCTFail("\(cut)") }
        XCTAssertEqual("My…", run.text) // 300 × 0.1 = 30 wide

        // the image: its rectangle, no crop
        guard case let .image(fileId, ix, iy, iw, ih, crop, _, _, _) = try XCTUnwrap(items[4].primitives.first) else {
            return XCTFail("image: \(items[4].primitives)")
        }
        XCTAssertNil(crop)
        let it = items[4].transform
        XCTAssertEqual([
            .save, .translate(x: it.x, y: it.y),
            .save, .image(ImageDraw(fileId: fileId, x: ix, y: iy, width: iw, height: ih, crop: nil)), .restore,
            .restore,
        ], ops(4))
    }

    func testPrimitiveRules() {
        let tr = DisplayListTranslator(measure: tenPerUnit)
        let square: [PathCommand] = [.moveTo(x: 0, y: 0), .lineTo(x: 10, y: 0), .lineTo(x: 10, y: 10), .close]
        var ops: [RenderOp] = []
        tr.appendPrimitives([
            // invisible fill and zero-width stroke: nothing drawn, but the clip stays
            .path(commands: square, stroke: DrawStroke(color: "red", width: 0, dash: [], alpha: 1),
                  fill: DrawFill(color: "red", rule: .evenOdd, alpha: 0), clip: square),
            // odd dash repeated; alpha multiplied
            .path(commands: square, stroke: DrawStroke(color: "#ff000080", width: 2, dash: [4], alpha: 0.5),
                  fill: nil, clip: nil),
            .text(text: "", x: 0, y: 0, fontFamily: "a", fontSize: 10, color: "red", anchor: .start, rtl: false),
            .text(text: "abc", x: 100, y: 5, fontFamily: "a", fontSize: 10, color: "red", anchor: .end, rtl: true),
            .text(text: "abc", x: 100, y: 5, fontFamily: "a", fontSize: 10, color: "red", anchor: .start, rtl: true),
            .image(fileId: "f", x: 0, y: 0, width: 20, height: 10, crop: nil, scaleX: -1, scaleY: 1, cornerRadius: 3),
        ], to: &ops)
        XCTAssertEqual([
            .save, .clipPath(square), .restore,
            .strokePath(square, width: 2, color: RGBA(r: 255, g: 0, b: 0, a: 64), dash: [4, 4]),
            .text(TextRun(text: "abc", x: 100, y: 5, fontFamily: "a", fontSize: 10, color: CssColor.parse("red"), rtl: true)),
            .text(TextRun(text: "abc", x: 70, y: 5, fontFamily: "a", fontSize: 10, color: CssColor.parse("red"), rtl: true)),
            .save, .clipPath(roundRectPath(x: 0, y: 0, width: 20, height: 10, radius: 3)),
            .scale(sx: -1, sy: 1, cx: 10, cy: 5),
            .image(ImageDraw(fileId: "f", x: 0, y: 0, width: 20, height: 10, crop: nil)), .restore,
        ], ops)
        XCTAssertEqual([], normalizedDash([1, -1]))
        XCTAssertEqual([], normalizedDash([0, 0]))
        XCTAssertEqual([3, 1], normalizedDash([3, 1]))
    }

    func testItemSkipsAndClipOut() {
        let tr = DisplayListTranslator(measure: tenPerUnit)
        var item = DisplayItem(
            elementId: "a", opacity: 0, transform: ItemTransform(x: 1, y: 2, angle: 0.5, cx: 3, cy: 4),
            frameClip: nil, clipOut: ClipRect(x: 0, y: 0, width: 5, height: 6), link: nil, primitives: []
        )
        var ops: [RenderOp] = []
        tr.append(item, to: &ops)
        XCTAssertEqual([], ops, "an invisible item draws nothing")
        item.opacity = 1
        tr.append(item, to: &ops)
        XCTAssertEqual([
            .save, .translate(x: 1, y: 2), .rotate(angle: 0.5, cx: 3, cy: 4),
            .clipOutRect(x: 0, y: 0, width: 5, height: 6), .restore,
        ], ops)
    }

    func testCropSourceAndRotatedFrameClip() throws {
        let crop = ImageCrop(x: 10, y: 5, width: 20, height: 10, naturalWidth: 100, naturalHeight: 50)
        let d = ImageDraw(fileId: "f", x: 0, y: 0, width: 40, height: 20, crop: crop)
        let src = try XCTUnwrap(d.cropSourceRect(pixelWidth: 50, pixelHeight: 25))
        XCTAssertEqual([5, 2.5, 10, 5], [src.x, src.y, src.width, src.height])
        var empty = d
        empty.crop?.width = 0
        XCTAssertNil(empty.cropSourceRect(pixelWidth: 50, pixelHeight: 25))
        // a square frame turned a quarter: its corner (0, 0) goes to (10, 0)
        let path = frameClipPath(FrameClip(x: 0, y: 0, width: 10, height: 10, angle: .pi / 2, radius: 0))
        guard case let .moveTo(x, y) = path[0] else { return XCTFail("\(path)") }
        XCTAssertEqual(10, x, accuracy: 1e-9)
        XCTAssertEqual(0, y, accuracy: 1e-9)
    }
}
