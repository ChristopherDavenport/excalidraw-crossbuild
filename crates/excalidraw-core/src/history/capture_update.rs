//! Port of `packages/history/src/captureUpdate.ts`.

/// `CaptureUpdateAction` (`captureUpdate.ts`): how the store captures an
/// update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureUpdateAction {
    /// Immediately undoable: the update goes to the undo stack at the next
    /// commit. Use for most local edits, but not for in-progress gestures.
    Immediately,
    /// Never undoable: remote updates and scene initialization.
    Never,
    /// Eventually undoable: the update is captured by the next `Immediately`
    /// commit (dragging, resizing and other multi-step changes).
    Eventually,
}

impl CaptureUpdateAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Immediately => "IMMEDIATELY",
            Self::Never => "NEVER",
            Self::Eventually => "EVENTUALLY",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "IMMEDIATELY" => Some(Self::Immediately),
            "NEVER" => Some(Self::Never),
            "EVENTUALLY" => Some(Self::Eventually),
            _ => None,
        }
    }
}
