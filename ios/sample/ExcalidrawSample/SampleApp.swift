import ExcalidrawCrossbuild
import ExcalidrawCrossbuildUI
import SwiftUI
import UIKit

@main
struct SampleApp: App {
    var body: some Scene {
        WindowGroup { EditorScreen().ignoresSafeArea() }
    }
}

struct EditorScreen: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> EditorViewController { EditorViewController() }
    func updateUIViewController(_ controller: EditorViewController, context: Context) {}
}

/// Opens a scene in the library's `ExcalidrawEditorView`, with a toolbar of
/// tools (with the view's text tool), undo, redo, delete and save, as the
/// Android sample does. Text is edited in the view.
///
/// It opens the drawing saved before, or the bundled one the first time and
/// when launched with the argument `-fresh`.
final class EditorViewController: UIViewController {
    private var doc: ExcalidrawDocument!
    private var editor: ExcalidrawEditorView!
    private let status = UILabel()
    private var toolButtons: [(tool: Tool, button: UIButton)] = []
    private var textButton: UIButton!
    private var fitted = false
    private let savedFile = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("sample.excalidraw")

    private let tools: [(Tool, String)] = [
        (.selection, "Select"),
        (.lasso, "Lasso"),
        (.rectangle, "Rect"),
        (.ellipse, "Ellipse"),
        (.arrow, "Arrow"),
        (.line, "Line"),
        (.freedraw, "Draw"),
    ]

    override func viewDidLoad() {
        super.viewDidLoad()
        overrideUserInterfaceStyle = .light
        view.backgroundColor = UIColor(red: 0.945, green: 0.953, blue: 0.961, alpha: 1)
        status.font = .preferredFont(forTextStyle: .footnote)
        status.textColor = .darkGray
        status.accessibilityIdentifier = "status"
        do {
            doc = try ExcalidrawDocument.open(bytes: sceneData())
        } catch {
            status.text = "Error: \(error.localizedDescription)"
            layout(status, over: nil)
            return
        }

        editor = ExcalidrawEditorView(document: doc)
        editor.accessibilityIdentifier = "canvas"
        editor.clipsToBounds = true
        editor.onToolChange = { [weak self] _ in self?.showTool() }
        editor.onTextToolChange = { [weak self] _ in self?.showTool() }
        editor.onChange = { [weak self] in self?.showCount(" (unsaved)") }
        editor.onError = { [weak self] in self?.status.text = "Error: \($0.localizedDescription)" }

        let bar = UIStackView()
        bar.spacing = 20
        for (tool, label) in tools {
            let b = button(label) { $0.tool = tool }
            toolButtons.append((tool, b))
            bar.addArrangedSubview(b)
        }
        textButton = button("Text") { $0.textTool = true }
        bar.addArrangedSubview(textButton)
        bar.addArrangedSubview(button("Undo") { $0.undo() })
        bar.addArrangedSubview(button("Redo") { $0.redo() })
        bar.addArrangedSubview(button("Delete") { $0.deleteSelection() })
        bar.addArrangedSubview(button("Save") { [weak self] _ in self?.save() })
        layout(toolbar(bar), over: editor)
        showTool()
        showCount()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard !fitted, let editor else { return }
        view.layoutIfNeeded()
        guard editor.bounds.width > 0, editor.bounds.height > 0 else { return }
        fitted = true
        editor.zoomToFit()
    }

    private func sceneData() throws -> Data {
        let fresh = ProcessInfo.processInfo.arguments.contains("-fresh")
        if !fresh, FileManager.default.fileExists(atPath: savedFile.path) { return try Data(contentsOf: savedFile) }
        guard let bundled = Bundle.main.url(forResource: "sample", withExtension: "excalidraw") else {
            throw CocoaError(.fileNoSuchFile)
        }
        return try Data(contentsOf: bundled)
    }

    private func save() {
        do {
            try Data(doc.toJson(includeDeleted: false).utf8).write(to: savedFile, options: .atomic)
            showCount(" (saved)")
        } catch {
            status.text = "Error: \(error.localizedDescription)"
        }
    }

    // ---- the toolbar ----

    /// A toolbar button. It first commits the text being edited, since a
    /// button doesn't take the focus from it.
    private func button(_ title: String, _ action: @escaping (ExcalidrawEditorView) -> Void) -> UIButton {
        let b = UIButton(type: .system, primaryAction: UIAction(title: title) { [weak self] _ in
            guard let editor = self?.editor else { return }
            editor.commitText()
            action(editor)
        })
        b.titleLabel?.font = .preferredFont(forTextStyle: .body)
        return b
    }

    private func showTool() {
        for (tool, b) in toolButtons { b.alpha = tool == editor.tool && !editor.textTool ? 1 : 0.5 }
        textButton.alpha = editor.textTool ? 1 : 0.5
    }

    private func showCount(_ suffix: String = "") {
        // `elementIds` has the deleted elements too; those have no bounds
        let count = doc.elementIds().filter { doc.elementBounds(id: $0) != nil }.count
        status.text = "\(count) elements\(suffix)"
    }

    private func toolbar(_ bar: UIStackView) -> UIView {
        let scroll = UIScrollView()
        scroll.showsHorizontalScrollIndicator = false
        scroll.addSubview(bar)
        bar.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            bar.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
            bar.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            bar.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            bar.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
            scroll.heightAnchor.constraint(equalToConstant: 44),
        ])
        let stack = UIStackView(arrangedSubviews: [status, scroll])
        stack.axis = .vertical
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 16, bottom: 0, trailing: 16)
        stack.backgroundColor = view.backgroundColor
        return stack
    }

    /// `bottom` at the bottom, above the keyboard while it shows; `editor`
    /// above it, keeping its size then.
    private func layout(_ bottom: UIView, over editor: UIView?) {
        let safe = view.safeAreaLayoutGuide
        if let editor {
            view.addSubview(editor)
            editor.translatesAutoresizingMaskIntoConstraints = false
        }
        view.addSubview(bottom)
        bottom.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            bottom.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            bottom.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            bottom.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])
        guard let editor else { return }
        // the toolbar's place without a keyboard
        let place = UILayoutGuide()
        view.addLayoutGuide(place)
        NSLayoutConstraint.activate([
            place.heightAnchor.constraint(equalTo: bottom.heightAnchor),
            place.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
            editor.topAnchor.constraint(equalTo: safe.topAnchor),
            editor.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            editor.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            editor.bottomAnchor.constraint(equalTo: place.topAnchor),
        ])
    }
}
