import ExcalidrawCrossbuild
@testable import ExcalidrawCrossbuildUI
import XCTest

private final class TenPerUnit: TextMeasurer, @unchecked Sendable {
    func lineWidth(text: String, font: String) -> Double { Double(text.utf16.count) * 10 }
}

private func elements(_ doc: ExcalidrawDocument) -> [[String: Any]] {
    let data = doc.elementsJson(includeDeleted: false).data(using: .utf8)!
    return (try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]) ?? []
}

private func num(_ v: Any?) -> Double { (v as? NSNumber)?.doubleValue ?? .nan }

final class EditorTests: XCTestCase {
    private func editor() -> EditorController {
        let e = EditorController(document: ExcalidrawDocument.newEmpty(measurer: TenPerUnit()))
        e.setViewSize(width: 800, height: 600)
        return e
    }

    private func drag(_ e: EditorController, from a: (Double, Double), to b: (Double, Double), time: TimeInterval = 0) {
        e.touchesBegan([EditorTouch(id: 1, x: a.0, y: a.1)], time: time)
        for i in 1...4 {
            let f = Double(i) / 4
            e.touchesMoved([EditorTouch(id: 1, x: a.0 + (b.0 - a.0) * f, y: a.1 + (b.1 - a.1) * f)])
        }
        e.touchesEnded([EditorTouch(id: 1, x: b.0, y: b.1)], time: time + 0.05)
    }

    func testDrawRectangleWithTouches() throws {
        let e = editor()
        var changes = 0
        e.onChange = { changes += 1 }
        e.setView(zoom: 2, scrollX: 10, scrollY: 20)
        e.tool = .rectangle
        drag(e, from: (100, 100), to: (300, 200))
        let els = elements(e.doc)
        XCTAssertEqual(1, els.count)
        XCTAssertEqual("rectangle", els[0]["type"] as? String)
        // view (100, 100) at zoom 2, scroll (10, 20) is scene (60, 70)
        XCTAssertEqual(60, num(els[0]["x"]), accuracy: 1e-9)
        XCTAssertEqual(70, num(els[0]["y"]), accuracy: 1e-9)
        XCTAssertEqual(100, num(els[0]["width"]), accuracy: 1e-9)
        XCTAssertEqual(50, num(els[0]["height"]), accuracy: 1e-9)
        XCTAssertEqual(1, changes)
        XCTAssertEqual(.selection, e.tool, "drawing returns to the selection tool")
    }

    func testDragRectangle() throws {
        let e = editor()
        let id = try e.doc.createElement(elementType: "rectangle", optsJson: ##"{"x":100,"y":100,"width":100,"height":100,"backgroundColor":"#ffc9c9","fillStyle":"solid"}"##)
        _ = e.doc.select(ids: [], deep: false)
        drag(e, from: (150, 150), to: (200, 170))
        let el = try XCTUnwrap(elements(e.doc).first { $0["id"] as? String == id })
        XCTAssertEqual(150, num(el["x"]), accuracy: 1e-9)
        XCTAssertEqual(120, num(el["y"]), accuracy: 1e-9)
    }

    func testPinchZoomsAboutCentreWithoutDrawing() throws {
        let e = editor()
        e.tool = .rectangle
        e.touchesBegan([EditorTouch(id: 1, x: 300, y: 300)], time: 0)
        // the second finger lands before the first moved: a pinch, not a drawing
        e.touchesBegan([EditorTouch(id: 2, x: 500, y: 300)], time: 0.01)
        let centre = e.view.toScene(400, 300)
        // spread the fingers to twice their distance about the same centre
        e.touchesMoved([EditorTouch(id: 1, x: 200, y: 300), EditorTouch(id: 2, x: 600, y: 300)])
        XCTAssertEqual(2, e.zoom, accuracy: 1e-9)
        let after = e.view.toScene(400, 300)
        XCTAssertEqual(centre.x, after.x, accuracy: 1e-9)
        XCTAssertEqual(centre.y, after.y, accuracy: 1e-9)
        e.touchesEnded([EditorTouch(id: 1, x: 200, y: 300)], time: 0.1)
        e.touchesEnded([EditorTouch(id: 2, x: 600, y: 300)], time: 0.1)
        XCTAssertEqual(0, elements(e.doc).count, "a pinch draws nothing")
    }

    func testDoubleTapOnEmptyCanvasRequestsTextEdit() throws {
        let e = editor()
        var opened: TextEditSession?
        e.onTextEdit = { opened = $0 }
        e.touchesBegan([EditorTouch(id: 1, x: 100, y: 100)], time: 1)
        e.touchesEnded([EditorTouch(id: 1, x: 100, y: 100)], time: 1.05)
        XCTAssertNil(opened)
        e.touchesBegan([EditorTouch(id: 2, x: 104, y: 102)], time: 1.2)
        e.touchesEnded([EditorTouch(id: 2, x: 104, y: 102)], time: 1.25)
        let s = try XCTUnwrap(opened)
        XCTAssertNil(s.textId)
        XCTAssertNil(s.container)
        XCTAssertNotNil(s.at)
        XCTAssertTrue(e.textEdit === s)
        let box = try XCTUnwrap(e.textEditBox(contentWidth: 0, contentHeight: 0))
        XCTAssertEqual(20 * 1.25, box.height, accuracy: 1e-9, "one line of the default font")
        // a slow second tap is no double tap
        let e2 = editor()
        var opened2 = false
        e2.onTextEdit = { _ in opened2 = true }
        e2.touchesBegan([EditorTouch(id: 1, x: 100, y: 100)], time: 1)
        e2.touchesEnded([EditorTouch(id: 1, x: 100, y: 100)], time: 1.05)
        e2.touchesBegan([EditorTouch(id: 2, x: 100, y: 100)], time: 1.5)
        e2.touchesEnded([EditorTouch(id: 2, x: 100, y: 100)], time: 1.55)
        XCTAssertFalse(opened2)
        // committing new free text creates it; blank text creates nothing
        e.commitTextEdit("hello")
        XCTAssertNil(e.textEdit)
        XCTAssertEqual(["hello"], elements(e.doc).compactMap { $0["text"] as? String })
    }

    func testTextToolStartsATextAtTheTap() throws {
        let e = editor()
        var states: [Bool] = []
        e.onTextToolChange = { states.append($0) }
        func tap(_ x: Double, _ y: Double, time: TimeInterval) {
            e.touchesBegan([EditorTouch(id: 1, x: x, y: y)], time: time)
            e.touchesEnded([EditorTouch(id: 1, x: x, y: y)], time: time + 0.05)
        }
        e.tool = .rectangle
        e.textTool = true
        XCTAssertEqual(.selection, e.tool)
        e.setView(zoom: 2, scrollX: 10, scrollY: 20)
        tap(100, 100, time: 0)
        XCTAssertEqual([true, false], states, "one text per use")
        XCTAssertEqual([60, 70], [e.textEdit?.at?.x, e.textEdit?.at?.y])
        e.commitTextEdit("hi")
        XCTAssertEqual(1, elements(e.doc).count)

        e.toolLocked = true
        e.textTool = true
        tap(300, 300, time: 5)
        XCTAssertTrue(e.textTool, "locked")
        XCTAssertNotNil(e.textEdit)
        e.commitTextEdit("")
        // a second finger makes it a pinch, not a text
        e.touchesBegan([EditorTouch(id: 1, x: 300, y: 300)], time: 9)
        e.touchesBegan([EditorTouch(id: 2, x: 400, y: 300)], time: 9)
        e.touchesEnded([EditorTouch(id: 1, x: 300, y: 300), EditorTouch(id: 2, x: 400, y: 300)], time: 9.1)
        XCTAssertNil(e.textEdit)
        e.tool = .ellipse
        XCTAssertFalse(e.textTool, "another tool ends it")
    }

    func testZoomToFitShowsTheWholeScene() throws {
        let e = editor()
        e.setView(zoom: 3, scrollX: 5, scrollY: 5)
        e.zoomToFit()
        XCTAssertEqual(EditorInput.View(zoom: 1, scrollX: 0, scrollY: 0), e.view, "an empty scene")
        // turned a quarter: 100 wide and 2160 high, centered on (1080, 50)
        _ = try e.doc.createElement(elementType: "rectangle", optsJson: "{\"x\":0,\"y\":0,\"width\":2160,\"height\":100,\"angle\":\(Double.pi / 2)}")
        e.zoomToFit()
        XCTAssertEqual(0.25, e.zoom, accuracy: 1e-9) // (600 - 60) / 2160
        let center = e.view.toView(1080, 50)
        XCTAssertEqual(400, center.x, accuracy: 1e-6)
        XCTAssertEqual(300, center.y, accuracy: 1e-6)
        // a small scene isn't enlarged
        let small = editor()
        _ = try small.doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":10,"height":10}"#)
        small.zoomToFit()
        XCTAssertEqual(1, small.zoom)
    }

    func testNewLabelIsOneUndoStep() throws {
        let e = editor()
        let rect = try e.doc.createElement(elementType: "rectangle", optsJson: #"{"x":100,"y":100,"width":200,"height":100}"#)
        let before = elements(e.doc).count
        e.beginTextEdit(TextEditTarget(textId: nil, containerId: rect, x: 200, y: 150))
        let s = try XCTUnwrap(e.textEdit)
        XCTAssertEqual(rect, s.container?.id)
        XCTAssertEqual("center", s.style.textAlign)
        let box = try XCTUnwrap(e.textEditBox(contentWidth: 0, contentHeight: 25))
        XCTAssertEqual(190, box.width, accuracy: 1e-9, "the label box: width minus padding")
        XCTAssertEqual(200, box.pivotX, accuracy: 1e-9)
        XCTAssertEqual(150, box.pivotY, accuracy: 1e-9)
        var changed = false
        e.onChange = { changed = true }
        e.commitTextEdit("label")
        XCTAssertTrue(changed)
        let text = try XCTUnwrap(elements(e.doc).first { $0["type"] as? String == "text" })
        XCTAssertEqual(rect, text["containerId"] as? String)
        XCTAssertEqual(before + 1, elements(e.doc).count)
        XCTAssertTrue(e.undo())
        XCTAssertEqual(before, elements(e.doc).count, "one undo removes the label")
        let r = try XCTUnwrap(elements(e.doc).first { $0["id"] as? String == rect })
        XCTAssertTrue(((r["boundElements"] as? [Any]) ?? []).isEmpty)
    }

    func testRenderOperationsIncludeSelectionOverlay() throws {
        let e = editor()
        _ = try e.doc.createElement(elementType: "rectangle", optsJson: ##"{"x":100,"y":100,"width":100,"height":100,"backgroundColor":"#ffc9c9","fillStyle":"solid"}"##)
        _ = e.doc.select(ids: [], deep: false)
        let plain = e.renderOperations()
        // tap the rectangle to select it
        e.touchesBegan([EditorTouch(id: 1, x: 150, y: 150, kind: .mouse)], time: 0)
        e.touchesEnded([EditorTouch(id: 1, x: 150, y: 150, kind: .mouse)], time: 0.05)
        XCTAssertEqual(1, e.doc.selectionOverlay(pointer: .mouse).borders.count)
        let ops = e.renderOperations(viewSize: (800, 600))
        XCTAssertEqual([.save, .scale(sx: 1, sy: 1, cx: 0, cy: 0), .translate(x: 0, y: 0)], Array(ops.prefix(3)))
        let overlay = OverlayOperations.operations(e.doc, zoom: 1, pointer: .mouse)
        XCTAssertTrue(ops.count >= plain.count + overlay.count - 2)
        XCTAssertEqual(overlay, Array(ops[(ops.count - 1 - overlay.count)..<(ops.count - 1)]))
        XCTAssertTrue(overlay.contains { if case .strokePath(_, _, OverlayOperations.accent, _) = $0 { true } else { false } })
    }
}
