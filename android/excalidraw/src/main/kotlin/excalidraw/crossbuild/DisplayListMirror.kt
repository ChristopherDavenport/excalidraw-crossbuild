package excalidraw.crossbuild

import uniffi.excalidraw_crossbuild_ffi.Bounds
import uniffi.excalidraw_crossbuild_ffi.DisplayItem
import uniffi.excalidraw_crossbuild_ffi.DisplayList
import uniffi.excalidraw_crossbuild_ffi.DisplayListDelta
import uniffi.excalidraw_crossbuild_ffi.DisplayListSession

/**
 * The app's copy of a [DisplayListSession]'s display list: keeps the items
 * the session sent, by key, and applies each [DisplayListDelta] as
 * crates/excalidraw-crossbuild-ffi/src/display_list_session.rs describes (on `reset`
 * drop everything, put `changed` in, drop the keys not in `order`, list
 * `order`). Applying a session's deltas in order gives exactly
 * `doc.displayList(dark, viewport)` for the same state.
 *
 * An item not in a delta's `changed` stays the same object from one [apply]
 * to the next, so a render cache can tell an unchanged item by identity
 * ([ExcalidrawCanvasRenderer.drawCached] does); [changedKeys] names the keys
 * whose item is new in the last apply, for caches keyed by key.
 *
 * Feed one mirror the deltas of one session, every one of them, in order: a
 * skipped delta leaves the mirror out of step (then call [clear] and
 * [DisplayListSession.reset]). Not thread-safe.
 */
class DisplayListMirror {
    private val items = HashMap<String, DisplayItem>()

    /** The current list: empty, over no valid color (white), before the first [apply]. */
    var list: DisplayList = DisplayList("", emptyList())
        private set

    /** The keys of [list]'s items, in the same order (the last delta's `order`). */
    var keys: List<String> = emptyList()
        private set

    /** The keys whose item the last [apply] put in, new or replaced: all of them after a reset. */
    var changedKeys: Set<String> = emptySet()
        private set

    /** Whether the last [apply] was a reset (the first one is). */
    var wasReset: Boolean = false
        private set

    /**
     * Applies [delta] and returns the new [list].
     *
     * @throws IllegalStateException if `order` names a key the mirror has no
     *   item for: a delta was skipped or came from another session.
     */
    fun apply(delta: DisplayListDelta): DisplayList {
        if (delta.reset) items.clear()
        val changed = HashSet<String>(delta.changed.size * 2)
        for (c in delta.changed) {
            items[c.key] = c.item
            changed += c.key
        }
        val out = ArrayList<DisplayItem>(delta.order.size)
        for (key in delta.order) {
            out += items[key] ?: throw IllegalStateException(
                "no item for key \"$key\": a delta was skipped or is from another session " +
                    "(clear() the mirror and reset() the session)",
            )
        }
        // The keys of `order` are unique and all held, so the map holds
        // more only if some keys left the list.
        if (items.size != delta.order.size) items.keys.retainAll(delta.order.toHashSet())
        list = DisplayList(delta.backgroundColor, out)
        keys = delta.order
        changedKeys = changed
        wasReset = delta.reset
        return list
    }

    /** `apply(session.update(viewport))`. */
    fun update(session: DisplayListSession, viewport: Bounds? = null): DisplayList =
        apply(session.update(viewport))

    /** The item held for [key], if it is in [list]. */
    operator fun get(key: String): DisplayItem? = items[key]

    /**
     * Drops everything, back to the state before the first [apply]. Call
     * [DisplayListSession.reset] with it, so the next delta sends the whole
     * list.
     */
    fun clear() {
        items.clear()
        list = DisplayList("", emptyList())
        keys = emptyList()
        changedKeys = emptySet()
        wasReset = false
    }
}
