// Compiled by the macOS CI (.github/workflows/swift.yml), but NO TEST RUNS IT
// yet: it builds only where CoreGraphics, CoreText and ImageIO exist, and was
// written on Linux.
//
// The resources `CoreGraphicsRenderer` draws with: the bundled Excalidraw
// fonts registered with CoreText, and the scene's images decoded with
// ImageIO.
#if canImport(CoreGraphics) && canImport(CoreText) && canImport(ImageIO)
import CoreGraphics
import CoreText
import ExcalidrawMobile
import Foundation
import ImageIO

/// The bundled fonts (`bundledFonts()`: Excalifont, Nunito, Lilita One,
/// Comic Shanns, Liberation Sans, Virgil, Cascadia, Xiaolai, ... with their
/// unicode-range subsets) registered with CoreText for this process, once,
/// and CTFonts for CSS `font-family` lists that use them.
public enum BundledFonts {
    private static let lock = NSLock()
    /// CSS family name → PostScript names of its registered faces, in
    /// `bundledFonts()` order.
    private static var faces: [String: [String]]?

    /// Registers every bundled face (idempotent) and returns the map.
    @discardableResult
    public static func register() -> [String: [String]] {
        lock.lock()
        defer { lock.unlock() }
        if let faces { return faces }
        var map: [String: [String]] = [:]
        for file in bundledFonts() {
            guard let provider = CGDataProvider(data: file.data as CFData),
                  let font = CGFont(provider) else { continue }
            // a face already registered (e.g. by the app) is still usable
            _ = CTFontManagerRegisterGraphicsFont(font, nil)
            if let ps = font.postScriptName as String? { map[file.family, default: []].append(ps) }
        }
        faces = map
        return map
    }

    /// The families of a CSS `font-family` list, unquoted, in order.
    static func families(_ css: String) -> [String] {
        css.split(separator: ",").map {
            $0.trimmingCharacters(in: CharacterSet(charactersIn: "\"'").union(.whitespaces))
        }.filter { !$0.isEmpty }
    }

    /// A font for the CSS list `css` at `size`: the first face of the first
    /// family that is bundled (else the first family by name, as before),
    /// cascading to the other faces of the listed bundled families (their
    /// unicode-range subsets, e.g. Xiaolai's CJK), then CoreText's fallback.
    public static func font(css: String, size: Double) -> CTFont {
        let registered = register()
        let names = families(css)
        let postScript = names.flatMap { registered[$0] ?? [] }
        guard let primary = postScript.first else {
            return CTFontCreateWithName((names.first ?? "") as CFString, size, nil)
        }
        let cascade = postScript.dropFirst().map {
            CTFontDescriptorCreateWithNameAndSize($0 as CFString, size)
        }
        let attrs: [CFString: Any] = [
            kCTFontNameAttribute: primary,
            kCTFontCascadeListAttribute: cascade,
        ]
        let descriptor = CTFontDescriptorCreateWithAttributes(attrs as CFDictionary)
        return CTFontCreateWithFontDescriptor(descriptor, size, nil)
    }
}

/// The scene's images, decoded with ImageIO from `doc.fileBytes(id:)` on
/// first use and kept by file id: pass `image(_:)` as
/// `CoreGraphicsRenderer(images:)`. A file that isn't there or doesn't
/// decode gives nil (and is retried next time). Call `invalidate` when a
/// file is replaced.
public final class SceneImages {
    private let doc: ExcalidrawDocument
    private let lock = NSLock()
    private var cache: [String: CGImage] = [:]

    public init(document: ExcalidrawDocument) {
        doc = document
    }

    public func image(_ fileId: String) -> CGImage? {
        lock.lock()
        if let hit = cache[fileId] {
            lock.unlock()
            return hit
        }
        lock.unlock()
        guard let bytes = doc.fileBytes(id: fileId),
              let source = CGImageSourceCreateWithData(bytes as CFData, nil),
              CGImageSourceGetCount(source) > 0,
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { return nil }
        lock.lock()
        cache[fileId] = image
        lock.unlock()
        return image
    }

    public func invalidate(_ fileId: String? = nil) {
        lock.lock()
        if let fileId { cache[fileId] = nil } else { cache.removeAll() }
        lock.unlock()
    }
}
#endif
