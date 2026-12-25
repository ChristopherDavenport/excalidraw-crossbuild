import ExcalidrawCrossbuild
import Foundation

/// One touch of an input event, in view coordinates (points).
public struct EditorTouch: Equatable {
    /// Stable for the touch's life (UIKit: `ObjectIdentifier(UITouch)`'s hash).
    public var id: Int
    public var x: Double
    public var y: Double
    public var kind: PointerKind
    /// The raw pressure, 0...1 (a pen's; see `EditorInput.pressureOf`).
    public var pressure: Double

    public init(id: Int, x: Double, y: Double, kind: PointerKind = .touch, pressure: Double = 0.5) {
        self.id = id
        self.x = x
        self.y = y
        self.kind = kind
        self.pressure = pressure
    }
}

/// The editor's logic, platform-neutral: the native counterpart of the web
/// `<excalidraw-editor>` (web/packages/excalidraw-crossbuild-lit/src/
/// excalidraw-editor.ts), a port of the Android library's
/// `ExcalidrawEditorView` (android/excalidraw/src/main/kotlin/excalidraw/
/// mobile/ExcalidrawEditorView.kt) without the view: it owns the document,
/// the view transform, the tool, and the text being edited, takes abstract
/// touch events, and gives the `RenderOp`s to paint. `ExcalidrawEditorView`
/// (UIKit) forwards its touches here and replays `renderOperations`.
///
/// Coordinates: `zoom` is points per scene unit, and `scrollX` / `scrollY`
/// the scene point at the view's top left; touch points are view points.
public final class EditorController {
    public let doc: ExcalidrawDocument

    /// The active tool. Drawing ends back at `.selection` unless `toolLocked`.
    /// Setting it ends `textTool`.
    public var tool: Tool = .selection {
        didSet {
            textTool = false
            guard tool != oldValue else { return }
            doc.setActiveTool(tool: tool, locked: toolLocked)
            onToolChange?(tool)
            onInvalidate?()
        }
    }

    /// The text tool, which is not a core tool (as the web editor's "text"):
    /// the document keeps `.selection` while a tap starts a new text at the
    /// tap. It ends after that tap unless `toolLocked`.
    public var textTool: Bool {
        get { textToolOn }
        set {
            guard newValue != textToolOn else { return }
            if newValue { tool = .selection }
            textToolOn = newValue
            onTextToolChange?(newValue)
            onInvalidate?()
        }
    }
    private var textToolOn = false

    /// Keeps `tool` after each drawing.
    public var toolLocked = false {
        didSet { doc.setActiveTool(tool: tool, locked: toolLocked) }
    }

    /// Draws the dark theme.
    public var dark = false {
        didSet { if dark != oldValue { onInvalidate?() } }
    }

    /// Whether the device has a touch screen (picks the form factor).
    public var touchScreen = true {
        didSet { syncDocView() }
    }

    public private(set) var zoom = 1.0
    public private(set) var scrollX = 0.0
    public private(set) var scrollY = 0.0
    /// The view's size in points.
    public private(set) var viewSize: (width: Double, height: Double) = (0, 0)

    /// Called after the document's elements changed through the editor.
    public var onChange: (() -> Void)?
    /// Called when the active tool changes (also when the document changes it).
    public var onToolChange: ((Tool) -> Void)?
    /// Called when `textTool` changes.
    public var onTextToolChange: ((Bool) -> Void)?
    /// Called when a text edit opens (`textEdit` is set): the view shows its text field.
    public var onTextEdit: ((TextEditSession) -> Void)?
    /// Called when the view must redraw.
    public var onInvalidate: (() -> Void)?
    /// Called with an error the document threw.
    public var onError: ((Error) -> Void)?

    /// The text being edited, if any.
    public private(set) var textEdit: TextEditSession?

    /// Text advances, for frame names (see `TextMeasure`).
    public var measure: TextMeasure

    /// The pointer kind of the last gesture (sizes the transform handles).
    public private(set) var lastPointerKind: PointerKind = .touch

    /// The touch whose gesture goes to the document.
    private var pointerId: Int?
    /// The touch of a tap with the text tool.
    private var textPointerId: Int?
    /// The scene point of the gesture's last event.
    private var lastPoint: (x: Double, y: Double)?
    /// The elements' JSON before the gesture in progress, to detect edits.
    private var before: String?
    /// Finger touches down, by id, in order: view points.
    private var touches: [(id: Int, x: Double, y: Double)] = []
    private var pinch: EditorInput.Pinch?
    /// The last tap (time, view point), for a double tap.
    private var lastTap: (time: TimeInterval, x: Double, y: Double)?
    private var formFactor: FormFactor?

    public init(document: ExcalidrawDocument, measure: @escaping TextMeasure = { text, _, size in
        Double(text.utf16.count) * size * 0.6
    }) {
        doc = document
        self.measure = measure
        doc.setActiveTool(tool: tool, locked: toolLocked)
    }

    // ---- view ----

    public var view: EditorInput.View { EditorInput.View(zoom: zoom, scrollX: scrollX, scrollY: scrollY) }

    /// Sets zoom (clamped) and scroll.
    public func setView(zoom: Double, scrollX: Double, scrollY: Double) {
        self.zoom = EditorInput.clampZoom(zoom)
        self.scrollX = scrollX
        self.scrollY = scrollY
        syncDocView()
        onInvalidate?()
    }

    /// 100 %, the scene origin at the top left.
    public func resetView() { setView(zoom: 1, scrollX: 0, scrollY: 0) }

    /// Shows the whole scene, centered, with `padding` points around it; at
    /// 100 % if it is smaller than the view. Does nothing before the view has
    /// a size.
    public func zoomToFit(padding: Double = 30) {
        let (w, h) = viewSize
        guard w > 0, h > 0 else { return }
        var x1 = Double.infinity, y1 = Double.infinity, x2 = -Double.infinity, y2 = -Double.infinity
        for id in doc.elementIds() {
            guard let b = doc.elementBounds(id: id) else { continue }
            let (c, s) = (cos(b.angle), sin(b.angle))
            for (x, y) in [(b.x1, b.y1), (b.x2, b.y1), (b.x2, b.y2), (b.x1, b.y2)] {
                let px = b.cx + (x - b.cx) * c - (y - b.cy) * s
                let py = b.cy + (x - b.cx) * s + (y - b.cy) * c
                x1 = min(x1, px)
                y1 = min(y1, py)
                x2 = max(x2, px)
                y2 = max(y2, py)
            }
        }
        guard x1 <= x2, y1 <= y2 else { return resetView() }
        let fit = min((w - 2 * padding) / max(x2 - x1, 1), (h - 2 * padding) / max(y2 - y1, 1))
        let z = min(1, EditorInput.clampZoom(fit))
        setView(zoom: z, scrollX: (x1 + x2) / 2 - w / (2 * z), scrollY: (y1 + y2) / 2 - h / (2 * z))
    }

    /// The view was resized (points).
    public func setViewSize(width: Double, height: Double) {
        viewSize = (width, height)
        syncDocView()
        onInvalidate?()
    }

    /// The part of the scene on screen.
    public func visibleScene() -> Bounds? {
        guard viewSize.width > 0, viewSize.height > 0 else { return nil }
        let a = view.toScene(0, 0)
        let b = view.toScene(viewSize.width, viewSize.height)
        return Bounds(x1: a.x, y1: a.y, x2: b.x, y2: b.y)
    }

    /// Tells the document the viewport size, zoom and form factor (the web editor's `syncDocView`).
    private func syncDocView() {
        let (w, h) = viewSize
        guard w > 0, h > 0 else { return }
        doc.setViewportSize(width: w, height: h)
        doc.setZoom(zoom: zoom)
        let form = EditorInput.formFactorOf(width: w, height: h, touchScreen: touchScreen)
        if form != formFactor {
            formFactor = form
            doc.setFormFactor(formFactor: form)
        }
    }

    // ---- drawing ----

    /// The operations painting the view, `viewSize` points big (default:
    /// the last `setViewSize`), in view coordinates: the view transform, the
    /// scene culled to the visible rect (without the text being edited),
    /// then the overlays.
    public func renderOperations(viewSize size: (width: Double, height: Double)? = nil) -> [RenderOp] {
        if let size, size != viewSize { setViewSize(width: size.width, height: size.height) }
        var ops: [RenderOp] = [.save, .scale(sx: zoom, sy: zoom, cx: 0, cy: 0), .translate(x: -scrollX, y: -scrollY)]
        let list = doc.displayList(dark: dark, viewport: visibleScene())
        ops.append(.fillBackground(CssColor.parse(list.backgroundColor, fallback: .white)))
        let hidden = textEdit?.textId
        let translator = DisplayListTranslator(zoom: zoom, measure: measure)
        for item in list.items where item.elementId != hidden { translator.append(item, to: &ops) }
        ops += OverlayOperations.operations(doc, zoom: zoom, pointer: lastPointerKind, dark: dark)
        ops.append(.restore)
        return ops
    }

    // ---- commands ----

    @discardableResult public func undo() -> Bool { edit { doc.undo() } ?? false }
    @discardableResult public func redo() -> Bool { edit { doc.redo() } ?? false }

    /// Deletes the selected elements.
    public func deleteSelection() { _ = edit { try doc.deleteElements(ids: nil) } }

    /// Redraws after a change made to `doc` outside the editor.
    public func refresh() { onInvalidate?() }

    private func guarded<T>(_ run: () throws -> T) -> T? {
        do { return try run() } catch {
            onError?(error)
            return nil
        }
    }

    /// Runs an edit, and calls `onChange` if the elements' JSON changed (the web editor's `edit`).
    private func edit<T>(_ run: () throws -> T) -> T? {
        let old = doc.elementsJson(includeDeleted: true)
        let result = guarded(run)
        if doc.elementsJson(includeDeleted: true) != old { onChange?() }
        onInvalidate?()
        return result
    }

    // ---- text editing ----

    /// Opens the text editor on `target` (committing any open one).
    public func beginTextEdit(_ target: TextEditTarget) {
        commitTextEdit(nil)
        guard let s = TextEditSession.open(doc, target: target) else { return }
        textEdit = s
        onTextEdit?(s)
        onInvalidate?()
    }

    /// Applies `text` (nil: the session's initial text, unchanged) and
    /// closes the editor: one undo step, `onChange` if it edited elements.
    public func commitTextEdit(_ text: String?) {
        guard let s = textEdit else { return }
        textEdit = nil
        let value = text ?? s.initialText
        if text != nil || s.textId == nil {
            _ = edit { try s.commit(value) }
        } else {
            onInvalidate?()
        }
    }

    /// The text field's box in view points (see `TextEditSession.layout`).
    public func textEditBox(contentWidth: Double, contentHeight: Double) -> TextEditSession.Box? {
        textEdit?.layout(zoom: zoom, toView: { self.view.toView($0, $1) },
                         contentWidth: contentWidth, contentHeight: contentHeight)
    }

    // ---- input ----

    private let none = PointerModifiers(shift: false, ctrlOrCmd: false, alt: false)

    /// Touches went down. A press while text is edited commits it first
    /// (the view passes `textEditText`, the field's text).
    public func touchesBegan(_ began: [EditorTouch], modifiers: PointerModifiers? = nil,
                             time: TimeInterval, textEditText: String? = nil) {
        let m = modifiers ?? none
        for t in began {
            if textEdit != nil { commitTextEdit(textEditText) }
            if t.kind == .touch {
                touches.append((t.id, t.x, t.y))
                if touches.count >= 2 {
                    startPinch(t, m)
                    continue
                }
            }
            if pointerId != nil || textPointerId != nil { continue }
            if textTool {
                // the text tool's tap is not forwarded to the document
                textPointerId = t.id
                continue
            }
            pointerId = t.id
            lastPointerKind = t.kind
            let p = view.toScene(t.x, t.y)
            lastPoint = p
            before = doc.elementsJson(includeDeleted: true)
            _ = doc.pointerDown(x: p.x, y: p.y, pointer: t.kind, modifiers: m,
                                pressure: EditorInput.pressureOf(t.kind, t.pressure))
            onInvalidate?()
        }
    }

    /// Touches moved (each touch with its latest point; coalesced samples
    /// may be passed as several events).
    public func touchesMoved(_ moved: [EditorTouch], modifiers: PointerModifiers? = nil) {
        let m = modifiers ?? none
        for t in moved {
            if let i = touches.firstIndex(where: { $0.id == t.id }) { touches[i] = (t.id, t.x, t.y) }
        }
        if pinch != nil {
            movePinch()
            return
        }
        guard let id = pointerId, let t = moved.last(where: { $0.id == id }) else { return }
        let p = view.toScene(t.x, t.y)
        lastPoint = p
        _ = guarded { try doc.pointerMove(x: p.x, y: p.y, modifiers: m, pressure: EditorInput.pressureOf(lastPointerKind, t.pressure)) }
        onInvalidate?()
    }

    /// Touches lifted.
    public func touchesEnded(_ ended: [EditorTouch], modifiers: PointerModifiers? = nil, time: TimeInterval) {
        let m = modifiers ?? none
        for t in ended {
            let wasPinch = pinch != nil
            releaseTouch(t.id)
            if t.id == textPointerId {
                textPointerId = nil
                if wasPinch { continue }
                let p = view.toScene(t.x, t.y)
                if !toolLocked { textTool = false }
                beginTextEdit(TextEditTarget(textId: nil, containerId: nil, x: p.x, y: p.y))
                continue
            }
            guard t.id == pointerId, !wasPinch else { continue }
            pointerId = nil
            let p = view.toScene(t.x, t.y)
            let result = guarded { try doc.pointerUp(x: p.x, y: p.y, modifiers: m) }
            var editLabel: String?
            if let result {
                if result.activeTool.tool != tool { tool = result.activeTool.tool }
                editLabel = result.editTextInContainer
            }
            finishGesture()
            if let editLabel {
                beginTextEdit(TextEditTarget(textId: nil, containerId: editLabel, x: p.x, y: p.y))
            } else if tool == .selection {
                // A double tap: two taps within 300 ms and 30 pt.
                if let last = lastTap, EditorInput.isDoubleTap(lastTime: last.time, lastX: last.x, lastY: last.y,
                                                               time: time, x: t.x, y: t.y) {
                    lastTap = nil
                    doubleTap(p.x, p.y, m)
                } else {
                    lastTap = (time, t.x, t.y)
                }
            }
        }
    }

    /// The system took the touches.
    public func touchesCancelled(_ cancelled: [EditorTouch]) {
        if let id = pointerId {
            pointerId = nil
            let p = lastPoint ?? cancelled.first(where: { $0.id == id }).map { view.toScene($0.x, $0.y) } ?? (0, 0)
            _ = guarded { try doc.pointerCancel(x: p.x, y: p.y) }
            finishGesture()
        }
        textPointerId = nil
        touches.removeAll()
        pinch = nil
    }

    /// A mouse or pen moved with no button down (UIKit's hover): the line
    /// being placed point by point follows it, and the line editor
    /// highlights the point under it.
    public func hover(x: Double, y: Double, kind: PointerKind, modifiers: PointerModifiers? = nil) {
        guard pointerId == nil, kind != .touch, doc.isPlacingPoints() || doc.lineEditor() != nil else { return }
        lastPointerKind = kind
        let p = view.toScene(x, y)
        _ = guarded { try doc.pointerMove(x: p.x, y: p.y, modifiers: modifiers ?? none, pressure: 0.5) }
        onInvalidate?()
    }

    /// upstream's `handleCanvasDoubleClick`, in the core (`doubleTap`): it
    /// opens a line editor, enters a group or opens the crop editor itself,
    /// and says which text to edit.
    private func doubleTap(_ x: Double, _ y: Double, _ m: PointerModifiers) {
        let outcome = edit { doc.doubleTap(x: x, y: y, modifiers: m) }
        if let target = outcome?.editText { beginTextEdit(target) }
    }

    /// A second finger went down: upstream's `updateGestureOnPointerDown`,
    /// as the web editor's `startPinch`. The first finger's gesture ends where
    /// it is: a drawing as the core ends it for a second pointer down
    /// (nothing is drawn), a selection gesture as a cancel. Then the two
    /// fingers pan and zoom, and nothing reaches the document until every
    /// finger is up.
    private func startPinch(_ t: EditorTouch, _ m: PointerModifiers) {
        if pointerId != nil, touches.count == 2 {
            pointerId = nil
            let p = view.toScene(t.x, t.y)
            if tool != .selection, tool != .lasso {
                _ = doc.pointerDown(x: p.x, y: p.y, pointer: .touch, modifiers: m, pressure: 0.5)
            }
            let l = lastPoint ?? p
            _ = guarded { try doc.pointerCancel(x: l.x, y: l.y) }
            let active = doc.activeTool().tool
            if active != tool { tool = active }
            finishGesture()
        }
        guard touches.count == 2 else { return }
        let a = touches[0], b = touches[1]
        pinch = EditorInput.Pinch(ax: a.x, ay: a.y, bx: b.x, by: b.y, initialZoom: zoom)
    }

    private func movePinch() {
        guard let p = pinch, touches.count == 2 else { return }
        let a = touches[0], b = touches[1]
        let next = p.move(view, ax: a.x, ay: a.y, bx: b.x, by: b.y)
        setView(zoom: next.zoom, scrollX: next.scrollX, scrollY: next.scrollY)
    }

    /// A touch ended; the pinch ends with the last finger.
    private func releaseTouch(_ id: Int) {
        guard let i = touches.firstIndex(where: { $0.id == id }) else { return }
        touches.remove(at: i)
        if touches.isEmpty { pinch = nil }
    }

    /// Calls `onChange` if the gesture edited elements.
    private func finishGesture() {
        let old = before
        before = nil
        if let old, doc.elementsJson(includeDeleted: true) != old { onChange?() }
        onInvalidate?()
    }
}
