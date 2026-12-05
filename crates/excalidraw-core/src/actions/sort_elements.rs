//! Port of `packages/element/src/sortElements.ts`: repairs of the array
//! order that group members and bound texts rely on.
//!
//! The functions return a permutation (positions into the input) so callers
//! can reorder without cloning elements.

use std::collections::{HashMap, HashSet};

use crate::model::{BoundElementType, Element, ElementData};

/// `defragmentGroups(elements)`: makes every group contiguous, keeping the
/// first-seen order of groups and loose elements at each nesting level.
pub fn defragment_groups(elements: &[Element]) -> Vec<usize> {
    fn group_id_at_level(element: &Element, level: usize) -> Option<&str> {
        let len = element.group_ids.len();
        if level < len {
            Some(element.group_ids[len - level - 1].as_str())
        } else {
            None
        }
    }

    fn order_level(elements: &[Element], level_elements: &[usize], level: usize) -> Vec<usize> {
        enum Slot<'a> {
            Element(usize),
            Group(&'a str),
        }
        let mut buckets: HashMap<&str, Vec<usize>> = HashMap::new();
        // Slots preserve first-occurrence order: a groupId reserves its slot
        // the first time one of its members is seen; loose elements occupy
        // their own slot. Groups are then expanded (and recursed into) in place.
        let mut slots: Vec<Slot> = Vec::new();
        for &i in level_elements {
            match group_id_at_level(&elements[i], level) {
                None => slots.push(Slot::Element(i)),
                Some(group_id) => {
                    let bucket = buckets.entry(group_id).or_insert_with(|| {
                        slots.push(Slot::Group(group_id));
                        Vec::new()
                    });
                    bucket.push(i);
                }
            }
        }
        slots
            .into_iter()
            .flat_map(|slot| match slot {
                Slot::Element(i) => vec![i],
                Slot::Group(g) => order_level(elements, &buckets[g], level + 1),
            })
            .collect()
    }

    let all: Vec<usize> = (0..elements.len()).collect();
    // `groupIds` is stored innermost-first, so the outermost group is the
    // last entry. We recurse from level 0 (outermost) inward.
    let sorted = order_level(elements, &all, 0);
    // if there's a bug which resulted in losing some of the elements, return
    // original instead as that's better than losing data
    if sorted.len() != elements.len() {
        return all;
    }
    sorted
}

/// `normalizeBoundElementsOrder(elements)`: puts each bound text right
/// after its container (the container keeps its place).
pub fn normalize_bound_elements_order(elements: &[Element]) -> Vec<usize> {
    let refs: Vec<&Element> = elements.iter().collect();
    normalize_bound_elements_order_refs(&refs)
}

fn normalize_bound_elements_order_refs(elements: &[&Element]) -> Vec<usize> {
    // arrayToMap: last element with an id wins
    let elements_map: HashMap<&str, usize> = elements
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();

    let mut sorted: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let add = |i: usize, sorted: &mut Vec<usize>, seen: &mut HashSet<usize>| {
        if seen.insert(i) {
            sorted.push(i);
        }
    };

    for (i, element) in elements.iter().enumerate() {
        if seen.contains(&i) {
            continue;
        }

        if let Some(bound) = element.bound_elements.as_ref().filter(|b| !b.is_empty()) {
            add(i, &mut sorted, &mut seen);
            for bound_element in bound {
                if let Some(&child) = elements_map.get(bound_element.id.as_str()) {
                    if bound_element.kind == BoundElementType::Text {
                        add(child, &mut sorted, &mut seen);
                    }
                }
            }
            continue;
        }

        // if element has a container and container lists it, skip this element
        // as it'll be taken care of by the container
        if let ElementData::Text(t) = &element.data {
            if let Some(container_id) = t.container_id.as_deref().filter(|c| !c.is_empty()) {
                let listed = elements_map.get(container_id).is_some_and(|&c| {
                    elements[c]
                        .bound_elements
                        .iter()
                        .flatten()
                        .any(|b| b.id == element.id)
                });
                if listed {
                    continue;
                }
            }
        }

        add(i, &mut sorted, &mut seen);
    }

    // if there's a bug which resulted in losing some of the elements, return
    // original instead as that's better than losing data
    if sorted.len() != elements.len() {
        return (0..elements.len()).collect();
    }
    sorted
}

/// `normalizeElementOrder(elements)`: [`defragment_groups`], then
/// [`normalize_bound_elements_order`]. Returns positions into `elements`.
pub fn normalize_element_order(elements: &[Element]) -> Vec<usize> {
    let defragmented = defragment_groups(elements);
    let refs: Vec<&Element> = defragmented.iter().map(|&i| &elements[i]).collect();
    normalize_bound_elements_order_refs(&refs)
        .into_iter()
        .map(|j| defragmented[j])
        .collect()
}

/// Applies a permutation from this module to `elements`.
pub fn apply_order(elements: Vec<Element>, order: &[usize]) -> Vec<Element> {
    let mut slots: Vec<Option<Element>> = elements.into_iter().map(Some).collect();
    order
        .iter()
        .map(|&i| slots[i].take().expect("permutation"))
        .collect()
}
