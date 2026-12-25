import Foundation

/// A color with straight (not premultiplied) channels in `0...1`.
public struct RGBA: Equatable, Hashable {
    public var red: Double
    public var green: Double
    public var blue: Double
    public var alpha: Double

    public init(red: Double, green: Double, blue: Double, alpha: Double) {
        self.red = red
        self.green = green
        self.blue = blue
        self.alpha = alpha
    }

    /// From 8-bit channels (`0...255`), as CSS colors resolve to.
    public init(r: Int, g: Int, b: Int, a: Int = 255) {
        self.init(red: Double(r) / 255, green: Double(g) / 255, blue: Double(b) / 255, alpha: Double(a) / 255)
    }

    public static let black = RGBA(r: 0, g: 0, b: 0)
    public static let white = RGBA(r: 255, g: 255, b: 255)
    public static let transparent = RGBA(r: 0, g: 0, b: 0, a: 0)

    /// The alpha channel as a byte (what an 8-bit canvas keeps).
    public var alphaByte: Int { Int((alpha * 255).rounded()) }
}

/// CSS color strings, as they appear in Excalidraw scenes and display lists,
/// to `RGBA`. Handles `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
/// `rgb()`/`rgba()`, `hsl()`/`hsla()`, the CSS named colors and
/// `transparent`.
///
/// Port of the Android `CssColor.kt`
/// (android/excalidraw/src/main/kotlin/excalidraw/crossbuild/CssColor.kt):
/// channels are resolved to bytes exactly as there, then scaled to `0...1`.
public enum CssColor {
    /// The color of `css`, or `fallback` if it does not parse (as a canvas
    /// ignores an invalid color). Not cached: unlike the Kotlin version,
    /// which keeps a map, parsing is cheap next to drawing.
    public static func parse(_ css: String, fallback: RGBA = .black) -> RGBA {
        parseOrNil(css) ?? fallback
    }

    public static func parseOrNil(_ css: String) -> RGBA? {
        let s = css.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if s.isEmpty { return nil }
        if s.hasPrefix("#") { return hex(String(s.dropFirst())) }
        if let open = s.firstIndex(of: "("), open > s.startIndex, s.hasSuffix(")") {
            let fn = s[..<open].trimmingCharacters(in: .whitespaces)
            let inner = s[s.index(after: open)..<s.index(before: s.endIndex)]
            let args = inner.replacingOccurrences(of: "/", with: " ")
                .replacingOccurrences(of: ",", with: " ")
                .split(separator: " ", omittingEmptySubsequences: true)
                .map(String.init)
                .filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
            switch fn {
            case "rgb", "rgba": return rgbFn(args)
            case "hsl", "hsla": return hslFn(args)
            default: return nil
            }
        }
        if s == "transparent" { return .transparent }
        guard let v = named[s] else { return nil }
        return RGBA(r: (v >> 16) & 0xFF, g: (v >> 8) & 0xFF, b: v & 0xFF)
    }

    private static func hex(_ h: String) -> RGBA? {
        let digits = h.unicodeScalars.map { c -> Int? in
            switch c {
            case "0"..."9": return Int(c.value - 48)
            case "a"..."f": return Int(c.value - 87)
            default: return nil
            }
        }
        if digits.contains(where: { $0 == nil }) { return nil }
        let d = digits.map { $0! }
        switch d.count {
        case 3, 4:
            return RGBA(r: d[0] * 17, g: d[1] * 17, b: d[2] * 17, a: d.count == 4 ? d[3] * 17 : 255)
        case 6, 8:
            return RGBA(
                r: d[0] * 16 + d[1], g: d[2] * 16 + d[3], b: d[4] * 16 + d[5],
                a: d.count == 8 ? d[6] * 16 + d[7] : 255
            )
        default:
            return nil
        }
    }

    /// Kotlin's `roundToInt` (`floor(x + 0.5)`) then `coerceIn(0, 255)`.
    /// DEVIATION: NaN gives nil here; Kotlin's `roundToInt` throws.
    private static func byte(_ v: Double) -> Int? {
        if v.isNaN { return nil }
        return Int(min(max((v + 0.5).rounded(.down), 0), 255))
    }

    private static func number(_ s: Substring) -> Double? {
        Double(s)
    }

    private static func channel(_ v: String) -> Int? {
        if v.hasSuffix("%") {
            return number(v.dropLast()).flatMap { byte($0 * 2.55) }
        }
        return number(Substring(v)).flatMap { byte($0) }
    }

    private static func alpha(_ v: String?) -> Int? {
        guard let v else { return 255 }
        if v.hasSuffix("%") { return number(v.dropLast()).flatMap { byte($0 * 2.55) } }
        return number(Substring(v)).flatMap { byte($0 * 255) }
    }

    private static func rgbFn(_ a: [String]) -> RGBA? {
        guard a.count == 3 || a.count == 4 else { return nil }
        guard let al = alpha(a.count == 4 ? a[3] : nil),
              let r = channel(a[0]), let g = channel(a[1]), let b = channel(a[2]) else { return nil }
        return RGBA(r: r, g: g, b: b, a: al)
    }

    private static func strip(_ s: String, _ suffix: String) -> Substring {
        s.hasSuffix(suffix) ? s.dropLast(suffix.count) : Substring(s)
    }

    private static func hslFn(_ a: [String]) -> RGBA? {
        guard a.count == 3 || a.count == 4 else { return nil }
        guard let h0 = number(strip(a[0], "deg")),
              let s0 = number(strip(a[1], "%")),
              let l0 = number(strip(a[2], "%")) else { return nil }
        // Kotlin's Double.mod: the result has the divisor's sign
        var hm = h0.truncatingRemainder(dividingBy: 360)
        if hm < 0 { hm += 360 }
        let h = hm / 360
        let s = min(max(s0, 0), 100) / 100
        let l = min(max(l0, 0), 100) / 100
        let q = l < 0.5 ? l * (1 + s) : l + s - l * s
        let p = 2 * l - q
        func hue(_ t0: Double) -> Int? {
            var t = t0
            if t < 0 { t += 1 }
            if t > 1 { t -= 1 }
            let v: Double
            if t < 1.0 / 6 {
                v = p + (q - p) * 6 * t
            } else if t < 1.0 / 2 {
                v = q
            } else if t < 2.0 / 3 {
                v = p + (q - p) * (2.0 / 3 - t) * 6
            } else {
                v = p
            }
            return byte(v * 255)
        }
        guard let al = alpha(a.count == 4 ? a[3] : nil),
              let r = hue(h + 1.0 / 3), let g = hue(h), let b = hue(h - 1.0 / 3) else { return nil }
        return RGBA(r: r, g: g, b: b, a: al)
    }

    /// CSS Color Module Level 4 named colors.
    private static let named: [String: Int] = {
        let table = """
        aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc
        bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a
        burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50
        cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b
        darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b
        darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000
        darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f
        darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff
        dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0
        forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700
        goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0
        hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa
        lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080
        lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3
        lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa
        lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00
        limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa
        mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371
        mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585
        midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead
        navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500
        orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093
        papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6
        purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1
        saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee
        sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090
        snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8
        tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5
        yellow ffff00 yellowgreen 9acd32
        """
        let words = table.split(whereSeparator: { $0 == " " || $0 == "\n" })
        var map: [String: Int] = [:]
        var i = 0
        while i + 1 < words.count {
            map[String(words[i])] = Int(words[i + 1], radix: 16)
            i += 2
        }
        return map
    }()
}
