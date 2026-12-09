//! `positionElementsOnGrid` (`packages/element/src/positionElementsOnGrid.ts`):
//! lays units of elements out in a roughly square grid centered on a point,
//! as inserting several images at once does.

use crate::env::Env;
use crate::geometry::bounds::get_common_bounds;
use crate::model::Element;
use crate::rough::jsmath;
use crate::transform::update::{new_element_with_copy, Updates};

/// `positionElementsOnGrid(elements, centerX, centerY, padding)`: each unit
/// (upstream's "atomic unit", an element or a group of them moved
/// together) takes a cell of a grid of `ceil(sqrt(n))` columns; rows are
/// as tall as their tallest unit, each row is centered horizontally on
/// `center_x`, and the whole grid vertically on `center_y`, with `padding`
/// between units and rows. Returns the moved copies
/// (`newElementWith({x, y})`, so a unit already in place keeps its
/// version), in order.
pub fn position_elements_on_grid(
    units: &[Vec<Element>],
    center_x: f64,
    center_y: f64,
    padding: f64,
    env: &mut dyn Env,
) -> Vec<Element> {
    let mut res = Vec::new();
    if units.is_empty() {
        return res;
    }

    let num_units = units.len();
    let num_columns = jsmath::max(1.0, (num_units as f64).sqrt().ceil()) as usize;

    struct UnitBound<'a> {
        elements: &'a [Element],
        bounds: [f64; 4],
        width: f64,
        height: f64,
    }
    struct RowProperties<'a> {
        unit_bounds: Vec<UnitBound<'a>>,
        width: f64,
        max_height: f64,
    }

    // sum of max heights of rows, without inter-row padding
    let mut total_grid_actual_height = 0.0;
    let row_properties: Vec<RowProperties<'_>> = units
        .chunks(num_columns)
        .map(|row_units| {
            let mut row_width = 0.0;
            let mut max_unit_height_in_row = 0.0;
            let unit_bounds: Vec<UnitBound<'_>> = row_units
                .iter()
                .map(|unit| {
                    let [min_x, min_y, max_x, max_y] = get_common_bounds(unit, None);
                    UnitBound {
                        elements: unit,
                        bounds: [min_x, min_y, max_x, max_y],
                        width: max_x - min_x,
                        height: max_y - min_y,
                    }
                })
                .collect();
            for (index, unit_bound) in unit_bounds.iter().enumerate() {
                row_width += unit_bound.width;
                // padding between units in the same row, not after the last
                if index < unit_bounds.len() - 1 {
                    row_width += padding;
                }
                if unit_bound.height > max_unit_height_in_row {
                    max_unit_height_in_row = unit_bound.height;
                }
            }
            total_grid_actual_height += max_unit_height_in_row;
            RowProperties {
                unit_bounds,
                width: row_width,
                max_height: max_unit_height_in_row,
            }
        })
        .collect();

    let rows = row_properties.len() as f64;
    let total_grid_height_with_padding =
        total_grid_actual_height + jsmath::max(0.0, rows - 1.0) * padding;

    // the grid centered vertically on `center_y`
    let mut current_y = center_y - total_grid_height_with_padding / 2.0;

    for row in &row_properties {
        // each row centered horizontally on `center_x`
        let mut current_x = center_x - row.width / 2.0;
        for unit_bound in &row.unit_bounds {
            let [original_min_x, original_min_y, ..] = unit_bound.bounds;
            let offset_x = current_x - original_min_x;
            let offset_y = current_y - original_min_y;
            for element in unit_bound.elements {
                let updates = Updates::new()
                    .num("x", element.x + offset_x)
                    .num("y", element.y + offset_y);
                res.push(new_element_with_copy(element, env, &updates, false));
            }
            current_x += unit_bound.width + padding;
        }
        current_y += row.max_height + padding;
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::new_element::{new_element, ElementOpts, GenericElementType};
    use crate::env::DeterministicEnv;

    fn rect(x: f64, y: f64, width: f64, height: f64, env: &mut dyn Env) -> Element {
        let opts = ElementOpts {
            x,
            y,
            width,
            height,
            ..ElementOpts::default()
        };
        new_element(GenericElementType::Rectangle, &opts, env)
    }

    fn xy(elements: &[Element]) -> Vec<(f64, f64)> {
        elements.iter().map(|e| (e.x, e.y)).collect()
    }

    #[test]
    fn one_unit_is_centered() {
        let mut env = DeterministicEnv::new(0);
        let r = rect(0.0, 0.0, 100.0, 40.0, &mut env);
        let out = position_elements_on_grid(&[vec![r.clone()]], 500.0, 300.0, 50.0, &mut env);
        assert_eq!(xy(&out), vec![(450.0, 280.0)]);
        assert_eq!(out[0].version, r.version + 1);
        // already in place: unchanged, version kept
        let again =
            position_elements_on_grid(std::slice::from_ref(&out), 500.0, 300.0, 50.0, &mut env);
        assert_eq!(again, out);
    }

    #[test]
    fn units_fill_rows_of_ceil_sqrt_columns() {
        let mut env = DeterministicEnv::new(0);
        // 3 units: 2 columns, rows [a, b] and [c]
        let a = rect(0.0, 0.0, 100.0, 100.0, &mut env);
        let b = rect(0.0, 0.0, 50.0, 20.0, &mut env);
        let c = rect(7.0, 9.0, 30.0, 40.0, &mut env);
        let out = position_elements_on_grid(&[vec![a], vec![b], vec![c]], 0.0, 0.0, 10.0, &mut env);
        // rows: width 160 (height 100), width 30 (height 40); total 150
        assert_eq!(xy(&out), vec![(-80.0, -75.0), (30.0, -75.0), (-15.0, 35.0)]);
    }

    #[test]
    fn a_unit_moves_together() {
        let mut env = DeterministicEnv::new(0);
        let a = rect(0.0, 0.0, 10.0, 10.0, &mut env);
        let b = rect(20.0, 30.0, 10.0, 10.0, &mut env);
        let out = position_elements_on_grid(&[vec![a, b]], 100.0, 100.0, 50.0, &mut env);
        // unit bounds 30 × 40 centered on (100, 100)
        assert_eq!(xy(&out), vec![(85.0, 80.0), (105.0, 110.0)]);
        assert!(position_elements_on_grid(&[], 0.0, 0.0, 50.0, &mut env).is_empty());
    }
}
