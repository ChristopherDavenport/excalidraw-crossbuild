/**
 * The consumer side of a `DisplayListSession`
 * (crates/excalidraw-crossbuild-ffi/src/display_list_session.rs): keeps the items a
 * session sent, by key, and applies each `DisplayListDelta` to rebuild the
 * `DisplayList`, so only the items that changed cross from WebAssembly.
 *
 *     const session = doc.displayListSession(dark);
 *     const mirror = new DisplayListMirror();
 *     // per frame
 *     drawDisplayList(ctx, mirror.apply(session.update(viewport)));
 *
 * Applying a session's deltas in order gives exactly
 * `doc.displayList(dark, viewport)` for the same state. An unchanged item
 * keeps its object identity from one list to the next, which is what lets
 * `drawDisplayList` reuse the `Path2D`s it built for it; a changed item
 * arrives as a new object. Treat the items as immutable.
 *
 * One mirror per session: a session remembers what it sent, so a delta only
 * makes sense to the mirror that received the session's earlier ones. If
 * the mirror loses its items (`clear()`), call `session.reset()` so the next
 * delta carries the whole list.
 */
import type { DisplayItem, DisplayList, DisplayListDelta } from "./generated/excalidraw_crossbuild_ffi";

const EMPTY: ReadonlySet<string> = new Set();

export class DisplayListMirror {
  private _items = new Map<string, DisplayItem>();
  private _list: DisplayList = { backgroundColor: "#ffffff", items: [] };
  private _order: readonly string[] = [];
  private _changedKeys: ReadonlySet<string> = EMPTY;
  private _removedKeys: ReadonlySet<string> = EMPTY;
  private _wasReset = false;

  /**
   * The current list: a new object (and items array) after each `apply`,
   * holding the same item objects as before for the keys that did not change.
   * Empty, on a white background, before the first `apply`.
   */
  get list(): DisplayList {
    return this._list;
  }

  /** The key of each item of `list`, in the same order. */
  get order(): readonly string[] {
    return this._order;
  }

  /** The keys whose item the last `apply` received (new or changed items). */
  get changedKeys(): ReadonlySet<string> {
    return this._changedKeys;
  }

  /**
   * The keys held before the last `apply` that are no longer in the list
   * (deleted, or culled by the viewport).
   */
  get removedKeys(): ReadonlySet<string> {
    return this._removedKeys;
  }

  /** Whether the last `apply` was a reset: `changedKeys` is then every key. */
  get wasReset(): boolean {
    return this._wasReset;
  }

  /** The item held for `key`, if it is in the list. */
  get(key: string): DisplayItem | undefined {
    return this._items.get(key);
  }

  /**
   * Applies `delta` as `DisplayListDelta` describes and returns the new list
   * (also `list`). Throws, leaving the mirror unchanged, if the delta names
   * a key the mirror does not hold and does not send it: the delta belongs
   * to another mirror, or one was skipped. Recover with `clear()` and
   * `session.reset()`.
   */
  apply(delta: DisplayListDelta): DisplayList {
    const previous = this._items;
    const held = delta.reset ? undefined : previous;
    const received = new Map<string, DisplayItem>();
    for (const c of delta.changed) received.set(c.key, c.item);
    const items = new Map<string, DisplayItem>();
    const list: DisplayItem[] = new Array(delta.order.length);
    for (let i = 0; i < delta.order.length; i++) {
      const key = delta.order[i];
      const item = received.get(key) ?? held?.get(key);
      if (item === undefined) {
        throw new Error(
          `DisplayListMirror: the delta lists "${key}" but neither sends it nor was it held; ` +
            "clear() the mirror and reset() the session",
        );
      }
      items.set(key, item);
      list[i] = item;
    }
    let removed: Set<string> | undefined;
    for (const key of previous.keys()) {
      if (!items.has(key)) (removed ??= new Set()).add(key);
    }
    this._items = items;
    this._order = delta.order;
    this._list = { backgroundColor: delta.backgroundColor, items: list };
    this._changedKeys = received.size > 0 ? new Set(received.keys()) : EMPTY;
    this._removedKeys = removed ?? EMPTY;
    this._wasReset = delta.reset;
    return this._list;
  }

  /**
   * Forgets every item. Pair it with `session.reset()`: the next delta must
   * be a reset (or list nothing).
   */
  clear(): void {
    this._items = new Map();
    this._list = { backgroundColor: this._list.backgroundColor, items: [] };
    this._order = [];
    this._changedKeys = EMPTY;
    this._removedKeys = EMPTY;
    this._wasReset = false;
  }
}
