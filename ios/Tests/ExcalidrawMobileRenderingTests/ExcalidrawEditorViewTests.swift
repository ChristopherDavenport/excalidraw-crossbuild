// The UIKit editor view: what it paints, and its text box. It runs on the
// iOS Simulator in CI (.github/workflows/swift.yml). UITouches can't be made
// in a test, so gestures go to the controller the view forwards them to.
#if canImport(UIKit) && canImport(CoreGraphics)
import ExcalidrawMobile
@testable import ExcalidrawMobileRendering
import UIKit
import XCTest

@MainActor
final class ExcalidrawEditorViewTests: XCTestCase {
    private func editor(_ doc: ExcalidrawDocument = .newEmpty()) -> ExcalidrawEditorView {
        let view = ExcalidrawEditorView(document: doc, frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        view.layoutIfNeeded()
        return view
    }

    private func paint(_ view: ExcalidrawEditorView) -> Bitmap {
        let b = Bitmap(400, 300)
        UIGraphicsPushContext(b.ctx)
        view.draw(view.bounds)
        UIGraphicsPopContext()
        return b
    }

    private func textBox(_ view: ExcalidrawEditorView) -> UITextView? {
        view.subviews.compactMap { $0 as? UITextView }.first
    }

    private func texts(_ doc: ExcalidrawDocument) throws -> [String] {
        let json = try JSONSerialization.jsonObject(with: Data(doc.elementsJson(includeDeleted: false).utf8))
        return try XCTUnwrap(json as? [[String: Any]]).compactMap { $0["text"] as? String }
    }

    private func tap(_ view: ExcalidrawEditorView, _ x: Double, _ y: Double, time: TimeInterval) {
        view.controller.touchesBegan([EditorTouch(id: 1, x: x, y: y)], time: time)
        view.controller.touchesEnded([EditorTouch(id: 1, x: x, y: y)], time: time + 0.05)
    }

    func testPaintsTheSceneUnderTheViewTransform() throws {
        let doc = ExcalidrawDocument.newEmpty()
        try DrawingScenes.rectangle(doc, x: 50, y: 50, width: 50, height: 25, color: "#ff0000")
        _ = doc.select(ids: [], deep: false)
        let view = editor(doc)
        XCTAssertEqual(400, view.controller.viewSize.width)
        assertColor(red, paint(view), 75, 60)
        view.controller.setView(zoom: 2, scrollX: 40, scrollY: 40)
        let zoomed = paint(view)
        // scene (50...100, 50...75) is view (20...120, 20...70)
        assertColor(red, zoomed, 25, 25)
        assertColor(red, zoomed, 115, 65)
        assertColor(white, zoomed, 125, 45)
        assertColor(white, zoomed, 60, 80)
        view.dark = true
        XCTAssertLessThan(paint(view).rgb(300, 200).reduce(0, +), 3 * 64, "a dark background")
    }

    func testDrawingWithTouchesShowsUp() throws {
        let view = editor()
        view.tool = .rectangle
        view.controller.touchesBegan([EditorTouch(id: 1, x: 100, y: 100)], time: 0)
        view.controller.touchesMoved([EditorTouch(id: 1, x: 200, y: 200)])
        view.controller.touchesEnded([EditorTouch(id: 1, x: 200, y: 200)], time: 0.1)
        XCTAssertEqual(.selection, view.tool)
        XCTAssertNotNil(paint(view).inkBox(), "the rectangle's outline")
        XCTAssertTrue(view.undo())
        XCTAssertNil(paint(view).inkBox(), "undone")
    }

    func testDoubleTapOpensATextBoxAndCommits() throws {
        let view = editor()
        var changes = 0
        view.onChange = { changes += 1 }
        tap(view, 100, 120, time: 1)
        XCTAssertNil(textBox(view))
        tap(view, 100, 120, time: 1.2)
        let box = try XCTUnwrap(textBox(view), "no text box")
        XCTAssertEqual("Excalifont-Regular", box.font?.fontName)
        XCTAssertEqual(20, box.font?.pointSize)
        XCTAssertEqual(100, box.frame.minX, accuracy: 20)
        XCTAssertEqual(120, box.frame.minY, accuracy: 30)
        let empty = box.frame.width
        box.text = "hello"
        box.delegate?.textViewDidChange?(box)
        XCTAssertGreaterThan(box.frame.width, empty + 20, "grows with its text")
        XCTAssertLessThan(box.frame.width, 200)
        view.commitText()
        XCTAssertNil(textBox(view))
        XCTAssertEqual(["hello"], try texts(view.controller.doc))
        XCTAssertEqual(1, changes)
    }

    func testLosingFocusCommits() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let id = try DrawingScenes.text(doc, "before", x: 50, y: 50, size: 30, family: 7)
        let view = editor(doc)
        view.controller.beginTextEdit(TextEditTarget(textId: id, containerId: nil, x: 60, y: 60))
        let box = try XCTUnwrap(textBox(view))
        XCTAssertEqual("before", box.text)
        XCTAssertEqual("ExcalidrawMobileHeading-Regular", box.font?.fontName)
        XCTAssertNil(paint(view).inkBox().flatMap { $0.minX < 150 && $0.minY > 55 && $0.maxY < 75 ? $0 : nil },
                     "the text being edited isn't painted under its box")
        box.text = "after"
        view.textViewDidEndEditing(box)
        XCTAssertNil(textBox(view))
        XCTAssertEqual(["after"], try texts(doc))
    }

    func testALabelsBoxTurnsAboutItsContainersCenter() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let rect = try DrawingScenes.rectangle(doc, x: 100, y: 100, width: 200, height: 100, color: "#ffffff")
        _ = try doc.updateElement(id: rect, updatesJson: #"{"angle":0.5}"#)
        let view = editor(doc)
        view.controller.beginTextEdit(TextEditTarget(textId: nil, containerId: rect, x: 200, y: 150))
        let box = try XCTUnwrap(textBox(view))
        XCTAssertEqual(190, box.bounds.width, accuracy: 0.5)
        let center = box.convert(CGPoint(x: box.bounds.midX, y: box.bounds.midY), to: view)
        XCTAssertEqual(200, center.x, accuracy: 0.5)
        XCTAssertEqual(150, center.y, accuracy: 0.5)
        XCTAssertEqual(0.5, atan2(box.transform.b, box.transform.a), accuracy: 1e-6)
    }
}
#endif
