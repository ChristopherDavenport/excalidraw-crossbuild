// Every scenario of android/shared-tests ApiScenarios.kt (itself every scenario
// of crates/excalidraw-crossbuild-ffi/tests/api.rs), driven through the generated Swift
// bindings. Each Kotlin `@Test fun name()` is `func testName()` here, in the
// same order, with the same assertions.
//
// Kotlin-to-Swift notes: exceptions are `ExcalidrawError` cases (matched with
// `catch ExcalidrawError.X`); sealed classes are enums with associated values;
// Kotlin's JsonElement is whatever `JSONSerialization` returns, compared
// through `canon` (sorted-keys serialization), and Kotlin's JsonNull is NSNull.

import Foundation
import XCTest

@testable import ExcalidrawCrossbuild

private extension NSLock {
    func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock()
        defer { unlock() }
        return try body()
    }
}

/** Upstream test-mode metrics, implemented in Swift: 10px per UTF-16 code unit. */
private final class Mono: TextMeasurer, @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0
    var calls: Int { lock.locked { count } }

    func lineWidth(text: String, font: String) -> Double {
        lock.locked { count += 1 }
        return Double(text.utf16.count) * 10.0
    }
}

/** A plain Swift error (not `MeasureError`), the counterpart of Kotlin's IllegalStateException("boom"). */
private struct Boom: Error, CustomStringConvertible {
    var description: String { "boom" }
}

/** A measurer that throws `error` on every call. */
private final class Throwing: TextMeasurer, @unchecked Sendable {
    let error: Error
    init(_ error: Error) { self.error = error }
    func lineWidth(text: String, font: String) throws -> Double { throw error }
}

/** A canUndo/canRedo pair, as the history listener reports it. */
private struct HistoryEvent: Equatable {
    let canUndo: Bool
    let canRedo: Bool
    init(_ canUndo: Bool, _ canRedo: Bool) {
        self.canUndo = canUndo
        self.canRedo = canRedo
    }
}

/** The listener is called after the document is unlocked: it can call back in. */
private final class Recorder: HistoryListener, @unchecked Sendable {
    let doc: ExcalidrawDocument
    private let lock = NSLock()
    private var recorded: [HistoryEvent] = []
    var events: [HistoryEvent] { lock.locked { recorded } }

    init(_ doc: ExcalidrawDocument) { self.doc = doc }

    func onHistoryChanged(canUndo: Bool, canRedo: Bool) {
        XCTAssertEqual(canUndo, doc.canUndo())
        XCTAssertEqual(canRedo, doc.canRedo())
        lock.locked { recorded.append(HistoryEvent(canUndo, canRedo)) }
    }
}

/** Values shared by the worker threads of `testOneDocumentFromManyThreads`. */
private final class Shared<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [T] = []
    var all: [T] { lock.locked { items } }
    func append(_ item: T) { lock.locked { items.append(item) } }
}

// ---- fixtures and JSON helpers ----------------------------------------------

/** crates/excalidraw-crossbuild-core/tests/data, found from this file's path. */
private let dataRoot = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()  // ExcalidrawCrossbuildTests
    .deletingLastPathComponent()  // Tests
    .deletingLastPathComponent()  // ios
    .deletingLastPathComponent()  // repository root
    .appendingPathComponent("crates/excalidraw-crossbuild-core/tests/data")

/** A file under crates/excalidraw-crossbuild-core/tests/data, e.g. "embed/smiley.png". */
private func data(_ path: String) throws -> Data {
    try Data(contentsOf: dataRoot.appendingPathComponent(path))
}

/** Names of the files in a directory of crates/excalidraw-crossbuild-core/tests/data. */
private func dataDir(_ path: String) throws -> [String] {
    try FileManager.default.contentsOfDirectory(atPath: dataRoot.appendingPathComponent(path).path).sorted()
}

private func fixture(_ name: String) throws -> Data { try data("embed/\(name)") }

private func json(_ s: String) throws -> Any {
    try JSONSerialization.jsonObject(with: Data(s.utf8), options: [.fragmentsAllowed])
}

private func jsonArray(_ s: String) throws -> [Any] {
    try XCTUnwrap(try json(s) as? [Any], "not a JSON array: \(s)")
}

private func jsonObject(_ s: String) throws -> [String: Any] {
    try XCTUnwrap(try json(s) as? [String: Any], "not a JSON object: \(s)")
}

/** A JSON value serialized with sorted keys: equal values give equal strings. */
private func canon(_ v: Any?) -> String {
    guard let v else { return "<absent>" }
    guard let bytes = try? JSONSerialization.data(withJSONObject: v, options: [.sortedKeys, .fragmentsAllowed]) else {
        return "<not JSON: \(v)>"
    }
    return String(decoding: bytes, as: UTF8.self)
}

private func toJsonString(_ v: Any) throws -> String {
    String(decoding: try JSONSerialization.data(withJSONObject: v, options: [.fragmentsAllowed]), as: UTF8.self)
}

private func el(_ doc: ExcalidrawDocument, _ id: String) throws -> [String: Any] {
    try jsonObject(try XCTUnwrap(doc.elementJson(id: id), "no element \(id)"))
}

private func num(_ v: Any?) throws -> Double {
    try XCTUnwrap(v as? NSNumber, "not a number: \(String(describing: v))").doubleValue
}

private func int(_ v: Any?) throws -> Int64 {
    try XCTUnwrap(v as? NSNumber, "not a number: \(String(describing: v))").int64Value
}

private func str(_ v: Any?) throws -> String {
    try XCTUnwrap(v as? String, "not a string: \(String(describing: v))")
}

private func obj(_ v: Any?) throws -> [String: Any] {
    try XCTUnwrap(v as? [String: Any], "not an object: \(String(describing: v))")
}

private func arr(_ v: Any?) throws -> [Any] {
    try XCTUnwrap(v as? [Any], "not an array: \(String(describing: v))")
}

/** Kotlin's `getValue`: the key must be present (its value may be null). */
private func getValue(_ o: [String: Any], _ key: String) throws -> Any {
    try XCTUnwrap(o[key], "no key \(key)")
}

/** Kotlin's `single()`. */
private func single<T>(_ a: [T], file: StaticString = #filePath, line: UInt = #line) throws -> T {
    XCTAssertEqual(a.count, 1, "expected one item, got \(a)", file: file, line: line)
    return try XCTUnwrap(a.first, file: file, line: line)
}

private func strictlyIncreasing(_ xs: [String]) -> Bool {
    zip(xs, xs.dropFirst()).allSatisfy { $0 < $1 }
}

private func indices(_ doc: ExcalidrawDocument) throws -> [String] {
    try jsonArray(doc.elementsJson(includeDeleted: true)).map { try str(try getValue(try obj($0), "index")) }
}

private let noTransformModifiers = TransformModifiers(keepAspectRatio: false, fromCenter: false, snapAngle: false)

/**
 * Every scenario of crates/excalidraw-crossbuild-ffi/tests/api.rs, driven through the
 * generated Swift bindings, plus checks of what is specific to the foreign
 * side (errors, defaults, enums with payloads, callbacks, threads). Runs on
 * the host (Linux or macOS) through `ios/test.sh`.
 */
final class ApiScenarios: XCTestCase {
    func testOpenPngEditMoveSaveReopen() throws {
        let doc = try ExcalidrawDocument.open(bytes: try fixture("smiley_embedded_v2.png"), measurer: Mono())
        let ids = doc.elementIds()
        XCTAssertEqual(1, ids.count)
        let id = ids[0]

        let before = try el(doc, id)
        XCTAssertTrue(try doc.updateElement(id: id, updatesJson: ##"{"strokeColor": "#e03131"}"##))
        // same value again: no change, no version bump
        XCTAssertFalse(try doc.updateElement(id: id, updatesJson: ##"{"strokeColor": "#e03131"}"##))
        doc.moveElements(ids: [id], dx: 10.0, dy: 5.0)

        let after = try el(doc, id)
        XCTAssertEqual(try num(before["x"]) + 10.0, try num(after["x"]))
        XCTAssertEqual(try int(before["version"]) + 2, try int(after["version"]))

        let saved = doc.toJson(includeDeleted: false)
        let reopened = try ExcalidrawDocument.open(bytes: Data(saved.utf8), measurer: Mono())
        XCTAssertEqual(doc.elementJson(id: id), reopened.elementJson(id: id))
    }

    func testReconcileTakesNewerRemoteVersion() throws {
        let doc = try ExcalidrawDocument.open(bytes: try fixture("smiley_embedded_v2.png"), measurer: Mono())
        let id = doc.elementIds()[0]
        var remote = try el(doc, id)
        remote["version"] = try int(remote["version"]) + 5
        remote["x"] = 999
        try doc.reconcile(remoteElementsJson: try toJsonString([remote]))
        XCTAssertEqual(999.0, try num(try el(doc, id)["x"]))
    }

    func testRejectsNonExcalidrawInput() throws {
        do {
            _ = try ExcalidrawDocument.open(bytes: try fixture("smiley.png"), measurer: Mono())
            XCTFail("a plain PNG opened")
        } catch ExcalidrawError.InvalidFile(let reason) {
            XCTAssertFalse(reason.isEmpty, reason)
        }
        do {
            _ = try ExcalidrawDocument.open(bytes: Data(#"{"type":"other"}"#.utf8), measurer: Mono())
            XCTFail("a non-Excalidraw JSON opened")
        } catch let e as ExcalidrawError {
            // an enum: the case tells what went wrong
            guard case .InvalidFile = e else { return XCTFail("\(e)") }
        }
    }

    func testCreateGroupReorderCopyPasteDelete() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let a = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":50}"#)
        let b = try doc.createElement(elementType: "ellipse", optsJson: #"{"x":200,"y":0,"width":80,"height":80}"#)
        XCTAssertEqual([a, b], doc.elementIds())

        let group = try XCTUnwrap(try doc.group(ids: [a, b]), "grouped")
        XCTAssertEqual(canon([group]), canon(try el(doc, a)["groupIds"]))

        _ = try doc.ungroup(ids: [a])
        _ = try doc.reorder(ids: [a], order: .bringToFront)
        XCTAssertEqual([b, a], doc.elementIds())

        let clip = doc.copy(ids: [a])
        let pasted = try doc.paste(clipboardJson: clip, x: 500.0, y: 500.0)
        XCTAssertEqual(1, pasted.count)
        XCTAssertNotEqual(a, pasted[0])

        XCTAssertEqual([b], try doc.deleteElements(ids: [b]))
        let saved = try jsonObject(doc.toJson(includeDeleted: false))
        XCTAssertEqual(2, try arr(try getValue(saved, "elements")).count)

        // indices stay strictly increasing in z-order
        let idx = try indices(doc)
        XCTAssertTrue(strictlyIncreasing(idx), "\(idx)")
    }

    func testTapDragBoxSelectAndHandles() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)
        func tap(_ x: Double, _ y: Double, _ mods: PointerModifiers = none) throws -> [String] {
            _ = doc.pointerDown(x: x, y: y, pointer: .touch, modifiers: mods)
            return try doc.pointerUp(x: x, y: y, modifiers: mods).selection.elementIds
        }
        let a = try doc.createElement(elementType: "rectangle", optsJson: ##"{"x":0,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}"##)
        let b = try doc.createElement(elementType: "rectangle", optsJson: ##"{"x":200,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}"##)
        XCTAssertEqual([b], doc.selection().elementIds)

        XCTAssertEqual([a], try tap(50.0, 50.0))
        var shift = none
        shift.shift = true
        XCTAssertEqual([a, b], try tap(250.0, 50.0, shift))
        XCTAssertEqual([String](), try tap(500.0, 500.0))
        XCTAssertEqual(a, doc.elementAt(x: 50.0, y: 50.0))

        // drag
        _ = doc.pointerDown(x: 50.0, y: 50.0, pointer: .touch, modifiers: none)
        XCTAssertEqual(PointerAction.drag, try doc.pointerMove(x: 80.0, y: 50.0, modifiers: none))
        _ = try doc.pointerUp(x: 80.0, y: 50.0, modifiers: none)
        XCTAssertEqual(30.0, try num(try el(doc, a)["x"]))

        // box select both
        _ = doc.pointerDown(x: -50.0, y: -50.0, pointer: .touch, modifiers: none)
        _ = try doc.pointerMove(x: 0.0, y: 0.0, modifiers: none)
        XCTAssertEqual(PointerAction.boxSelect, try doc.pointerMove(x: 350.0, y: 150.0, modifiers: none))
        XCTAssertNotNil(doc.selectionBox())
        XCTAssertEqual([a, b], try doc.pointerUp(x: 350.0, y: 150.0, modifiers: none).selection.elementIds)

        // actions default to the selection and select their result
        let group = try XCTUnwrap(try doc.group())
        XCTAssertEqual([group], doc.selection().groupIds)
        let copies = try doc.duplicateElements()
        XCTAssertEqual(Set(copies), Set(doc.selection().elementIds))
        _ = try doc.deleteElements()
        XCTAssertTrue(doc.selection().elementIds.isEmpty)
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(Set(copies), Set(doc.selection().elementIds))

        // a touch on a handle resizes
        _ = doc.select(ids: [a], deep: true)  // inside its group
        XCTAssertEqual([a], doc.selection().elementIds)
        let se = try XCTUnwrap(doc.selectionOverlay(pointer: .touch).handles.first { $0.handle == "se" })
        let (hx, hy) = (se.x + se.width / 2, se.y + se.height / 2)
        XCTAssertEqual(PointerAction.transform(handle: "se"), doc.pointerDown(x: hx, y: hy, pointer: .touch, modifiers: none))
        _ = try doc.pointerMove(x: hx + 40.0, y: hy, modifiers: none)
        _ = try doc.pointerUp(x: hx + 40.0, y: hy, modifiers: none)
        XCTAssertEqual(140.0, try num(try el(doc, a)["width"]))
    }

    func testDrawingWithTools() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)
        try doc.setCurrentItem(styleJson: ##"{"currentItemStrokeColor":"#e03131","currentItemRoundness":"sharp"}"##)

        // a rectangle dragged out is selected, and the tool reverts
        doc.setActiveTool(tool: .rectangle, locked: false)
        let down = doc.pointerDown(x: 100.0, y: 100.0, pointer: .touch, modifiers: none)
        guard case .draw(let drawn) = down else { return XCTFail("expected Draw, got \(down)") }
        let id = try XCTUnwrap(drawn)
        _ = try doc.pointerMove(x: 150.0, y: 120.0, modifiers: none)
        _ = try doc.pointerMove(x: 200.0, y: 160.0, modifiers: none)
        let up = try doc.pointerUp(x: 200.0, y: 160.0, modifiers: none)
        XCTAssertEqual([id], up.selection.elementIds)
        XCTAssertEqual(Tool.selection, up.activeTool.tool)
        let r = try el(doc, id)
        XCTAssertEqual(100.0, try num(r["width"]))
        XCTAssertEqual(60.0, try num(r["height"]))
        XCTAssertEqual("#e03131", try str(try getValue(r, "strokeColor")))
        XCTAssertTrue(doc.undo())
        XCTAssertTrue(try jsonArray(doc.elementsJson(includeDeleted: false)).isEmpty)

        // a freedraw stroke keeps the tool and selects nothing
        doc.setActiveTool(tool: .freedraw, locked: false)
        _ = doc.pointerDown(x: 0.0, y: 0.0, pointer: .pen, modifiers: none, pressure: 0.3)
        _ = try doc.pointerMove(x: 10.0, y: 5.0, modifiers: none, pressure: 0.6)
        _ = try doc.pointerMove(x: 20.0, y: 15.0, modifiers: none, pressure: 0.8)
        let stroke = try doc.pointerUp(x: 20.0, y: 15.0, modifiers: none)
        XCTAssertTrue(stroke.selection.elementIds.isEmpty)
        XCTAssertEqual(Tool.freedraw, stroke.activeTool.tool)
        XCTAssertTrue(doc.penMode())
        let freedraw = try obj(try single(try jsonArray(doc.elementsJson(includeDeleted: false))))
        XCTAssertEqual(4, try arr(try getValue(freedraw, "points")).count)
        XCTAssertEqual(
            [0.3, 0.6, 0.8, 0.0],
            try arr(try getValue(freedraw, "pressures")).map { try num($0) }
        )

        // a sticky note asks the app to edit its label
        doc.setActiveTool(tool: .stickyNote, locked: false)
        _ = doc.pointerDown(x: 300.0, y: 300.0, pointer: .pen, modifiers: none)
        let note = try doc.pointerUp(x: 300.0, y: 300.0, modifiers: none).editTextInContainer
        XCTAssertNotNil(note)
        XCTAssertEqual(250.0, try num(try el(doc, try XCTUnwrap(note))["width"]))

        // an arrow drawn out of the note binds to it, unless Ctrl is held
        XCTAssertTrue(doc.bindingPreference())
        var ctrl = none
        ctrl.ctrlOrCmd = true
        for mods in [none, ctrl] {
            doc.setActiveTool(tool: .arrow, locked: false)
            _ = doc.pointerDown(x: 400.0, y: 400.0, pointer: .mouse, modifiers: mods)
            _ = try doc.pointerMove(x: 700.0, y: 400.0, modifiers: mods)
            let arrow = try el(doc, try single(try doc.pointerUp(x: 700.0, y: 400.0, modifiers: mods).selection.elementIds))
            let start = try getValue(arrow, "startBinding")
            if mods.ctrlOrCmd {
                XCTAssertTrue(start is NSNull, "\(start)")
            } else {
                XCTAssertEqual(note, try str(try getValue(try obj(start), "elementId")))
            }
            XCTAssertTrue(try getValue(arrow, "endBinding") is NSNull)
        }
        XCTAssertNil(doc.suggestedBinding())
    }

    func testLineEditorMovesSelectsAndDeletesPoints() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)
        @discardableResult
        func click(_ x: Double, _ y: Double, _ mods: PointerModifiers = none) throws -> [String] {
            _ = doc.pointerDown(x: x, y: y, pointer: .mouse, modifiers: mods)
            return try doc.pointerUp(x: x, y: y, modifiers: mods).selection.elementIds
        }
        func points(_ id: String) throws -> Int { try arr(try getValue(try el(doc, id), "points")).count }
        let line = try doc.createElement(elementType: "line", optsJson: #"{"x":100,"y":100,"points":[[0,0],[100,0],[200,50]]}"#)
        try click(900.0, 900.0)
        doc.clearHistory()
        XCTAssertNil(doc.lineEditor())

        // a click gives the line point handles; dragging an end moves it
        XCTAssertEqual([line], try click(150.0, 100.0))
        XCTAssertEqual(3, try XCTUnwrap(doc.lineEditorHandles()).handles.count)
        _ = doc.pointerDown(x: 300.0, y: 150.0, pointer: .mouse, modifiers: none)
        XCTAssertEqual(PointerAction.editPoints, try doc.pointerMove(x: 320.0, y: 170.0, modifiers: none))
        _ = try doc.pointerUp(x: 320.0, y: 170.0, modifiers: none)
        let end = try arr(try arr(try getValue(try el(doc, line), "points"))[2]).map { try num($0) }
        XCTAssertEqual([220.0, 70.0], end)

        // Enter opens the editor, a click selects a point, delete removes it
        XCTAssertTrue(doc.enterLineEditor())
        XCTAssertTrue(try XCTUnwrap(doc.lineEditor()).isEditing)
        try click(200.0, 100.0)
        XCTAssertEqual([UInt32(1)], try XCTUnwrap(doc.lineEditor()).selectedPointsIndices)
        XCTAssertEqual([String](), try doc.deleteElements(ids: nil))
        XCTAssertEqual(2, try points(line))
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(3, try points(line))

        // Escape closes it; the line stays selected
        XCTAssertTrue(doc.exitLineEditor())
        XCTAssertFalse(try XCTUnwrap(doc.lineEditor()).isEditing)
        XCTAssertEqual([line], doc.selection().elementIds)
    }

    func testUndoRedoEditsAndGestures() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let recorder = Recorder(doc)
        doc.setHistoryListener(listener: recorder)
        XCTAssertFalse(doc.canUndo() || doc.canRedo())

        let a = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":50}"#)
        XCTAssertEqual(HistoryEvent(true, false), recorder.events.last)

        // a drag is one undo step: the drop captures the moves
        for _ in 0..<3 { doc.moveElements(ids: [a], dx: 10.0, dy: 0.0) }
        _ = try doc.dropElements(ids: [a], x: 80.0, y: 25.0)
        // so is a resize
        doc.beginTransform(ids: [a])
        for x in [150.0, 160.0, 170.0] {
            _ = try doc.updateTransform(handle: "e", x: x, y: 25.0, modifiers: noTransformModifiers)
        }
        try doc.endTransform()
        let resized = try num(try el(doc, a)["width"])
        _ = try doc.setProperty(ids: [a], action: "changeStrokeColor", valueJson: ##"{"color":"#e03131"}"##)

        XCTAssertTrue(doc.undo())
        XCTAssertEqual("#1e1e1e", try str(try getValue(try el(doc, a), "strokeColor")))
        XCTAssertEqual(resized, try num(try el(doc, a)["width"]))
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(100.0, try num(try el(doc, a)["width"]))
        XCTAssertEqual(30.0, try num(try el(doc, a)["x"]))
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(0.0, try num(try el(doc, a)["x"]))
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(canon(true), canon(try el(doc, a)["isDeleted"]))
        XCTAssertFalse(doc.canUndo())
        XCTAssertFalse(doc.undo())
        XCTAssertEqual(HistoryEvent(false, true), recorder.events.last)

        XCTAssertTrue(doc.redo())
        XCTAssertTrue(doc.redo())
        XCTAssertEqual(30.0, try num(try el(doc, a)["x"]))

        // a new change clears the redo stack; updateElement defaults to EVENTUALLY
        _ = try doc.updateElement(id: a, updatesJson: #"{"y":40}"#, capture: .immediately)
        XCTAssertFalse(doc.canRedo())
        doc.clearHistory()
        XCTAssertEqual(HistoryEvent(false, false), recorder.events.last)
    }

    func testBackgroundColorIsUndoable() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        func background() throws -> String {
            try str(try getValue(try obj(try getValue(try jsonObject(doc.toJson(includeDeleted: false)), "appState")), "viewBackgroundColor"))
        }
        doc.setViewBackgroundColor(color: "#ffc9c9")
        XCTAssertEqual("#ffc9c9", try background())
        XCTAssertTrue(doc.undo())
        XCTAssertEqual("#ffffff", try background())
        XCTAssertTrue(doc.redo())
        XCTAssertEqual("#ffc9c9", try background())
    }

    func testRemoteChangesAreNotUndone() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let a = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":50}"#)
        _ = try doc.setProperty(ids: [a], action: "changeBackgroundColor", valueJson: ##"{"color":"#ffc9c9"}"##)
        var remote = try el(doc, a)
        remote["version"] = try int(try el(doc, a)["version"]) + 1
        remote["y"] = 300
        try doc.reconcile(remoteElementsJson: try toJsonString([remote]))
        XCTAssertTrue(doc.undo())
        XCTAssertEqual("transparent", try str(try getValue(try el(doc, a), "backgroundColor")))
        XCTAssertEqual(300.0, try num(try el(doc, a)["y"]))
    }

    func testIncrementsForSync() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        XCTAssertEqual("[]", doc.takeIncrements())
        doc.enableIncrements(enabled: true)
        let a = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":50}"#)
        doc.moveElements(ids: [a], dx: 5.0, dy: 0.0)
        let types = try jsonArray(doc.takeIncrements()).map { try str(try getValue(try obj($0), "type")) }
        XCTAssertEqual(["durable", "ephemeral"], types)
        XCTAssertEqual("[]", doc.takeIncrements())
    }

    func testLabelStyleResizeAndBoundArrow() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let rect = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":60}"#)
        let text = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"hi"}"#)
        XCTAssertTrue(doc.bindText(containerId: rect, textId: text))
        XCTAssertEqual(canon(rect), canon(try el(doc, text)["containerId"]))

        // A long label wraps inside the 100px box and grows it vertically.
        _ = try doc.setText(textId: text, text: "a fairly long label that must wrap")
        XCTAssertTrue(try str(try getValue(try el(doc, text), "text")).contains("\n"))
        XCTAssertTrue(try num(try el(doc, rect)["height"]) > 60.0)

        // Style change applies to the container and its label.
        let changed = try doc.setProperty(ids: [rect], action: "changeStrokeColor", valueJson: ##"{"color":"#e03131"}"##)
        XCTAssertTrue(changed.contains(rect) && changed.contains(text), "\(changed)")

        // Resize gesture from the south-east handle.
        doc.beginTransform(ids: [rect])
        let h = try num(try el(doc, rect)["height"])
        _ = try doc.updateTransform(handle: "se", x: 300.0, y: h, modifiers: noTransformModifiers)
        try doc.endTransform()
        XCTAssertEqual(300.0, try num(try el(doc, rect)["width"]))

        // Arrow bound to the rectangle follows it when the rectangle moves.
        let arrow = try doc.createElement(elementType: "arrow", optsJson: #"{"x":400,"y":200,"points":[[0,0],[-50,-100]]}"#)
        XCTAssertTrue(doc.bindArrow(arrowId: arrow, end: .end, targetId: rect, mode: .orbit, focusX: 150.0, focusY: 30.0))
        XCTAssertEqual(
            canon(rect),
            canon(try obj(try getValue(try el(doc, arrow), "endBinding"))["elementId"])
        )
        let before = canon(try el(doc, arrow)["points"])
        doc.moveElements(ids: [rect], dx: 0.0, dy: 50.0)
        XCTAssertNotEqual(before, canon(try el(doc, arrow)["points"]), "bound arrow end should follow its target")
    }

    func testDroppingIntoAFrameAndOutAgain() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let frame = try doc.createElement(elementType: "frame", optsJson: #"{"x":0,"y":0,"width":400,"height":300}"#)
        let rect = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":500,"y":50,"width":50,"height":50}"#)
        XCTAssertTrue(try el(doc, rect)["frameId"] is NSNull)

        doc.moveElements(ids: [rect], dx: -400.0, dy: 0.0)
        XCTAssertEqual(frame, try doc.dropElements(ids: [rect], x: 125.0, y: 75.0))
        XCTAssertEqual(canon(frame), canon(try el(doc, rect)["frameId"]))

        doc.moveElements(ids: [rect], dx: 600.0, dy: 0.0)
        XCTAssertNil(try doc.dropElements(ids: [rect], x: 725.0, y: 75.0))
        XCTAssertTrue(try el(doc, rect)["frameId"] is NSNull)
    }

    func testElbowArrowIsRoutedOnUpdate() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let arrow = try doc.createElement(
            elementType: "arrow",
            optsJson: #"{"x":0,"y":0,"elbowed":true,"points":[[0,0],[100,100]]}"#
        )
        _ = try doc.updateElement(id: arrow, updatesJson: #"{"points":[[0,0],[200,100]]}"#)
        let points = try arr(try getValue(try el(doc, arrow), "points"))
        XCTAssertTrue(points.count > 2, "routed into orthogonal segments: \(canon(points))")
        for (a, b) in zip(points, points.dropFirst()) {
            let pa = try arr(a).map { try num($0) }
            let pb = try arr(b).map { try num($0) }
            XCTAssertTrue(pa[0] == pb[0] || pa[1] == pb[1], "segment not orthogonal: \(canon(a)) -> \(canon(b))")
        }
    }

    func testObsidianMarkdownRoundTripAndEdit() throws {
        let original = String(decoding: try data("obsidian/anasberka-mainmap.md"), as: UTF8.self)
        let doc = try ExcalidrawDocument.open(bytes: Data(original.utf8), measurer: Mono())
        XCTAssertTrue(doc.isObsidian())
        XCTAssertEqual(original, doc.toObsidianMarkdown(compress: nil))

        let id = doc.elementIds()[0]
        doc.moveElements(ids: [id], dx: 10.0, dy: 0.0)
        let edited = doc.toObsidianMarkdown(compress: nil)
        XCTAssertNotEqual(original, edited)
        let reopened = try ExcalidrawDocument.open(bytes: Data(edited.utf8), measurer: Mono())
        XCTAssertEqual(canon(try el(doc, id)["x"]), canon(try el(reopened, id)["x"]))

        let fresh = ExcalidrawDocument.newEmpty(measurer: Mono())
        XCTAssertFalse(fresh.isObsidian())
        let md = fresh.toObsidianMarkdown(compress: true)
        XCTAssertTrue(md.contains("```compressed-json"))
        XCTAssertTrue(try ExcalidrawDocument.open(bytes: Data(md.utf8), measurer: Mono()).isObsidian())
    }

    func testBundledFontsMeasureTextByDefault() throws {
        // default arguments: no measurer means the bundled fonts
        let doc = ExcalidrawDocument.newEmpty()
        let id = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":""}"#)
        _ = try doc.setText(textId: id, text: "Hello")
        let width = try num(try el(doc, id)["width"])
        // real Excalifont advances, not the 10px-per-character test metrics
        XCTAssertTrue(width > 0.0 && width != 50.0, "width \(width)")

        // `i` is narrower than `W` in a real font
        _ = try doc.setText(textId: id, text: "iiiii")
        let narrow = try num(try el(doc, id)["width"])
        _ = try doc.setText(textId: id, text: "WWWWW")
        let wide = try num(try el(doc, id)["width"])
        XCTAssertTrue(narrow < wide, "\(narrow) < \(wide)")
    }

    /** A rectangle labelled "hello", then an ellipse rotated by 0.5 rad. */
    private func labelledRectAndRotatedEllipse() throws -> (ExcalidrawDocument, String, String, String) {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let rect = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":100,"height":60}"#)
        let text = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"hello"}"#)
        XCTAssertTrue(doc.bindText(containerId: rect, textId: text))
        let ellipse = try doc.createElement(elementType: "ellipse", optsJson: #"{"x":200,"y":0,"width":80,"height":40}"#)
        XCTAssertTrue(try doc.updateElement(id: ellipse, updatesJson: #"{"angle":0.5}"#))
        return (doc, rect, text, ellipse)
    }

    func testDisplayListItemsInPaintOrder() throws {
        let (doc, rect, text, ellipse) = try labelledRectAndRotatedEllipse()
        let list = doc.displayList(dark: false)
        XCTAssertEqual("#ffffff", list.backgroundColor)
        XCTAssertEqual([rect, text, ellipse], list.items.map(\.elementId))

        // the rectangle: rough paths in local coordinates, unrotated
        let r = list.items[0]
        XCTAssertEqual([0.0, 0.0, 0.0], [r.transform.x, r.transform.y, r.transform.angle])
        XCTAssertFalse(r.primitives.isEmpty)
        for p in r.primitives {
            guard case .path(let commands, _, _, _) = p else { return XCTFail("expected a path, got \(p)") }
            guard case .moveTo = commands[0] else { return XCTFail("expected MoveTo, got \(commands[0])") }
            XCTAssertTrue(commands.count > 1)
        }

        // the label: one centered line of text
        let label = try single(list.items[1].primitives)
        guard case .text(let t, _, _, _, _, _, let anchor, _) = label else { return XCTFail("expected text, got \(label)") }
        XCTAssertEqual("hello", t)
        XCTAssertEqual(TextAnchor.middle, anchor)

        // the ellipse: rotated about its center
        let e = list.items[2]
        XCTAssertEqual(0.5, e.transform.angle)
        XCTAssertEqual([200.0, 0.0], [e.transform.x, e.transform.y])
        XCTAssertEqual([40.0, 20.0], [e.transform.cx, e.transform.cy])
        guard case .path(let ellipseCommands, _, _, _) = e.primitives[0] else {
            return XCTFail("expected a path, got \(e.primitives[0])")
        }
        XCTAssertFalse(ellipseCommands.isEmpty)

        // dark mode filters the background
        XCTAssertNotEqual("#ffffff", doc.displayList(dark: true).backgroundColor)
    }

    /** A viewport lists only what it shows; a label goes with its box. */
    func testDisplayListCulledToTheViewport() throws {
        let (doc, rect, text, ellipse) = try labelledRectAndRotatedEllipse()
        let whole = doc.displayList(dark: false)
        let left = doc.displayList(dark: false, viewport: Bounds(x1: -10.0, y1: -10.0, x2: 150.0, y2: 100.0))
        XCTAssertEqual([rect, text], left.items.map(\.elementId))
        XCTAssertEqual(Array(whole.items.prefix(2)), left.items)
        let right = doc.displayList(dark: false, viewport: Bounds(x1: 180.0, y1: -10.0, x2: 400.0, y2: 100.0))
        XCTAssertEqual([ellipse], right.items.map(\.elementId))
        XCTAssertTrue(doc.displayList(dark: false, viewport: Bounds(x1: 1000.0, y1: 1000.0, x2: 1100.0, y2: 1100.0)).items.isEmpty)
        // a moved element follows the viewport
        doc.moveElements(ids: [ellipse], dx: -150.0, dy: 0.0)
        XCTAssertEqual(
            [rect, text, ellipse],
            doc.displayList(dark: false, viewport: Bounds(x1: -10.0, y1: -10.0, x2: 150.0, y2: 100.0)).items.map(\.elementId)
        )
    }

    func testPathToSvgFormatsCommands() {
        let d = pathToSvg(commands: [
            .moveTo(x: 0.0, y: 1.5),
            .lineTo(x: 10.0, y: 0.0),
            .cubicTo(x1: 1.0, y1: 2.0, x2: 3.0, y2: 4.0, x: 5.0, y: 6.0),
            .quadTo(x1: 1.0, y1: 2.0, x: 3.0, y: 4.0),
            .close,
        ])
        XCTAssertEqual("M0 1.5 L10 0 C1 2, 3 4, 5 6 Q1 2, 3 4 Z", d)
    }

    func testExportSvgDrawsTheElements() throws {
        let (doc, rect, _, _) = try labelledRectAndRotatedEllipse()
        let svg = try doc.exportSvg()
        XCTAssertTrue(svg.hasPrefix("<svg"), String(svg.prefix(80)))
        XCTAssertTrue(svg.contains(">hello</text>"))

        // The display list replays the shapes the export draws: the rectangle's
        // path appears in the SVG, which rounds coordinates to two decimals.
        let item = try XCTUnwrap(doc.displayList(dark: false).items.first { $0.elementId == rect })
        guard case .path(let commands, _, _, _) = item.primitives[0] else {
            return XCTFail("expected a path, got \(item.primitives[0])")
        }
        // Math.round semantics of Rust's f64::round (half away from zero)
        func r(_ v: Double) -> Double { Double(signOf: v, magnitudeOf: (abs(v) * 100.0 + 0.5).rounded(.down)) / 100.0 }
        var rounded: [PathCommand] = []
        for c in commands {
            switch c {
            case .moveTo(let x, let y):
                rounded.append(.moveTo(x: r(x), y: r(y)))
            case .cubicTo(let x1, let y1, let x2, let y2, let x, let y):
                rounded.append(.cubicTo(x1: r(x1), y1: r(y1), x2: r(x2), y2: r(y2), x: r(x), y: r(y)))
            default:
                return XCTFail("unexpected \(c)")
            }
        }
        let dAttr = pathToSvg(commands: rounded)
        XCTAssertTrue(svg.contains("d=\"\(dAttr)\""), "\(dAttr) not in \(svg)")
    }

    func testExportSvgEmbedsTheScene() throws {
        let doc = try labelledRectAndRotatedEllipse().0
        XCTAssertFalse(try doc.exportSvg(configJson: "{}").contains("payload-start"))

        let svg = try doc.exportSvg(configJson: #"{"embedScene":true,"theme":"dark"}"#)
        XCTAssertTrue(svg.contains("<metadata>"))
        XCTAssertTrue(svg.contains("payload-start"))
        let reopened = try ExcalidrawDocument.open(bytes: Data(svg.utf8), measurer: Mono())
        XCTAssertEqual(doc.elementIds(), reopened.elementIds())
    }

    func testExportSvgRejectsInvalidConfig() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        for bad in ["{", "[1]", "true"] {
            do {
                _ = try doc.exportSvg(configJson: bad)
                XCTFail("accepted \(bad)")
            } catch ExcalidrawError.InvalidJson {
                // expected
            }
        }
    }

    func testBundledFontsAndLicenses() {
        let fonts = bundledFonts()
        XCTAssertTrue(fonts.contains { $0.family == "Excalifont" })
        XCTAssertTrue(fonts.allSatisfy { $0.data.count > 1000 && $0.data.prefix(4) != Data("wOF2".utf8) })
        // the first Excalifont face covering 'A' is the Latin subset the browser uses
        guard let a = fonts.first(where: { f in
            f.family == "Excalifont"
                && (f.unicodeRanges.isEmpty || f.unicodeRanges.contains { $0.start <= 0x41 && 0x41 <= $0.end })
        }) else { return XCTFail("no Excalifont face covers 'A'") }
        XCTAssertTrue(a.name.hasPrefix("Excalifont-Regular-a88b72a2"), a.name)
        let licenses = fontLicenses()
        XCTAssertTrue(licenses.allSatisfy { $0.spdx == "OFL-1.1" || $0.spdx == "MIT" })
        XCTAssertTrue(licenses.allSatisfy { !$0.text.isEmpty })
    }

    // ---- foreign-side specifics ------------------------------------------

    func testErrorsAreTypedExceptions() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        do {
            _ = try doc.updateElement(id: "missing", updatesJson: "{}")
            XCTFail()
        } catch ExcalidrawError.NoSuchElement(let id) {
            XCTAssertEqual("missing", id)
        }
        let id = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":10,"height":10}"#)
        do {
            _ = try doc.updateElement(id: id, updatesJson: "not json")
            XCTFail()
        } catch ExcalidrawError.InvalidJson {
        }
        do {
            _ = try doc.updateTransform(handle: "se", x: 1.0, y: 1.0, modifiers: noTransformModifiers)
            XCTFail("no gesture in progress")
        } catch ExcalidrawError.Failed(let reason) {
            XCTAssertTrue(reason.contains("begin_transform"), reason)
        }
        do {
            _ = try doc.createElement(elementType: "no-such-type", optsJson: "{}")
            XCTFail()
        } catch is ExcalidrawError {
        }
        XCTAssertNil(doc.elementJson(id: "missing"))
    }

    func testForeignMeasurerIsCalled() throws {
        let mono = Mono()
        let doc = ExcalidrawDocument.newEmpty(measurer: mono)
        let id = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":""}"#)
        _ = try doc.setText(textId: id, text: "Hello")
        XCTAssertTrue(mono.calls > 0)
        // 10px per UTF-16 unit, as the Swift measurer says
        XCTAssertEqual(50.0, try num(try el(doc, id)["width"]))
    }

    /**
     * A measurer that throws fails that call (ExcalidrawError.Failed),
     * which changes nothing, and the document stays usable. The measurer
     * doesn't throw the declared error type (MeasureError).
     */
    func testThrowingMeasurerLeavesDocumentUsable() throws {
        // The plain Swift error, as in Kotlin; then the declared MeasureError,
        // which must behave the same.
        let errors: [Error] = [Boom(), MeasureError.Failed(reason: "boom")]
        for error in errors {
            let doc = ExcalidrawDocument.newEmpty(measurer: Throwing(error))
            do {
                _ = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"hi"}"#)
                XCTFail("the text was created (measurer throwing \(error))")
            } catch ExcalidrawError.Failed(let reason) {
                XCTAssertTrue(reason.contains("boom"), reason)
            }
            XCTAssertEqual(0, doc.elementIds().count)
            _ = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":1,"height":1}"#)
            XCTAssertEqual(1, doc.elementIds().count)
        }
    }

    func testOneDocumentFromManyThreads() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let threads = 8
        let perThread = 25
        // a latch: every worker waits until the main thread leaves it
        let start = DispatchGroup()
        start.enter()
        let done = DispatchGroup()
        let errors = Shared<Error>()
        let created = Shared<String>()
        for t in 0..<threads {
            done.enter()
            let worker = Thread {
                start.wait()
                defer { done.leave() }
                do {
                    for i in 0..<perThread {
                        let id = try doc.createElement(
                            elementType: "rectangle",
                            optsJson: #"{"x":\#(t * 100),"y":\#(i * 10),"width":50,"height":20}"#
                        )
                        created.append(id)
                        doc.moveElements(ids: [id], dx: 1.0, dy: 1.0)
                        _ = try doc.setProperty(ids: [id], action: "changeStrokeColor", valueJson: ##"{"color":"#e03131"}"##)
                        if i % 5 == 0 { _ = doc.displayList(dark: false) }
                        if i % 7 == 0 { _ = doc.toJson(includeDeleted: false) }
                    }
                } catch {
                    errors.append(error)
                }
            }
            worker.start()
        }
        start.leave()
        done.wait()
        XCTAssertTrue(errors.all.isEmpty, "\(errors.all)")
        XCTAssertEqual(threads * perThread, Set(created.all).count)
        XCTAssertEqual(Set(created.all), Set(doc.elementIds()))
        let items = doc.displayList(dark: false).items
        XCTAssertEqual(threads * perThread, items.count)
        let idx = try indices(doc)
        XCTAssertTrue(strictlyIncreasing(idx))
    }

    func testEmbeddedFixturesOpenAndSave() throws {
        for name in [
            "smiley_embedded_v2.png", "smiley_embedded_v2.svg",
            "test_embedded_v1.png", "test_embedded_v1.svg",
        ] {
            let doc = try ExcalidrawDocument.open(bytes: try fixture(name))
            XCTAssertFalse(doc.elementIds().isEmpty, name)
            let saved = doc.toJson(includeDeleted: false)
            let again = try ExcalidrawDocument.open(bytes: Data(saved.utf8))
            XCTAssertEqual(doc.elementsJson(includeDeleted: false), again.elementsJson(includeDeleted: false), name)
            XCTAssertTrue(try doc.exportSvg().hasPrefix("<svg"))
            XCTAssertFalse(doc.displayList(dark: false).items.isEmpty)
        }
    }

    func testObsidianFixturesOpenAndRoundTrip() throws {
        let names = try dataDir("obsidian").filter { ($0.hasSuffix(".md") && $0 != "SOURCES.md") || $0.hasSuffix(".excalidraw") }
        XCTAssertTrue(names.count >= 10)
        var opened = 0
        for name in names {
            let bytes = try data("obsidian/\(name)")
            let doc: ExcalidrawDocument
            do {
                doc = try ExcalidrawDocument.open(bytes: bytes)
            } catch let e as ExcalidrawError {
                // Corrupt/Truncated fixtures are expected to be rejected
                XCTAssertTrue(name.hasPrefix("Corrupt") || name.hasPrefix("Truncated"), "\(name): \(e)")
                continue
            }
            opened += 1
            _ = doc.displayList(dark: false)
            if doc.isObsidian() {
                // Opening normalizes some files (version bumps, as upstream's
                // restore does), so the first save may differ from the input;
                // saving again what was saved must then be byte-identical.
                let md = doc.toObsidianMarkdown(compress: nil)
                let again = try ExcalidrawDocument.open(bytes: Data(md.utf8))
                XCTAssertEqual(doc.elementIds(), again.elementIds(), name)
                XCTAssertEqual(md, again.toObsidianMarkdown(compress: nil), name)
            } else {
                _ = try ExcalidrawDocument.open(bytes: Data(doc.toJson(includeDeleted: false).utf8))
            }
        }
        XCTAssertTrue(opened >= names.count - 2)
    }

    func testElementsJsonIsAJsonArrayOfObjects() throws {
        let doc = ExcalidrawDocument.newEmpty()
        _ = try doc.createElement(elementType: "diamond", optsJson: #"{"x":1,"y":2,"width":3,"height":4}"#)
        let first = try obj(try jsonArray(doc.elementsJson(includeDeleted: false))[0])
        XCTAssertEqual("diamond", try str(try getValue(first, "type")))
        XCTAssertEqual(1.0, (try getValue(first, "x") as? NSNumber)?.doubleValue)
    }

    // app_state_files.rs

    func testAppStateBackgroundNameAndGrid() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        XCTAssertEqual("#ffffff", doc.viewBackgroundColor())
        XCTAssertNil(doc.name())
        XCTAssertEqual(GridSettings(size: 20.0, step: 5.0, enabled: false), doc.grid())

        doc.setGridModeEnabled(enabled: true)
        XCTAssertEqual(13.0, doc.setGridStep(step: 12.6))
        XCTAssertEqual(100.0, doc.setGridSize(size: 500.0))
        XCTAssertFalse(doc.canUndo(), "the grid is not undoable")
        XCTAssertEqual(GridSettings(size: 100.0, step: 13.0, enabled: true), doc.grid())

        doc.setViewBackgroundColor(color: "#ffc9c9")
        XCTAssertTrue(doc.undo())
        XCTAssertEqual("#ffffff", doc.viewBackgroundColor())
        XCTAssertTrue(doc.redo())

        // a rename joins the next undo step
        doc.setName(name: "plan")
        _ = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":10,"height":10}"#)
        XCTAssertTrue(doc.undo())
        XCTAssertNil(doc.name())
        XCTAssertEqual("#ffc9c9", doc.viewBackgroundColor())
        XCTAssertTrue(doc.redo())
        XCTAssertEqual("plan", doc.name())

        let appState = try obj(try getValue(try jsonObject(doc.toJson(includeDeleted: false)), "appState"))
        XCTAssertNil(appState["name"], "name is not saved")
        XCTAssertEqual(canon(true), canon(try getValue(appState, "gridModeEnabled")))
        let reopened = try ExcalidrawDocument.open(bytes: Data(doc.toJson(includeDeleted: false).utf8), measurer: Mono())
        XCTAssertEqual(doc.grid(), reopened.grid())
    }

    func testFilesAddReadAndSave() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let png = try fixture("smiley_embedded_v2.png")
        let id = doc.addFile(mimeType: "image/png", bytes: png)
        XCTAssertEqual(40, id.count)
        XCTAssertEqual([id], doc.fileIds())
        let data = try XCTUnwrap(doc.fileData(id: id), "no file")
        XCTAssertEqual("image/png", data.mimeType)
        XCTAssertTrue(data.dataUrl.hasPrefix("data:image/png;base64,"))
        XCTAssertEqual(png, doc.fileBytes(id: id))
        XCTAssertNil(doc.fileData(id: "missing"))
        XCTAssertFalse(doc.canUndo())
        // an existing id is kept
        XCTAssertEqual(id, doc.addFile(mimeType: "image/jpeg", bytes: Data([1, 2, 3]), id: id))
        XCTAssertEqual("image/png", doc.fileData(id: id)?.mimeType)
        var other = data
        other.id = "other"
        other.version = 2
        XCTAssertEqual(["other"], doc.addFiles(files: [data, other]))

        _ = try doc.createElement(elementType: "image", optsJson: #"{"x":0,"y":0,"width":10,"height":10,"fileId":"\#(id)"}"#)
        let files = try obj(try getValue(try jsonObject(doc.toJson(includeDeleted: false)), "files"))
        XCTAssertEqual(Set([id]), Set(files.keys))
        let reopened = try ExcalidrawDocument.open(bytes: Data(doc.toJson(includeDeleted: false).utf8), measurer: Mono())
        XCTAssertEqual(png, reopened.fileBytes(id: id))
    }

    func testANewFrameAdoptsTheElementsInsideIt() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let inside = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":50,"y":50,"width":50,"height":50}"#)
        let across = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":375,"y":50,"width":50,"height":50}"#)
        let frame = try doc.createElement(elementType: "frame", optsJson: #"{"x":0,"y":0,"width":400,"height":300}"#)
        XCTAssertEqual(canon(frame), canon(try el(doc, inside)["frameId"]))
        XCTAssertTrue(try el(doc, across)["frameId"] is NSNull)
        XCTAssertEqual([frame], doc.selection().elementIds)
        // one undo step: the frame goes and the rectangle leaves it
        XCTAssertTrue(doc.undo())
        XCTAssertTrue(try el(doc, inside)["frameId"] is NSNull)
        XCTAssertEqual(true, try el(doc, frame)["isDeleted"] as? Bool)
    }

    func testCreatingThenTypingTextIsOneUndoStep() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let rect = try doc.createElement(elementType: "rectangle", optsJson: #"{"x":0,"y":0,"width":200,"height":100}"#)
        let label = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"label"}"#, capture: .eventually)
        XCTAssertTrue(doc.bindText(containerId: rect, textId: label))
        XCTAssertEqual(rect, try el(doc, label)["containerId"] as? String)
        XCTAssertTrue(doc.undo())
        XCTAssertEqual(true, try el(doc, label)["isDeleted"] as? Bool)
        XCTAssertEqual(false, try el(doc, rect)["isDeleted"] as? Bool)
    }

    func testDoubleTapSaysWhatToEdit() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)
        let filled = try doc.createElement(
            elementType: "rectangle",
            optsJson: ##"{"x":0,"y":0,"width":200,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}"##
        )
        // empty canvas: a new text at the point, moved up half a line (a
        // lone selected shape would be the target wherever the tap lands)
        _ = doc.select(ids: [], deep: false)
        var target = try XCTUnwrap(doc.doubleTap(x: 500, y: 500, modifiers: none).editText)
        XCTAssertNil(target.textId)
        XCTAssertNil(target.containerId)
        XCTAssertEqual(500, target.x)
        XCTAssertLessThan(target.y, 500)
        // a filled shape: a new label at its centre
        _ = doc.select(ids: [], deep: false)
        target = try XCTUnwrap(doc.doubleTap(x: 20, y: 20, modifiers: none).editText)
        XCTAssertNil(target.textId)
        XCTAssertEqual(filled, target.containerId)
        XCTAssertEqual([100, 50], [target.x, target.y])
        // its label, once it has one
        let label = try doc.createElement(elementType: "text", optsJson: #"{"x":0,"y":0,"text":"hi"}"#)
        XCTAssertTrue(doc.bindText(containerId: filled, textId: label))
        _ = doc.select(ids: [], deep: false)
        XCTAssertEqual(label, doc.doubleTap(x: 20, y: 20, modifiers: none).editText?.textId)
        // Alt does nothing; nothing was created by any of these taps
        let alt = PointerModifiers(shift: false, ctrlOrCmd: false, alt: true)
        XCTAssertEqual(
            DoubleTapOutcome(enteredGroup: nil, editText: nil, embeddable: nil, cropping: nil),
            doc.doubleTap(x: 20, y: 20, modifiers: alt)
        )
        XCTAssertEqual(2, try jsonArray(doc.elementsJson(includeDeleted: false)).count)
    }

    func testInsertImagesSizesCentersAndSelects() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        doc.setZoom(zoom: 2)
        doc.setViewportSize(width: 1200, height: 800)
        // a PNG header: 1000 x 500
        let png = Data([
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 3, 232, 0, 0, 1, 244, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ] as [UInt8])
        let ids = try doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: png)], x: 100, y: 50)
        XCTAssertEqual(1, ids.count)
        let image = try el(doc, ids[0])
        // at most half the viewport (400px) on screen: 200 tall at zoom 2
        XCTAssertEqual([-100, -50, 400, 200], ["x", "y", "width", "height"].map { image[$0] as? Double })
        XCTAssertEqual([try XCTUnwrap(image["fileId"] as? String)], doc.fileIds())
        XCTAssertEqual(ids, doc.selection().elementIds)
        XCTAssertTrue(doc.undo())
        XCTAssertFalse(doc.canUndo())
        // a file that can't be read fails the call and changes nothing
        let before = doc.elementsJson(includeDeleted: true)
        XCTAssertThrowsError(try doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: Data([1, 2, 3]))], x: 0, y: 0))
        XCTAssertEqual(before, doc.elementsJson(includeDeleted: true))
    }

    func testObjectSnappingAndImageCropping() throws {
        let doc = ExcalidrawDocument.newEmpty(measurer: Mono())
        let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)
        func square(_ x: Int) throws -> String {
            try doc.createElement(
                elementType: "rectangle",
                optsJson: ##"{"x":\##(x),"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}"##
            )
        }
        let a = try square(0)
        _ = try square(200)
        _ = doc.select(ids: [], deep: false)
        // dragged to within the snap distance of the other square: aligned
        doc.setObjectsSnapModeEnabled(enabled: true)
        _ = doc.pointerDown(x: 50, y: 50, pointer: .mouse, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 100, y: 51, modifiers: none, pressure: 0.5)
        _ = try doc.pointerMove(x: 145, y: 53, modifiers: none, pressure: 0.5)
        XCTAssertFalse(doc.snapLines().isEmpty, "snap lines while dragging")
        _ = try doc.pointerUp(x: 145, y: 53, modifiers: none)
        let moved = try el(doc, a)
        XCTAssertEqual([100, 0], [moved["x"] as? Double, moved["y"] as? Double])
        XCTAssertTrue(doc.snapLines().isEmpty)

        // cropping an image starts and finishes
        let png = Data([
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ] as [UInt8])
        let ids = try doc.insertImages(images: [ImageInsert(mimeType: "image/png", bytes: png)], x: 500, y: 500)
        let image = try XCTUnwrap(ids.first)
        XCTAssertFalse(doc.startImageCropping(id: a), "a rectangle can't be cropped")
        XCTAssertTrue(doc.startImageCropping(id: image))
        XCTAssertEqual(image, doc.croppingElementId())
        doc.finishImageCropping()
        XCTAssertNil(doc.croppingElementId())
    }
}
