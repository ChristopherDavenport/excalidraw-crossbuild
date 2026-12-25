import ExcalidrawCrossbuild
import Foundation

/// The text being edited, platform-neutral: where the edit box goes and how
/// the text is applied. A port of the web editor's `TextEditorController`
/// (web/packages/excalidraw-crossbuild-lit/src/text-editor.ts, after upstream's
/// `textWysiwyg` and App.tsx's `startTextEditing`), without the text field:
/// a view hosts one (`ExcalidrawEditorView` a `UITextView`), styles it from
/// `style` and `fontFamilyCss`, places it with `layout`, and calls
/// `EditorController.commitTextEdit` with its text.
///
/// DEVIATION (as the web editor): upstream updates the element on every
/// input; here the text is applied once, at commit, because `setText`
/// commits an undo step per call.
public final class TextEditSession {
    /// upstream's `BOUND_TEXT_PADDING` (constants.ts).
    public static let boundTextPadding = 5.0

    /// upstream's `FONT_FAMILY` (constants.ts): CSS family name by id.
    static let fontFamilyNames: [Int: String] = [
        1: "Virgil", 2: "Helvetica", 3: "Cascadia", 5: "Excalifont", 6: "Nunito",
        7: "Lilita One", 8: "Comic Shanns", 9: "Liberation Sans", 10: "Assistant",
    ]

    /// Unitless line heights (`FONT_METADATA` metrics), for new text before it exists.
    static let lineHeights: [Int: Double] = [
        1: 1.25, 2: 1.15, 3: 1.2, 5: 1.25, 6: 1.35, 7: 1.15, 8: 1.25, 9: 1.15, 10: 1.25,
    ]

    /// upstream's `getFontFamilyString` (utils.ts) with
    /// `getFontFamilyFallbacks`: the CSS font-family for a font id, or for a
    /// family `name` (a string `fontFamily`). Both nil: Excalifont.
    public static func fontFamilyCss(id: Int?, name: String? = nil) -> String {
        let i = id ?? 5
        let generic = i == 3 || i == 8 ? "monospace" : "sans-serif"
        let fallbacks = i == 5 ? ["Xiaolai", generic, "Segoe UI Emoji"] : [generic, "Segoe UI Emoji"]
        guard let n = name ?? fontFamilyNames[i] else { return "Segoe UI Emoji" }
        let quoted = n.contains(where: { $0.isWhitespace }) ? "\"\(n)\"" : n
        return ([quoted] + fallbacks).joined(separator: ", ")
    }

    /// JS `Math.round` (half up).
    static func jsRound(_ v: Double) -> Double { (v + 0.5).rounded(.down) }

    /// upstream's `getBoundTextMaxWidth` / `getBoundTextMaxHeight`
    /// (textElement.ts / containerCache): the room for a label in a
    /// container of `type`, `width` × `height`.
    public static func labelBox(type: String, width: Double, height: Double) -> (width: Double, height: Double) {
        let p = boundTextPadding * 2
        switch type {
        case "ellipse": return (jsRound(width / 2 * 2.0.squareRoot()) - p, jsRound(height / 2 * 2.0.squareRoot()) - p)
        case "diamond": return (jsRound(width / 2) - p, jsRound(height / 2) - p)
        default: return (width - p, height - p)
        }
    }

    /// A label's container, scene coordinates.
    public struct Container: Equatable {
        public var id: String
        public var type: String
        public var x: Double
        public var y: Double
        public var width: Double
        public var height: Double
        public var angle: Double
    }

    /// The text's style (the existing element's, or the current item's for new text).
    public struct Style: Equatable {
        public var x: Double
        public var y: Double
        public var width: Double
        public var height: Double
        /// Radians, clockwise.
        public var angle: Double
        public var fontSize: Double
        /// A font id; nil with `fontFamilyName`.
        public var fontFamilyId: Int?
        /// A string `fontFamily`.
        public var fontFamilyName: String?
        public var lineHeight: Double
        public var textAlign: String
        public var verticalAlign: String
        public var strokeColor: String
        /// 0...100.
        public var opacity: Double

        /// The CSS font-family list (see `fontFamilyCss`).
        public var fontFamilyCss: String { TextEditSession.fontFamilyCss(id: fontFamilyId, name: fontFamilyName) }
        /// The text colour (`CssColor`), opacity applied.
        public var color: RGBA { withAlpha(CssColor.parse(strokeColor, fallback: .black), opacity / 100) }
    }

    /// Where the edit box goes, in view units: its box, and the point it
    /// turns about by `style.angle`.
    public struct Box: Equatable {
        public var left: Double
        public var top: Double
        public var width: Double
        public var height: Double
        public var pivotX: Double
        public var pivotY: Double
    }

    public let doc: ExcalidrawDocument
    /// The existing text element, or nil for a new one.
    public let textId: String?
    /// The label's container.
    public let container: Container?
    /// For a new free text: the point given to `newTextElement`.
    public let at: (x: Double, y: Double)?
    public let style: Style
    /// The text the field starts with (upstream edits a label's `originalText`).
    public let initialText: String
    /// Options for `createElement` (new text).
    let createOpts: [String: Any]

    /// Soft-wrapped (a label) or not (free text).
    public var wraps: Bool { container != nil }

    init(doc: ExcalidrawDocument, textId: String?, container: Container?, at: (x: Double, y: Double)?,
         style: Style, initialText: String, createOpts: [String: Any]) {
        self.doc = doc
        self.textId = textId
        self.container = container
        self.at = at
        self.style = style
        self.initialText = initialText
        self.createOpts = createOpts
    }

    // ---- opening ----

    /// The session for what the document said to edit (`doubleTap`'s
    /// `editText`, or a sticky note's `editTextInContainer`): an existing
    /// text, a container's label (its bound text, or a new one), or a new
    /// text at the target's point. Nil if the element is gone.
    public static func open(_ doc: ExcalidrawDocument, target: TextEditTarget) -> TextEditSession? {
        if let t = target.textId { return editText(doc, textId: t) }
        if let c = target.containerId { return editLabel(doc, containerId: c) }
        return startNewText(doc, x: target.x, y: target.y)
    }

    /// Edits an existing text element (a label edits in its container).
    public static func editText(_ doc: ExcalidrawDocument, textId: String) -> TextEditSession? {
        guard let el = parse(doc.elementJson(id: textId)), el["type"] as? String == "text" else { return nil }
        let container = (el["containerId"] as? String).flatMap { containerOf(doc, $0) }
        let family = el["fontFamily"]
        let style = Style(
            x: num(el["x"], 0), y: num(el["y"], 0), width: num(el["width"], 0), height: num(el["height"], 0),
            angle: num(el["angle"], 0), fontSize: num(el["fontSize"], 20),
            fontFamilyId: family == nil ? 5 : (family as? NSNumber)?.intValue, fontFamilyName: family as? String,
            lineHeight: num(el["lineHeight"], 1.25), textAlign: el["textAlign"] as? String ?? "left",
            verticalAlign: el["verticalAlign"] as? String ?? "top",
            strokeColor: el["strokeColor"] as? String ?? "#1e1e1e", opacity: num(el["opacity"], 100)
        )
        let text = el["originalText"] as? String ?? el["text"] as? String ?? ""
        return TextEditSession(doc: doc, textId: textId, container: container, at: nil, style: style,
                               initialText: text, createOpts: [:])
    }

    /// Edits a shape's label: its bound text, or a new one.
    public static func editLabel(_ doc: ExcalidrawDocument, containerId: String) -> TextEditSession? {
        guard let raw = parse(doc.elementJson(id: containerId)), let container = containerOf(doc, containerId) else { return nil }
        let bound = (raw["boundElements"] as? [[String: Any]])?.first { $0["type"] as? String == "text" }
        if let id = bound?["id"] as? String, parse(doc.elementJson(id: id)) != nil {
            return editText(doc, textId: id)
        }
        let item = currentItem(doc)
        // upstream's `startTextEditing` for a container: centered, middle.
        var style = newStyle(item, x: container.x, y: container.y)
        style.textAlign = "center"
        style.verticalAlign = "middle"
        style.angle = container.angle
        return TextEditSession(doc: doc, textId: nil, container: container, at: nil, style: style,
                               initialText: "", createOpts: newOpts(item, style))
    }

    /// Starts a new text at scene point (x, y), as upstream's
    /// `startTextEditing` without a container: the `x`, `y` given to
    /// `newTextElement`, which offsets them by the text's alignment.
    public static func startNewText(_ doc: ExcalidrawDocument, x: Double, y: Double) -> TextEditSession {
        let item = currentItem(doc)
        let style = newStyle(item, x: x, y: y)
        return TextEditSession(doc: doc, textId: nil, container: nil, at: (x, y), style: style,
                               initialText: "", createOpts: newOpts(item, style))
    }

    // ---- layout ----

    /// upstream's `updateWysiwygStyle`, as the web editor's `layout`: the
    /// edit box at `zoom` (points per scene unit) for content
    /// `contentWidth` × `contentHeight` view units big (the text field's
    /// natural size; a label's width is the label box). `toView` maps a
    /// scene point to the view.
    public func layout(
        zoom: Double, toView: (Double, Double) -> (x: Double, y: Double),
        contentWidth: Double, contentHeight: Double
    ) -> Box {
        let lineHeightPx = style.fontSize * zoom * style.lineHeight
        let h = max(lineHeightPx, contentHeight)
        if let c = container {
            let box = Self.labelBox(type: c.type, width: c.width, height: c.height)
            let w = max(1, box.width * zoom)
            let v = toView(c.x + c.width / 2, c.y + c.height / 2)
            let room = box.height * zoom
            let top: Double
            switch style.verticalAlign {
            case "top": top = v.y - room / 2
            case "bottom": top = v.y + room / 2 - h
            default: top = v.y - h / 2
            }
            return Box(left: v.x - w / 2, top: top, width: w, height: h, pivotX: v.x, pivotY: v.y)
        }
        let w = max(contentWidth, 1) + 1
        let k = style.textAlign == "center" ? 0.5 : style.textAlign == "right" ? 1.0 : 0
        let anchorX = at?.x ?? (style.x + style.width * k)
        let v = toView(anchorX, at?.y ?? style.y)
        let left = v.x - w * k
        if textId != nil {
            // An existing text turns about its own center.
            let p = toView(style.x + style.width / 2, style.y + style.height / 2)
            return Box(left: left, top: v.y, width: w, height: h, pivotX: p.x, pivotY: p.y)
        }
        return Box(left: left, top: v.y, width: w, height: h, pivotX: left + w / 2, pivotY: v.y + h / 2)
    }

    /// The edit box's font size in view units.
    public func fontSize(zoom: Double) -> Double { style.fontSize * zoom }

    // ---- commit ----

    /// upstream's `handleSubmit`: applies `text`, then selects it (a label's
    /// container). New text left blank creates nothing; an emptied text is
    /// deleted (by `setText`). As upstream's `onSubmit`, the selection is set
    /// before the call that makes the undo step, so they undo together; a
    /// new label is created with `.eventually` and bound in one step.
    /// Errors are thrown after nothing or the creation only.
    public func commit(_ text: String) throws {
        func select(_ id: String?) { if let id { _ = doc.select(ids: [id], deep: false) } }
        let blank = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if let textId {
            // a label's container stays selected even when its text is emptied
            select(container?.id ?? (blank ? nil : textId))
            _ = try doc.setText(textId: textId, text: text)
        } else if !blank {
            var opts = createOpts
            opts["text"] = text
            let json = String(data: try JSONSerialization.data(withJSONObject: opts, options: [.sortedKeys]), encoding: .utf8) ?? "{}"
            if let container {
                // Created, then bound like the bind-text action: one undo step.
                let id = try doc.createElement(elementType: "text", optsJson: json, capture: .eventually)
                select(container.id)
                _ = doc.bindText(containerId: container.id, textId: id)
            } else {
                // (`createElement` selects the new text.)
                _ = try doc.createElement(elementType: "text", optsJson: json, capture: nil)
            }
        }
    }

    // ---- helpers ----

    static func parse(_ json: String?) -> [String: Any]? {
        guard let json, let data = json.data(using: .utf8),
              let el = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return (el["isDeleted"] as? Bool) == true ? nil : el
    }

    static func num(_ v: Any?, _ fallback: Double) -> Double { (v as? NSNumber)?.doubleValue ?? fallback }

    static func containerOf(_ doc: ExcalidrawDocument, _ id: String) -> Container? {
        guard let c = parse(doc.elementJson(id: id)) else { return nil }
        return Container(id: id, type: c["type"] as? String ?? "rectangle", x: num(c["x"], 0), y: num(c["y"], 0),
                         width: num(c["width"], 0), height: num(c["height"], 0), angle: num(c["angle"], 0))
    }

    static func currentItem(_ doc: ExcalidrawDocument) -> [String: Any] {
        parse(doc.currentItem()) ?? [:]
    }

    static func newStyle(_ item: [String: Any], x: Double, y: Double) -> Style {
        let family = item["currentItemFontFamily"]
        let id = family == nil ? 5 : (family as? NSNumber)?.intValue
        return Style(
            x: x, y: y, width: 0, height: 0, angle: 0, fontSize: num(item["currentItemFontSize"], 20),
            fontFamilyId: id, fontFamilyName: family as? String,
            lineHeight: id.flatMap { lineHeights[$0] } ?? 1.25,
            textAlign: item["currentItemTextAlign"] as? String ?? "left", verticalAlign: "top",
            strokeColor: item["currentItemStrokeColor"] as? String ?? "#1e1e1e",
            opacity: num(item["currentItemOpacity"], 100)
        )
    }

    /// upstream's `startTextEditing` options for `newTextElement`.
    static func newOpts(_ item: [String: Any], _ style: Style) -> [String: Any] {
        var opts: [String: Any] = [
            "x": style.x, "y": style.y, "strokeColor": style.strokeColor, "opacity": style.opacity,
            "fontSize": style.fontSize, "textAlign": style.textAlign, "verticalAlign": style.verticalAlign,
        ]
        if let name = style.fontFamilyName { opts["fontFamily"] = name } else if let id = style.fontFamilyId { opts["fontFamily"] = id }
        for k in ["BackgroundColor", "FillStyle", "StrokeWidth", "StrokeStyle", "Roughness"] {
            if let v = item["currentItem\(k)"] { opts[k.prefix(1).lowercased() + k.dropFirst()] = v }
        }
        return opts
    }
}
