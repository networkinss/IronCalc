#![allow(clippy::unwrap_used)]

// `Model::evaluate_cells`: evaluating a list of cells instead of the whole
// workbook.
//
// * A cell that is not on the list keeps its stored value, even when stale.
// * A listed cell sees the fresh value of the listed cells it reads.
// * Listing the cells that depend on a change gives the same workbook as a
//   full `evaluate` (property tests with a fixed seed).

use std::collections::{HashMap, HashSet};

use super::test_order_independence::{build, random_sheet};
use crate::test::util::new_empty_model;
use crate::Model;

/// Every formula cell (including array anchors) of the workbook.
fn formula_cells(model: &Model) -> Vec<(u32, i32, i32)> {
    let mut found = Vec::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for (row, column, cell) in worksheet.sheet_data.cells() {
            if matches!(
                &*cell,
                crate::types::Cell::CellFormula { .. } | crate::types::Cell::ArrayFormula { .. }
            ) {
                found.push((sheet as u32, row, column));
            }
        }
    }
    found.sort();
    found
}

/// The text of every non-empty cell of the first sheets in a generous area.
fn texts(model: &Model, sheets: u32) -> HashMap<(u32, i32, i32), String> {
    let mut all = HashMap::new();
    for sheet in 0..sheets {
        for row in 1..=12 {
            for column in 1..=12 {
                let text = model._get_text_at(sheet, row, column);
                if !text.is_empty() {
                    all.insert((sheet, row, column), text);
                }
            }
        }
    }
    all
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn empty_list_changes_nothing() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+1");
    model.evaluate();
    model._set("A1", "10");
    model.evaluate_cells(&[]);
    assert_eq!(model._get_text("B1"), "2");
    model.evaluate_cells(&[(0, 1, 2)]);
    assert_eq!(model._get_text("B1"), "11");
}

#[test]
fn a_cell_not_on_the_list_keeps_its_stale_value() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+1");
    model._set("C1", "=B1+1");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "3");
    model._set("A1", "10");
    // C1 reads the stored B1.
    model.evaluate_cells(&[(0, 1, 3)]);
    assert_eq!(model._get_text("B1"), "2");
    assert_eq!(model._get_text("C1"), "3");
    // B1 listed: its new value, and C1 is still stale.
    model.evaluate_cells(&[(0, 1, 2)]);
    assert_eq!(model._get_text("B1"), "11");
    assert_eq!(model._get_text("C1"), "3");
    model.evaluate_cells(&[(0, 1, 3)]);
    assert_eq!(model._get_text("C1"), "12");
}

#[test]
fn listed_cells_read_each_other_fresh_in_any_order() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    for row in 2..=6 {
        model._set(&format!("A{row}"), &format!("=A{}+1", row - 1));
    }
    model.evaluate();
    model._set("A1", "100");
    // Dependents first, then the inputs they need.
    model.evaluate_cells(&[
        (0, 6, 1),
        (0, 4, 1),
        (0, 5, 1),
        (0, 3, 1),
        (0, 2, 1),
        (0, 4, 1),
    ]);
    assert_eq!(model._get_text("A6"), "105");
    assert_eq!(model._get_text("A2"), "101");
}

#[test]
fn ranges_and_other_sheets() {
    let mut model = new_empty_model();
    model.add_sheet("Other").unwrap();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("B1", "=SUM(A1:A2)");
    model._set("Other!A1", "=Sheet1!B1*10");
    model._set("Other!A2", "=Sheet1!B1+Other!A1");
    model.evaluate();
    assert_eq!(model._get_text("Other!A2"), "33");
    model._set("A2", "5");
    // B1 is listed, Other!A1 is not: Other!A2 uses the stored Other!A1.
    model.evaluate_cells(&[(0, 1, 2), (1, 2, 1)]);
    assert_eq!(model._get_text("B1"), "6");
    assert_eq!(model._get_text("Other!A1"), "30");
    assert_eq!(model._get_text("Other!A2"), "36");
    model.evaluate_cells(&[(1, 1, 1), (1, 2, 1)]);
    assert_eq!(model._get_text("Other!A1"), "60");
    assert_eq!(model._get_text("Other!A2"), "66");
}

#[test]
fn cycles_among_listed_cells_are_circular() {
    let mut model = new_empty_model();
    model._set("A1", "=B1+1");
    model._set("B1", "=A1+1");
    model._set("C1", "=B1");
    model.evaluate_cells(&[(0, 1, 1), (0, 1, 2), (0, 1, 3)]);
    assert_eq!(model._get_text("A1"), "#CIRC!");
    assert_eq!(model._get_text("B1"), "#CIRC!");
    assert_eq!(model._get_text("C1"), "#CIRC!");
    // The verdict does not depend on where the loop is entered.
    let mut other = new_empty_model();
    other._set("A1", "=B1+1");
    other._set("B1", "=A1+1");
    other.evaluate_cells(&[(0, 1, 2), (0, 1, 1)]);
    assert_eq!(other._get_text("A1"), "#CIRC!");
    assert_eq!(other._get_text("B1"), "#CIRC!");
}

#[test]
fn a_cycle_closed_through_an_unlisted_cell_is_not_seen() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+1");
    model._set("C1", "=B1+1");
    model.evaluate();
    // B1 now reads C1: a loop, but only if both are recomputed.
    model._set("B1", "=C1+1");
    model.evaluate_cells(&[(0, 1, 2)]);
    assert_eq!(model._get_text("B1"), "4");
    model.evaluate_cells(&[(0, 1, 2), (0, 1, 3)]);
    assert_eq!(model._get_text("B1"), "#CIRC!");
    assert_eq!(model._get_text("C1"), "#CIRC!");
}

#[test]
fn a_listed_anchor_updates_its_spill() {
    let mut model = new_empty_model();
    model._set("B1", "2");
    model._set("A1", "=SEQUENCE(B1)");
    model._set("C1", "=SUM(A1:A5)");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "3");
    model._set("B1", "4");
    // Anchor not listed: its spill and the reader of it stay as they were.
    model.evaluate_cells(&[(0, 1, 3)]);
    assert_eq!(model._get_text("A3"), "");
    assert_eq!(model._get_text("C1"), "3");
    // Anchor and reader listed, reader first.
    model.evaluate_cells(&[(0, 1, 3), (0, 1, 1)]);
    assert_eq!(model._get_text("A4"), "4");
    assert_eq!(model._get_text("C1"), "10");
    // The spill shrinks.
    model._set("B1", "1");
    model.evaluate_cells(&[(0, 1, 1), (0, 1, 3)]);
    assert_eq!(model._get_text("A2"), "");
    assert_eq!(model._get_text("C1"), "1");
}

#[test]
fn a_stale_spill_of_an_unlisted_anchor_is_read_as_stored() {
    let mut model = new_empty_model();
    model._set("B1", "3");
    model._set("A1", "=SEQUENCE(B1)");
    model._set("C1", "=A3*2");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "6");
    model._set("B1", "1");
    model.evaluate_cells(&[(0, 1, 3)]);
    // No restart, no recalculation of the anchor: A3 is still there.
    assert_eq!(model._get_text("A3"), "3");
    assert_eq!(model._get_text("C1"), "6");
    assert_eq!(model.evaluation.restarts_in_last_evaluation, 0);
}

#[test]
fn volatile_functions_recompute_only_when_listed() {
    let mut model = new_empty_model();
    model._set("A1", "=RAND()");
    model._set("B1", "=RAND()");
    model.evaluate();
    let (a, b) = (model._get_text("A1"), model._get_text("B1"));
    model.evaluate_cells(&[(0, 1, 1)]);
    assert_ne!(model._get_text("A1"), a);
    assert_eq!(model._get_text("B1"), b);
    model.evaluate_cells(&[]);
    assert_eq!(model._get_text("B1"), b);
}

#[test]
fn entries_that_are_no_formula_are_ignored() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=SEQUENCE(2)");
    model._set("C1", "=A1+1");
    model.evaluate();
    model._set("A1", "7");
    model.evaluate_cells(&[
        (0, 1, 1),         // constant
        (0, 2, 2),         // spill cell
        (0, 9, 9),         // empty
        (5, 1, 1),         // no such sheet
        (0, 0, 0),         // outside the grid
        (0, 2_000_000, 1), // outside the grid
        (0, 1, 3),
    ]);
    assert_eq!(model._get_text("A1"), "7");
    assert_eq!(model._get_text("B2"), "2");
    assert_eq!(model._get_text("C1"), "8");
}

#[test]
fn user_model_evaluates_a_list() {
    let mut model = crate::UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 2, "=A1+1").unwrap();
    model.pause_evaluation();
    model.set_user_input(0, 1, 1, "5").unwrap();
    model.evaluate_cells(&[(0, 1, 2)]);
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "6");
}

/// Scalar sheets with a known dependency graph: the cells to list are the
/// transitive dependents of the inputs that were edited. Column A of two
/// sheets; a formula reads only cells in rows above its own, on either sheet,
/// so there is no cycle.
#[test]
fn listing_the_dependents_equals_a_full_evaluation() {
    const INPUTS: i32 = 6;
    const FORMULAS: i32 = 24;
    for seed in 1..=500u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut contents: Vec<((u32, i32), String)> = Vec::new();
        let mut deps: HashMap<(u32, i32), Vec<(u32, i32)>> = HashMap::new();
        for row in 1..=INPUTS {
            contents.push(((0, row), format!("{}", rng.below(9))));
        }
        for i in 0..FORMULAS {
            let sheet = (i % 2) as u32;
            let row = INPUTS + 1 + i / 2;
            let pick = |rng: &mut Rng| (rng.below(2) as u32, 1 + rng.below(row as u64 - 1) as i32);
            let (text, reads) = match rng.below(3) {
                0 => {
                    let a = pick(&mut rng);
                    (format!("={}+1", name(a, sheet)), vec![a])
                }
                1 => {
                    let a = pick(&mut rng);
                    let b = pick(&mut rng);
                    (
                        format!("={}+{}", name(a, sheet), name(b, sheet)),
                        vec![a, b],
                    )
                }
                _ => {
                    let (s, from) = pick(&mut rng);
                    let to = from + rng.below((row - from) as u64) as i32;
                    let prefix = if s == sheet {
                        String::new()
                    } else {
                        format!("Sheet{}!", s + 1)
                    };
                    (
                        format!("=SUM({prefix}A{from}:A{to})"),
                        (from..=to).map(|r| (s, r)).collect(),
                    )
                }
            };
            contents.push(((sheet, row), text));
            deps.insert((sheet, row), reads);
        }
        let make = || {
            let mut model = new_empty_model();
            model.add_sheet("Sheet2").unwrap();
            for ((sheet, row), text) in &contents {
                model.set_user_input(*sheet, *row, 1, text.clone()).unwrap();
            }
            model.evaluate();
            model
        };
        let mut full = make();
        let mut partial = make();

        let mut dirty: HashSet<(u32, i32)> = HashSet::new();
        for _ in 0..1 + rng.below(2) {
            let row = 1 + rng.below(INPUTS as u64) as i32;
            let value = format!("{}", 10 + rng.below(90));
            full.set_user_input(0, row, 1, value.clone()).unwrap();
            partial.set_user_input(0, row, 1, value).unwrap();
            dirty.insert((0, row));
        }
        // Transitive closure of the dependents.
        loop {
            let before = dirty.len();
            for (cell, reads) in &deps {
                if reads.iter().any(|r| dirty.contains(r)) {
                    dirty.insert(*cell);
                }
            }
            if dirty.len() == before {
                break;
            }
        }
        let mut list: Vec<(u32, i32, i32)> = dirty
            .iter()
            .filter(|c| deps.contains_key(c))
            .map(|(s, r)| (*s, *r, 1))
            .collect();
        for i in (1..list.len()).rev() {
            let j = rng.below(i as u64 + 1) as usize;
            list.swap(i, j);
        }
        let stale = texts(&partial, 2);
        full.evaluate();
        partial.evaluate_cells(&list);
        assert_eq!(texts(&full, 2), texts(&partial, 2), "seed {seed}");

        // The list is honoured: take one dependent whose value changed off
        // the list and it keeps its stale value.
        let changed: Vec<_> = list
            .iter()
            .filter(|c| stale.get(c) != texts(&full, 2).get(c))
            .copied()
            .collect();
        if let Some(&left_off) = changed.first() {
            let mut again = make();
            for &(sheet, row) in dirty.iter().filter(|c| !deps.contains_key(c)) {
                let value = full._get_text_at(sheet, row, 1);
                again.set_user_input(sheet, row, 1, value).unwrap();
            }
            let rest: Vec<_> = list.iter().copied().filter(|&c| c != left_off).collect();
            again.evaluate_cells(&rest);
            assert_eq!(
                again._get_text_at(left_off.0, left_off.1, 1),
                stale[&left_off],
                "seed {seed}"
            );
        }
    }
}

fn name((sheet, row): (u32, i32), from: u32) -> String {
    if sheet == from {
        format!("A{row}")
    } else {
        format!("Sheet{}!A{row}", sheet + 1)
    }
}

/// Random sheets with spills and computed references: the cells that changed
/// in the full evaluation, plus every array anchor, are enough to bring the
/// stale workbook to the same state. Sheets where a #SPILL! or #CIRC! shows
/// depend on history by design (see the order independence test) and are
/// compared only when the full evaluation shows none.
#[test]
fn listing_the_changed_cells_equals_a_full_evaluation_with_spills() {
    let mut compared = 0;
    for seed in 1..=1000u64 {
        let cells = random_sheet(seed);
        let constants: Vec<&(String, String)> =
            cells.iter().filter(|(_, c)| !c.starts_with('=')).collect();
        if constants.is_empty() {
            continue;
        }
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let (reference, _) = constants[rng.below(constants.len() as u64) as usize];
        let new_value = format!("{}", 5 + rng.below(4));

        let mut full = build(&cells);
        full.evaluate();
        let mut partial = build(&cells);
        partial.evaluate();
        let before = texts(&full, 1);
        full._set(reference, &new_value);
        partial._set(reference, &new_value);
        full.evaluate();
        let after = texts(&full, 1);
        if after.values().any(|t| t == "#SPILL!" || t == "#CIRC!")
            || before.values().any(|t| t == "#SPILL!" || t == "#CIRC!")
        {
            continue;
        }
        let changed: HashSet<(u32, i32, i32)> = before
            .keys()
            .chain(after.keys())
            .filter(|k| before.get(k) != after.get(k))
            .copied()
            .collect();
        let list: Vec<(u32, i32, i32)> = formula_cells(&partial)
            .into_iter()
            .filter(|c| {
                changed.contains(c)
                    || matches!(
                        partial
                            .workbook
                            .worksheet(0)
                            .unwrap()
                            .cell(c.1, c.2)
                            .as_deref(),
                        Some(crate::types::Cell::ArrayFormula { .. })
                    )
            })
            .collect();
        partial.evaluate_cells(&list);
        assert_eq!(after, texts(&partial, 1), "seed {seed}: {cells:?}");
        compared += 1;
    }
    assert!(compared > 50, "only {compared} sheets compared");
}

#[test]
fn listing_every_formula_is_a_full_evaluation() {
    for seed in 1..=1000u64 {
        let cells = random_sheet(seed);
        let mut full = build(&cells);
        full.evaluate();
        let mut listed = build(&cells);
        let all = formula_cells(&listed);
        listed.evaluate_cells(&all);
        assert_eq!(texts(&full, 1), texts(&listed, 1), "seed {seed}: {cells:?}");
    }
}
