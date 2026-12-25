/// What `fitFrameName` appends to a cut label.
public let frameNameEllipsis = "…"

/// The text a frame's name label shows (`DrawPrimitive.frameName`): CSS
/// `white-space: nowrap; overflow: hidden; text-overflow: ellipsis` in a box
/// `maxWidth` wide. `text` when it fits; otherwise the longest prefix of
/// whole grapheme clusters that fits with "…" appended; otherwise "…" alone
/// (which the caller clips to the box).
///
/// `measure` is the advance of a string, in the units of `maxWidth`.
/// Port of `fitFrameName` in android/excalidraw/src/main/pure/excalidraw/crossbuild/FrameNameText.kt
/// (Swift's `Character` is the grapheme cluster `BreakIterator` finds there).
public func fitFrameName(_ text: String, maxWidth: Double, measure: (String) -> Double) -> String {
    if text.isEmpty || measure(text) <= maxWidth { return text }
    // grapheme boundaries after the first cluster, excluding the full text
    var ends: [String.Index] = []
    var i = text.index(after: text.startIndex)
    while i < text.endIndex {
        ends.append(i)
        i = text.index(after: i)
    }
    // a prefix's width grows with its length: binary search the longest that fits
    var lo = 0
    var hi = ends.count
    while lo < hi {
        let mid = (lo + hi + 1) / 2
        if measure(String(text[..<ends[mid - 1]]) + frameNameEllipsis) <= maxWidth { lo = mid } else { hi = mid - 1 }
    }
    return lo == 0 ? frameNameEllipsis : String(text[..<ends[lo - 1]]) + frameNameEllipsis
}
