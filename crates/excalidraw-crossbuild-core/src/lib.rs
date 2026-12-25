//! Read, normalize, edit and write Excalidraw scenes the way the official
//! JS library (`@excalidraw/excalidraw`, `@excalidraw/element`) does.
//!
//! Layering, bottom up:
//! - [`model`]: typed, lossless element model; [`json`]: `JSON.stringify`-compatible output.
//! - [`env`]: randomness and clock, injectable for deterministic tests.
//! - [`mutate`]: the edit primitive (version / versionNonce / updated).
//! - [`fractional_index`]: z-order keys; [`reconcile`]: merging two copies of a scene.
//! - [`text`]: text measurement, wrapping and bound-text layout.
//! - [`geometry`]: shape math, bounds, arrow bindings.
//! - [`rough`]: port of the roughjs generator (needed for linear-element bounds).
//! - [`restore`]: normalization of files from the wild (`data/restore.ts`).
//! - [`embed`]: scenes embedded in `.excalidraw.png` / `.excalidraw.svg`.
//! - [`files`]: the scene's binary files: ids, data URLs, adding files (`data/blob.ts`).
//! - [`image_size`]: image files' type and natural size from their headers, `normalizeSVG`.
//! - [`library`]: `.excalidrawlib` libraries: load, save, merge, add to and insert from.
//! - [`history`]: the store, deltas and undo/redo (`packages/history`).
//! - [`render`]: element shapes, a display list for native renderers, SVG export.
//! - [`obsidian`]: `.excalidraw.md` drawings of the Obsidian Excalidraw plugin.
//! - [`scene`]: the file-level document.
//! - [`skeleton`]: elements from skeletons (`convertToExcalidrawElements`, `element/src/transform.ts`).

pub mod actions;
pub mod embed;
pub mod env;
pub mod files;
pub mod fractional_index;
pub mod geometry;
pub mod history;
pub mod image_size;
pub mod json;
pub mod library;
pub mod model;
pub mod mutate;
pub mod obsidian;
pub mod reconcile;
pub mod render;
pub mod restore;
pub mod rough;
pub mod scene;
pub mod skeleton;
pub mod text;
pub mod transform;

pub use env::{DeterministicEnv, Env, SystemEnv};
pub use model::{Element, ElementData};
pub use scene::{RawScene, Scene};
