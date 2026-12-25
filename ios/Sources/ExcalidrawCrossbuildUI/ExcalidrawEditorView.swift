// UIKit only: built and tested on the iOS Simulator by the CI
// (.github/workflows/swift.yml, ExcalidrawEditorViewTests.swift).
//
// A ready-made editor view: a thin UIKit shell over `EditorController`
// (the logic, tested on Linux), the iOS counterpart of the Android
// `ExcalidrawEditorView`. It forwards touches (finger, Apple Pencil,
// pointer), draws `renderOperations` with `CoreGraphicsRenderer`, and hosts
// a `UITextView` for the controller's `TextEditSession`.
#if canImport(UIKit) && canImport(CoreGraphics)
import CoreGraphics
import CoreText
import ExcalidrawCrossbuild
import UIKit

public final class ExcalidrawEditorView: UIView, UITextViewDelegate {
    /// The logic; set its view with `controller.setView`.
    public let controller: EditorController
    private let renderer: CoreGraphicsRenderer
    private let images: SceneImages
    private var textView: UITextView?
    /// Stable ids for live touches.
    private var touchIds: [ObjectIdentifier: Int] = [:]
    private var nextTouchId = 1

    public init(document: ExcalidrawDocument, frame: CGRect = .zero) {
        let images = SceneImages(document: document)
        self.images = images
        renderer = CoreGraphicsRenderer(images: { images.image($0) })
        let translator = renderer.translator(zoom: 1)
        controller = EditorController(document: document, measure: translator.measure)
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        contentMode = .redraw
        controller.onInvalidate = { [weak self] in
            self?.setNeedsDisplay()
            self?.layoutTextView()
        }
        controller.onTextEdit = { [weak self] in self?.showTextView($0) }
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:))))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    // ---- API ----

    public var tool: Tool {
        get { controller.tool }
        set { controller.tool = newValue }
    }

    public var dark: Bool {
        get { controller.dark }
        set { controller.dark = newValue }
    }

    public var onChange: (() -> Void)? {
        get { controller.onChange }
        set { controller.onChange = newValue }
    }

    public var onToolChange: ((Tool) -> Void)? {
        get { controller.onToolChange }
        set { controller.onToolChange = newValue }
    }

    /// The text tool: the next tap starts a new text (see `EditorController.textTool`).
    public var textTool: Bool {
        get { controller.textTool }
        set { controller.textTool = newValue }
    }

    public var onTextToolChange: ((Bool) -> Void)? {
        get { controller.onTextToolChange }
        set { controller.onTextToolChange = newValue }
    }

    /// Called with an error the document threw.
    public var onError: ((Error) -> Void)? {
        get { controller.onError }
        set { controller.onError = newValue }
    }

    /// Shows the whole scene, at 100 % at most.
    public func zoomToFit(padding: Double = 30) {
        controller.setViewSize(width: Double(bounds.width), height: Double(bounds.height))
        controller.zoomToFit(padding: padding)
    }

    @discardableResult public func undo() -> Bool { controller.undo() }
    @discardableResult public func redo() -> Bool { controller.redo() }
    public func deleteSelection() { controller.deleteSelection() }

    /// Commits the text being edited.
    public func commitText() {
        let text = textView?.text
        closeTextView()
        controller.commitTextEdit(text)
    }

    // ---- drawing ----

    public override func layoutSubviews() {
        super.layoutSubviews()
        controller.setViewSize(width: Double(bounds.width), height: Double(bounds.height))
    }

    public override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        renderer.replay(controller.renderOperations(), in: ctx)
    }

    // ---- touches ----

    private func editorTouches(_ set: Set<UITouch>, end: Bool = false) -> [EditorTouch] {
        set.map { t in
            let key = ObjectIdentifier(t)
            let id: Int
            if let known = touchIds[key] { id = known } else {
                id = nextTouchId
                nextTouchId += 1
                touchIds[key] = id
            }
            if end { touchIds[key] = nil }
            let p = t.location(in: self)
            let kind: PointerKind
            switch t.type {
            case .pencil: kind = .pen
            case .indirectPointer: kind = .mouse
            default: kind = .touch
            }
            let pressure = t.maximumPossibleForce > 0 ? Double(t.force / t.maximumPossibleForce) : 0.5
            return EditorTouch(id: id, x: Double(p.x), y: Double(p.y), kind: kind, pressure: pressure)
        }
    }

    private func modifiers(_ event: UIEvent?) -> PointerModifiers {
        let f = event?.modifierFlags ?? []
        return PointerModifiers(shift: f.contains(.shift), ctrlOrCmd: f.contains(.command) || f.contains(.control),
                                alt: f.contains(.alternate))
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let text = textView?.text
        if textView != nil { closeTextView() }
        controller.touchesBegan(editorTouches(touches), modifiers: modifiers(event),
                                time: event?.timestamp ?? 0, textEditText: text)
    }

    public override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        controller.touchesMoved(editorTouches(touches), modifiers: modifiers(event))
    }

    public override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        controller.touchesEnded(editorTouches(touches, end: true), modifiers: modifiers(event), time: event?.timestamp ?? 0)
    }

    public override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        controller.touchesCancelled(editorTouches(touches, end: true))
    }

    @objc private func hovered(_ g: UIHoverGestureRecognizer) {
        guard g.state == .changed else { return }
        let p = g.location(in: self)
        controller.hover(x: Double(p.x), y: Double(p.y), kind: .mouse)
    }

    // ---- text editing ----

    private func showTextView(_ s: TextEditSession) {
        closeTextView()
        let tv = UITextView()
        tv.backgroundColor = .clear
        tv.textContainerInset = .zero
        tv.textContainer.lineFragmentPadding = 0
        tv.isScrollEnabled = false
        tv.autocorrectionType = .no
        tv.spellCheckingType = .no
        tv.text = s.initialText
        tv.delegate = self
        let c = s.style.color
        tv.textColor = UIColor(red: CGFloat(c.red), green: CGFloat(c.green), blue: CGFloat(c.blue), alpha: CGFloat(c.alpha))
        tv.textAlignment = s.style.textAlign == "center" ? .center : s.style.textAlign == "right" ? .right : .left
        addSubview(tv)
        textView = tv
        layoutTextView()
        tv.becomeFirstResponder()
        if s.textId != nil { tv.selectAll(nil) }
    }

    private func layoutTextView() {
        guard let tv = textView, let s = controller.textEdit else { return }
        let size = s.fontSize(zoom: controller.zoom)
        tv.font = BundledFonts.font(css: s.style.fontFamilyCss, size: size) as UIFont
        // a label wraps at the label box's width; free text doesn't wrap
        let wrapWidth = s.wraps ? CGFloat(controller.textEditBox(contentWidth: 0, contentHeight: 0)?.width ?? 1) : .greatestFiniteMagnitude
        let natural = tv.sizeThatFits(CGSize(width: wrapWidth, height: .greatestFiniteMagnitude))
        guard let box = controller.textEditBox(contentWidth: Double(natural.width), contentHeight: Double(natural.height))
        else { return }
        tv.transform = .identity
        tv.frame = CGRect(x: box.left, y: box.top, width: box.width, height: box.height)
        if s.style.angle != 0 {
            let dx = CGFloat(box.pivotX) - tv.center.x
            let dy = CGFloat(box.pivotY) - tv.center.y
            tv.transform = CGAffineTransform(translationX: dx, y: dy).rotated(by: CGFloat(s.style.angle))
                .translatedBy(x: -dx, y: -dy)
        }
    }

    public func textViewDidChange(_ textView: UITextView) { layoutTextView() }

    public func textViewDidEndEditing(_ textView: UITextView) {
        if textView === self.textView { commitText() }
    }

    private func closeTextView() {
        let tv = textView
        textView = nil
        tv?.delegate = nil
        tv?.removeFromSuperview()
    }
}
#endif
