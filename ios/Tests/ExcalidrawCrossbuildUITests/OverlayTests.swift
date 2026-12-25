import ExcalidrawCrossbuild
@testable import ExcalidrawCrossbuildUI
import XCTest

private final class TenPerUnit: TextMeasurer, @unchecked Sendable {
    func lineWidth(text: String, font: String) -> Double { Double(text.utf16.count) * 10 }
}

private let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)

private func strokes(_ ops: [RenderOp]) -> [(path: [PathCommand], width: Double, color: RGBA, dash: [Double])] {
    ops.compactMap { if case let .strokePath(p, w, c, d) = $0 { return (p, w, c, d) } else { return nil } }
}

private func fills(_ ops: [RenderOp]) -> [(path: [PathCommand], color: RGBA)] {
    ops.compactMap { if case let .fillPath(p, _, c) = $0 { return (p, c) } else { return nil } }
}

private func isCircle(_ p: [PathCommand]) -> Bool { p.filter { if case .cubicTo = $0 { true } else { false } }.count == 4 && p.count == 6 }

final class OverlayOperationsTests: XCTestCase {
    func testSelectedRectangleBorderAndHandles() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: TenPerUnit())
        let id = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":100}"#)
        _ = doc.select(ids: [id], deep: false)
        let ops = OverlayOperations.operations(doc, zoom: 2, pointer: .mouse)
        XCTAssertEqual(.save, ops.first)
        XCTAssertEqual(.restore, ops.last)
        let overlay = doc.selectionOverlay(pointer: .mouse)
        XCTAssertEqual(1, overlay.borders.count)
        XCTAssertEqual(9, overlay.handles.count, "8 resize handles and the rotation handle")
        let s = strokes(ops)
        // the border, then each handle stroked; all 1 screen px at zoom 2
        XCTAssertEqual(1 + 9, s.count)
        XCTAssertTrue(s.allSatisfy { $0.width == 0.5 && $0.color == OverlayOperations.accent && $0.dash.isEmpty })
        let b = overlay.borders[0]
        let p = b.padding
        XCTAssertEqual(OverlayOperations.rectPath(b.x1 - p, b.y1 - p, b.x2 + p, b.y2 + p), s[0].path)
        let f = fills(ops)
        XCTAssertEqual(9, f.count)
        XCTAssertTrue(f.allSatisfy { $0.color == RGBA(r: 255, g: 255, b: 255) })
        XCTAssertEqual(1, f.filter { isCircle($0.path) }.count, "one round rotation handle")
        let rot = try XCTUnwrap(overlay.handles.first { $0.handle == "rotation" })
        XCTAssertEqual(OverlayOperations.circlePath(cx: rot.x + rot.width / 2, cy: rot.y + rot.height / 2, r: rot.width / 2),
                       f.first { isCircle($0.path) }?.path)
    }

    func testLassoInProgress() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: TenPerUnit())
        doc.setActiveTool(tool: .lasso, locked: false)
        _ = doc.pointerDown(x: 10, y: 10, pointer: .mouse, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 50, y: 10, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 50, y: 60, modifiers: none, pressure: 0.5)
        let points = try XCTUnwrap(doc.lassoPath())
        XCTAssertGreaterThanOrEqual(points.count, 2)
        let ops = OverlayOperations.operations(doc, zoom: 1)
        let s = strokes(ops)
        XCTAssertEqual(1, s.count)
        XCTAssertEqual([7, 7], s[0].dash)
        var expected: [PathCommand] = [.moveTo(x: points[0].x, y: points[0].y)]
        for q in points.dropFirst() { expected.append(.lineTo(x: q.x, y: q.y)) }
        XCTAssertEqual(expected, s[0].path)
        XCTAssertEqual([RGBA(r: 0x69, g: 0x65, b: 0xdb, a: 0x0d)], fills(ops).map(\.color))
    }

    func testSnapLinesWhileDragging() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: TenPerUnit())
        for x in [0, 200] {
            _ = try doc.createElement(elementType: "rectangle", optsJson: ##"{"x":\##(x),"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}"##)
        }
        _ = doc.select(ids: [], deep: false)
        doc.setObjectsSnapModeEnabled(enabled: true)
        _ = doc.pointerDown(x: 50, y: 50, pointer: .mouse, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 100, y: 51, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 145, y: 53, modifiers: none, pressure: 0.5)
        let lines = doc.snapLines()
        XCTAssertFalse(lines.isEmpty)
        for (dark, color) in [(false, RGBA(r: 0xff, g: 0x6b, b: 0x6b)), (true, RGBA(r: 0xff, g: 0x90, b: 0x90))] {
            let snap = strokes(OverlayOperations.operations(doc, zoom: 1, pointer: .mouse, dark: dark))
                .filter { $0.color == color }
            XCTAssertEqual(1, snap.count)
            let segments = OverlayOperations.snapLineSegments(lines, zoom: 1)
            XCTAssertFalse(segments.isEmpty)
            XCTAssertEqual(segments.count * 2, snap[0].path.count)
            XCTAssertEqual(.moveTo(x: segments[0].0, y: segments[0].1), snap[0].path[0])
        }
        _ = try doc.pointerUp(x: 145, y: 53, modifiers: none)
        XCTAssertTrue(strokes(OverlayOperations.operations(doc, zoom: 1)).allSatisfy { $0.color == OverlayOperations.accent })
    }

    func testCropMarksWhileCropping() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: TenPerUnit())
        // a PNG header: 200 x 100
        let png = Data([
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ] as [UInt8])
        let id = try XCTUnwrap(doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: png)], x: 500, y: 500).first)
        XCTAssertTrue(doc.startImageCropping(id: id))
        let el = try XCTUnwrap(OverlayOperations.imageElement(doc, id))
        let ops = OverlayOperations.operations(doc, zoom: 2)
        // no transform handles in the crop editor; the border plus 4 marks
        XCTAssertTrue(fills(ops).isEmpty)
        let marks = strokes(ops).filter { $0.width == 1.5 }
        XCTAssertEqual(4, marks.count)
        let expected = OverlayOperations.cropMarks(width: el.width, height: el.height, zoom: 2)
        XCTAssertEqual(expected.map { [PathCommand.moveTo(x: $0[0], y: $0[1]), .lineTo(x: $0[2], y: $0[3]), .lineTo(x: $0[4], y: $0[5])] },
                       marks.map(\.path))
        // top left "L": the corner outside the image by half the width, arms 10 long at zoom 2
        XCTAssertEqual([-el.width / 2 - 0.75, -el.height / 2 - 0.75 + 10, -el.width / 2 - 0.75, -el.height / 2 - 0.75,
                        -el.width / 2 - 0.75 + 10, -el.height / 2 - 0.75], expected[0])
        XCTAssertTrue(ops.contains(.translate(x: el.x + el.width / 2, y: el.y + el.height / 2)))
        doc.finishImageCropping()
        XCTAssertTrue(strokes(OverlayOperations.operations(doc, zoom: 2)).allSatisfy { $0.width == 0.5 })
    }

    func testUncroppedRect() throws {
        // a 100 × 50 element showing the right half of a 400 × 100 image
        let r = try XCTUnwrap(OverlayOperations.uncroppedRect(
            width: 100, height: 50, cropX: 200, cropY: 0, cropWidth: 200, cropHeight: 100,
            naturalWidth: 400, naturalHeight: 100))
        XCTAssertEqual([-150, -25, 200, 50], [r.x, r.y, r.width, r.height])
        XCTAssertNil(OverlayOperations.uncroppedRect(width: 1, height: 1, cropX: 0, cropY: 0, cropWidth: 0, cropHeight: 1,
                                                     naturalWidth: 1, naturalHeight: 1))
    }
}
