import ExcalidrawCrossbuild
@testable import ExcalidrawCrossbuildUI
import XCTest

/// Scenes the Apple drawing tests paint (`CoreGraphicsRendererTests`,
/// `ExcalidrawEditorViewTests`). They are built here, on every platform, so
/// that Linux checks the document side of them.
enum DrawingScenes {
    /// A sharp-edged rectangle with a solid fill and a stroke of the same color.
    @discardableResult
    static func rectangle(
        _ doc: ExcalidrawDocument, x: Double, y: Double, width: Double, height: Double, color: String, opacity: Int = 100
    ) throws -> String {
        try doc.createElement(elementType: "rectangle", optsJson: """
        {"x":\(x),"y":\(y),"width":\(width),"height":\(height),"backgroundColor":"\(color)","strokeColor":"\(color)",
         "fillStyle":"solid","roughness":0,"strokeWidth":1,"opacity":\(opacity)}
        """)
    }

    /// One line of text in the font with upstream's id `family`.
    static func text(_ doc: ExcalidrawDocument, _ text: String, x: Double = 0, y: Double = 0, size: Double, family: Int) throws -> String {
        try doc.createElement(elementType: "text", optsJson: """
        {"x":\(x),"y":\(y),"text":"\(text)","fontSize":\(size),"fontFamily":\(family)}
        """)
    }

    /// `png` placed at a rectangle, with more `updates` (JSON members).
    static func image(
        _ doc: ExcalidrawDocument, png: Data, x: Double, y: Double, width: Double, height: Double, updates: String = ""
    ) throws -> String {
        let id = try XCTUnwrap(try doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: png)], x: 0, y: 0).first)
        let more = updates.isEmpty ? "" : "," + updates
        _ = try doc.updateElement(id: id, updatesJson: "{\"x\":\(x),\"y\":\(y),\"width\":\(width),\"height\":\(height)\(more)}")
        return id
    }

    /// The text run of element `id`: its CSS family, and its baseline in the scene.
    static func run(_ doc: ExcalidrawDocument, _ id: String) throws -> (family: String, size: Double, baseline: Double) {
        let item = try XCTUnwrap(doc.displayList(dark: false, viewport: nil).items.first { $0.elementId == id })
        guard case let .text(_, _, y, family, size, _, _, _) = try XCTUnwrap(item.primitives.first) else {
            throw NotText()
        }
        return (family, size, item.transform.y + y)
    }

    static func number(_ doc: ExcalidrawDocument, _ id: String, _ key: String) throws -> Double {
        let el = try XCTUnwrap(TextEditSession.parse(doc.elementJson(id: id)))
        return try XCTUnwrap(el[key] as? NSNumber).doubleValue
    }

    struct NotText: Error {}

    /// The right half of an image 40 × 40 pixels big.
    static let rightHalf = #""crop":{"x":20,"y":0,"width":20,"height":40,"naturalWidth":40,"naturalHeight":40}"#
}

final class DrawingSceneTests: XCTestCase {
    func testImagesReachTheOperationsWithTheirCropFlipAndAngle() throws {
        let doc = ExcalidrawDocument.newEmpty()
        // a 40×40 PNG header
        let png = Data([
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 40, 0, 0, 0, 40, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ] as [UInt8])
        _ = try DrawingScenes.image(doc, png: png, x: 10, y: 20, width: 50, height: 100, updates: DrawingScenes.rightHalf)
        _ = try DrawingScenes.image(doc, png: png, x: 0, y: 0, width: 80, height: 80, updates: #""scale":[-1,1],"angle":1.5"#)
        let ops = DisplayListTranslator { t, _, _ in Double(t.count) }.operations(doc.displayList(dark: false, viewport: nil))
        let images = ops.compactMap { op -> ImageDraw? in if case let .image(d) = op { d } else { nil } }
        XCTAssertEqual(2, images.count)
        XCTAssertEqual(ImageCrop(x: 20, y: 0, width: 20, height: 40, naturalWidth: 40, naturalHeight: 40), images[0].crop)
        XCTAssertEqual([50, 100], [images[0].width, images[0].height])
        XCTAssertTrue(ops.contains(.translate(x: 10, y: 20)))
        XCTAssertTrue(ops.contains(.scale(sx: -1, sy: 1, cx: 40, cy: 40)))
        XCTAssertTrue(ops.contains(.rotate(angle: 1.5, cx: 40, cy: 40)))
    }

    func testTextNamesTheFamilyAskedFor() throws {
        let doc = ExcalidrawDocument.newEmpty()
        for (id, name) in [5: "Excalifont", 6: "Nunito", 7: "Lilita One", 8: "Comic Shanns", 9: "Liberation Sans"] {
            let text = try DrawingScenes.text(doc, "Hamburg", size: 40, family: id)
            let run = try DrawingScenes.run(doc, text)
            XCTAssertTrue(run.family.contains(name), run.family)
            XCTAssertEqual(40, run.size)
            XCTAssertGreaterThan(try DrawingScenes.number(doc, text, "width"), 50)
        }
    }
}
