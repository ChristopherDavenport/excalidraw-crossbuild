/**
 * Fixes for the ubrn runtime (`@ubjs/core` 0.31.0-8), applied when this
 * package is imported. Remove each once the runtime release we depend on
 * has the fix.
 *
 * `FfiConverterObjectWithCallbacks` (traits exported `with_foreign`, such as
 * `TextMeasurer` and `HistoryListener`) overrides `lower` to put a
 * JavaScript implementation in its handle map, but not `writeIntoCursor`,
 * which `Option`, lists and records use. The inherited one only accepts
 * Rust-backed objects and throws "Cannot lower this object to a pointer",
 * so a JavaScript `TextMeasurer` passed as `measurer` (an `Option`) failed.
 */
import { FfiConverterObjectWithCallbacks, FfiConverterUInt64 } from "@ubjs/core";

type Cursor = Parameters<typeof FfiConverterUInt64.writeIntoCursor>[1];

const proto = FfiConverterObjectWithCallbacks.prototype as unknown as {
  lower(value: unknown, alloc: unknown): bigint;
  writeIntoCursor(value: unknown, c: Cursor): void;
};
proto.writeIntoCursor = function (value: unknown, c: Cursor): void {
  // `lower` ignores the allocator for objects: a handle is a u64
  FfiConverterUInt64.writeIntoCursor(this.lower(value, undefined), c);
};
