// Apple platforms only: built and tested by the macOS CI
// (.github/workflows/swift.yml, CoreGraphicsRendererTests.swift).
//
// The resources `CoreGraphicsRenderer` draws with: the bundled Excalidraw
// fonts as CTFonts, and the scene's images decoded with ImageIO.
#if canImport(CoreGraphics) && canImport(CoreText) && canImport(ImageIO)
import CoreGraphics
import CoreText
import ExcalidrawCrossbuild
import Foundation
import ImageIO

/// The bundled fonts (`bundledFonts()`: Excalifont, Nunito, Lilita One,
/// Comic Shanns, Liberation Sans, Virgil, Cascadia, Xiaolai, ...) as CTFonts,
/// for CSS `font-family` lists that use them.
///
/// The fonts are made from their data and not registered by name: the
/// unicode-range subsets of a family share one PostScript name, so CoreText
/// would find only one of them, and some faces carry another name than their
/// CSS family (Reserved Font Names, crates/excalidraw-crossbuild-fonts/README.md).
public enum BundledFonts {
    /// One `@font-face`: a font file and the code points it is used for.
    struct Face {
        let descriptor: CTFontDescriptor
        /// Empty: all of Unicode.
        let ranges: [UnicodeRange]

        func covers(_ c: Unicode.Scalar) -> Bool {
            ranges.isEmpty || ranges.contains { $0.start <= c.value && c.value <= $0.end }
        }

        func font(size: Double) -> CTFont { CTFontCreateWithFontDescriptor(descriptor, size, nil) }
    }

    /// CSS family name → its faces, in the order a browser tries them.
    private static let faces: [String: [Face]] = {
        var map: [String: [Face]] = [:]
        for file in bundledFonts() {
            guard let descriptor = CTFontManagerCreateFontDescriptorFromData(file.data as CFData) else { continue }
            map[file.family, default: []].append(Face(descriptor: descriptor, ranges: file.unicodeRanges))
        }
        return map
    }()

    /// The families of a CSS `font-family` list, unquoted, in order.
    static func families(_ css: String) -> [String] {
        css.split(separator: ",").map {
            $0.trimmingCharacters(in: CharacterSet(charactersIn: "\"'").union(.whitespaces))
        }.filter { !$0.isEmpty }
    }

    /// A single font for the CSS list `css` at `size`, for a text field: the
    /// Latin face of the first family that is bundled (else the first family
    /// by name), cascading to the other faces of the listed bundled families,
    /// then CoreText's fallback. To draw text, use `attributed`.
    public static func font(css: String, size: Double) -> CTFont {
        let names = families(css)
        let listed = names.flatMap { faces[$0] ?? [] }
        guard let family = names.lazy.compactMap({ faces[$0] }).first,
              let primary = family.first(where: { $0.covers("A") }) ?? family.first else {
            return CTFontCreateWithName((names.first ?? "") as CFString, size, nil)
        }
        let cascade = listed.map(\.descriptor)
        let descriptor = CTFontDescriptorCreateCopyWithAttributes(
            primary.descriptor, [kCTFontCascadeListAttribute: cascade] as CFDictionary
        )
        return CTFontCreateWithFontDescriptor(descriptor, size, nil)
    }

    /// `text` with the font of each character chosen as a browser does: the
    /// first face, in the order of the CSS list `css`, whose unicode-range
    /// has it; CoreText's fallback for a character of no bundled face.
    /// A letter and its combining accents become one code point where there
    /// is one, as HarfBuzz does: the fonts have the accented letters, and
    /// CoreText would take both from another font for want of the accent.
    static func attributed(_ text: String, css: String, size: Double, color: CGColor) -> NSAttributedString {
        let listed = families(css).flatMap { faces[$0] ?? [] }
        var drawn = ""
        /// The runs of characters that share a face: its index in `listed`, and their UTF-16 length.
        var runs: [(face: Int?, length: Int)] = []
        for character in text {
            let c = character.unicodeScalars.count > 1
                ? String(character).precomposedStringWithCanonicalMapping : String(character)
            let face = listed.firstIndex { f in c.unicodeScalars.allSatisfy(f.covers) }
                ?? listed.firstIndex { f in c.unicodeScalars.first.map(f.covers) ?? false }
            drawn += c
            if let last = runs.last, last.face == face {
                runs[runs.count - 1].length += c.utf16.count
            } else {
                runs.append((face, c.utf16.count))
            }
        }
        let fontKey = NSAttributedString.Key(kCTFontAttributeName as String)
        let out = NSMutableAttributedString(string: drawn, attributes: [
            fontKey: font(css: css, size: size),
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        ])
        var start = 0
        for run in runs {
            if let i = run.face {
                out.addAttribute(fontKey, value: listed[i].font(size: size), range: NSRange(location: start, length: run.length))
            }
            start += run.length
        }
        return out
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
