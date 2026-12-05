//! Merging two copies of a scene.
//!
//! Port of `packages/excalidraw/data/reconcile.ts` (`reconcileElements`,
//! `shouldDiscardRemoteElement`) and of `bumpElementVersions` from
//! `packages/excalidraw/data/restore.ts`.

use std::collections::{HashMap, HashSet};

use crate::env::Env;
use crate::fractional_index::{order_by_fractional_index, sync_invalid_indices, OrderKeyError};
use crate::model::Element;
use crate::mutate::bump_version;

/// The part of upstream's `AppState` that reconciliation reads: elements the
/// local user is in the middle of changing, whose local copy always wins.
///
/// Upstream reads `appState.resizingElement?.id` and `appState.newElement?.id`.
/// `editingTextElement` is deliberately not consulted upstream (the text
/// editor writes its draft on top of whatever the scene has), so it is not
/// here either.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalInProgress {
    /// `appState.resizingElement?.id`
    pub resizing_element_id: Option<String>,
    /// `appState.newElement?.id`
    pub new_element_id: Option<String>,
}

/// `shouldDiscardRemoteElement(localAppState, local, remote)`: whether to
/// keep the local copy of an element over the remote one.
///
/// Local wins if it is being resized or created locally, has a higher
/// `version`, or the same `version` and a `versionNonce` no greater than the
/// remote one (a deterministic tie-break).
pub fn should_discard_remote_element(
    local_app_state: &LocalInProgress,
    local: Option<&Element>,
    remote: &Element,
) -> bool {
    let Some(local) = local else {
        return false;
    };
    local_app_state.resizing_element_id.as_deref() == Some(local.id.as_str())
        || local_app_state.new_element_id.as_deref() == Some(local.id.as_str())
        // local element is newer
        || local.version > remote.version
        // resolve conflicting edits deterministically by taking the one with
        // the lowest versionNonce
        || (local.version == remote.version && local.version_nonce <= remote.version_nonce)
}

/// `reconcileElements(localElements, remoteElements, localAppState)`.
///
/// Picks, per id, the local or the remote copy (see
/// [`should_discard_remote_element`]); remote elements come first, then local
/// ones the remote side doesn't have. The result is ordered by fractional
/// index and then re-synced, which re-indexes (and version-bumps) elements
/// with duplicate or invalid indices.
///
/// Upstream mutates the chosen element objects in place during that sync;
/// here the inputs are taken by value and the chosen copies are returned.
///
/// DEVIATION: upstream's `validateIndicesThrottled` (a dev/test-only check,
/// at most once a minute, that runs `syncInvalidIndices` on copies and throws
/// on invalid indices) is not ported. In upstream's test mode it also draws
/// from the RNG, which we don't.
///
/// Errors only when re-syncing indices fails (upstream throws there too).
pub fn reconcile_elements(
    local_elements: Vec<Element>,
    remote_elements: Vec<Element>,
    local_app_state: &LocalInProgress,
    env: &mut dyn Env,
) -> Result<Vec<Element>, OrderKeyError> {
    // arrayToMap: the last element with a given id wins.
    let local_elements_map: HashMap<String, usize> = local_elements
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.clone(), i))
        .collect();
    let mut local_slots: Vec<Option<Element>> = local_elements.into_iter().map(Some).collect();
    let mut reconciled_elements: Vec<Element> = Vec::new();
    let mut added: HashSet<String> = HashSet::new();

    // process remote elements
    for remote_element in remote_elements {
        if added.contains(&remote_element.id) {
            continue;
        }
        let local_position = local_elements_map.get(&remote_element.id).copied();
        let local_element = local_position.and_then(|i| local_slots[i].as_ref());
        let discard_remote_element =
            should_discard_remote_element(local_app_state, local_element, &remote_element);

        match local_position {
            Some(i) if discard_remote_element => {
                let local_element = local_slots[i].take().expect("each id is added once");
                added.insert(local_element.id.clone());
                reconciled_elements.push(local_element);
            }
            _ => {
                added.insert(remote_element.id.clone());
                reconciled_elements.push(remote_element);
            }
        }
    }

    // process remaining local elements
    for local_element in local_slots.into_iter().flatten() {
        if added.insert(local_element.id.clone()) {
            reconciled_elements.push(local_element);
        }
    }

    order_by_fractional_index(&mut reconciled_elements);

    // de-duplicate indices
    sync_invalid_indices(&mut reconciled_elements, env)?;

    Ok(reconciled_elements)
}

/// `bumpElementVersions(targetElements, localElements)` from
/// `packages/excalidraw/data/restore.ts`.
///
/// When replacing elements that may exist locally, bumps their versions to
/// the local version + 1 (if the local copy is newer, or has the same
/// version with a different nonce), so that later reconciliation prefers
/// them. Use on editor boundaries such as importing a file, not for collab
/// updates. Mutates `target_elements` in place, as upstream's `bumpVersion`
/// does.
pub fn bump_element_versions(
    target_elements: &mut [Element],
    local_elements: Option<&[Element]>,
    env: &mut dyn Env,
) {
    // arrayToMap: the last element with a given id wins.
    let local_elements_map: Option<HashMap<&str, &Element>> =
        local_elements.map(|l| l.iter().map(|e| (e.id.as_str(), e)).collect());

    for element in target_elements {
        let Some(local_element) = local_elements_map
            .as_ref()
            .and_then(|m| m.get(element.id.as_str()))
        else {
            continue;
        };
        if local_element.version > element.version
            // same versions but different versionNonce means different edits
            // (this often means the element was bumped during restore e.g.
            // due to re-indexing, and the original element was modified
            // elsewhere and supplied as localElements)
            || (local_element.version == element.version && local_element.version_nonce != element.version_nonce)
        {
            bump_version(element, env, Some(local_element.version));
        }
    }
}
