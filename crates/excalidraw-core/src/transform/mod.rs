//! Editing operations of the web editor that a mobile editor needs:
//! resizing, rotating, changing style properties, committing text edits,
//! binding text to containers and arrows to shapes.
//!
//! | module | upstream |
//! |---|---|
//! | [`resize`] | `transformElements`, `resizeSingleElement`, `resizeMultipleElements` (`packages/element/src/resizeElements.ts`) |
//! | [`rotate`] | `rotateSingleElement`, `rotateMultipleElements` (`resizeElements.ts`) |
//! | [`properties`] | the `perform`s of `packages/excalidraw/actions/actionProperties.tsx` |
//! | [`text_edit`] | the text editor's commit (`wysiwyg/textWysiwyg.tsx` `handleSubmit`, `App.text.ts` `handleTextWysiwyg`) |
//! | [`bound_text`] | `actionBindText` / `actionUnbindText` (`packages/excalidraw/actions/actionBoundText.tsx`) |
//! | [`arrow_binding`] | `bindBindingElement` / `unbindBindingElement` (`packages/element/src/binding.ts`) |
//! | [`update`] | `mutateElement` / `newElementWith` change detection on partial updates |
//!
//! Functions take the scene's elements (`&mut [Element]` or, when elements
//! are reordered, `&mut Vec<Element>`) and element ids, look elements up as
//! `scene.getNonDeletedElementsMap()` does, and change them through
//! [`crate::mutate`] with upstream's draw order, so `version` and
//! `versionNonce` come out as the web app's.
//!
//! Elbow arrows are routed again ([`crate::geometry::elbow_arrow`]) where
//! upstream's `scene.mutateElement` would route them
//! ([`update::mutate_in_scene`]).

pub mod arrow_binding;
pub mod bound_text;
mod js;
pub mod properties;
pub mod resize;
pub mod rotate;
mod sticky;
pub mod text_edit;
pub mod update;

pub use arrow_binding::{
    bind_arrow_end, bind_binding_element, bind_or_unbind_binding_element, unbind_arrow_end,
};
pub use bound_text::{
    bind_text, bind_text_to_container, unbind_text, unbind_text_from_container,
    OriginalContainerCache,
};
pub use properties::{change_property, Property, PropertyTarget};
pub use resize::{
    get_next_multiple_width_and_height_from_pointer, get_next_single_width_and_height_from_pointer,
    get_resize_offset_xy, resize_multiple_elements, resize_single_element, transform_elements,
    ResizeMultipleOptions,
};
pub use rotate::{rotate_multiple_elements, rotate_single_element};
pub use sticky::get_sticky_note_resize_intent;
pub use text_edit::{
    commit_text_edit, fix_bindings_after_deletion, text_edit_change, text_edit_fit_container,
    update_text_element, TextCommit,
};

/// `TransformHandleDirection` (`packages/element/src/transformHandles.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransformHandleDirection {
    N,
    S,
    W,
    E,
    Nw,
    Ne,
    Sw,
    Se,
}

impl TransformHandleDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::N => "n",
            Self::S => "s",
            Self::W => "w",
            Self::E => "e",
            Self::Nw => "nw",
            Self::Ne => "ne",
            Self::Sw => "sw",
            Self::Se => "se",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "n" => Self::N,
            "s" => Self::S,
            "w" => Self::W,
            "e" => Self::E,
            "nw" => Self::Nw,
            "ne" => Self::Ne,
            "sw" => Self::Sw,
            "se" => Self::Se,
            _ => return None,
        })
    }

    /// `handleDirection.includes(c)`.
    pub fn has(self, c: char) -> bool {
        self.as_str().contains(c)
    }

    /// `handleDirection.length === 2`.
    pub fn is_corner(self) -> bool {
        self.as_str().len() == 2
    }
}

/// `TransformHandleType` (`transformHandles.ts`): a resize handle or the
/// rotation handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransformHandleType {
    Resize(TransformHandleDirection),
    Rotation,
}

impl TransformHandleType {
    /// Upstream's string: a direction, or `"rotation"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resize(d) => d.as_str(),
            Self::Rotation => "rotation",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        if s == "rotation" {
            return Some(Self::Rotation);
        }
        TransformHandleDirection::parse(s).map(Self::Resize)
    }
}

/// The modifier flags of [`transform_elements`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransformOptions {
    /// Shift while rotating: snap to [`rotate::SHIFT_LOCKING_ANGLE`].
    pub should_rotate_with_discrete_angle: bool,
    /// Alt: resize about the center.
    pub should_resize_from_center: bool,
    /// Shift while resizing (inverted by the app for images and sticky
    /// note corners): keep the aspect ratio.
    pub should_maintain_aspect_ratio: bool,
}
