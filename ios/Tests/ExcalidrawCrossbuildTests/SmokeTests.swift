import XCTest

@testable import ExcalidrawCrossbuild

/// Open, edit, undo, draw and save through the generated Swift API.
final class SmokeTests: XCTestCase {
    func testOpenEditUndoRenderSave() throws {
        let doc = ExcalidrawDocument.newEmpty()
        let id = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":50}"#)
        XCTAssertEqual(doc.elementIds(), [id])
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(doc.displayList(dark: false).items.count, 0)  // deleted, still in elementIds()
        XCTAssertTrue(doc.redo())
        let list = doc.displayList(dark: false)
        XCTAssertEqual(list.items.map(\.elementId), [id])
        let reopened = try ExcalidrawDocument.open(bytes: Data(doc.toJson(includeDeleted: false).utf8))
        XCTAssertEqual(reopened.elementIds(), [id])
    }
}
