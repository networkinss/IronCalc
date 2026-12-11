#![allow(clippy::unwrap_used)]

// Host functions while the engine evaluates a cell more than once: inside a
// restart caused by a dynamic array, and inside the unwind and replay of a
// deep chain (see the header of `evaluation.rs`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::model::Model;
use crate::test::util::new_empty_model;
use crate::{HostArgument, HostFunctionHandler, HostValue};

type Calls = Arc<Mutex<Vec<(String, Vec<HostArgument>)>>>;

fn number(n: f64) -> HostValue {
    HostValue::Number(n)
}

fn sum_of_numbers(arg: &HostArgument) -> f64 {
    match arg {
        HostArgument::Scalar(HostValue::Number(n)) => *n,
        HostArgument::Matrix(rows) => rows
            .iter()
            .flatten()
            .map(|v| match v {
                HostValue::Number(n) => *n,
                _ => 0.0,
            })
            .sum(),
        _ => 0.0,
    }
}

/// HOSTSUM(x) is the sum of the numbers in x, HOSTINC(x) is x + 1, HOSTERR(x)
/// is x + 1 but a `#VALUE!` error if x is 3. An error as argument is returned
/// as it is. Every call is logged.
fn handler() -> (HostFunctionHandler, Calls) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let handler: HostFunctionHandler = Box::new(move |name, args| {
        log.lock().unwrap().push((name.to_string(), args.to_vec()));
        // An error in an argument is the handler's business: pass it on.
        if let Some(HostArgument::Scalar(HostValue::Error(e))) = args.first() {
            return Some(Ok(HostValue::Error(e.clone())));
        }
        let x = args.first().map(sum_of_numbers).unwrap_or(0.0);
        match name.to_ascii_uppercase().as_str() {
            "HOSTSUM" => Some(Ok(number(x))),
            "HOSTINC" => Some(Ok(number(x + 1.0))),
            "HOSTERR" if x == 3.0 => Some(Err("three".to_string())),
            "HOSTERR" => Some(Ok(number(x + 1.0))),
            _ => None,
        }
    });
    (handler, calls)
}

fn model_with_handler<'a>() -> (Model<'a>, Calls) {
    let mut model = new_empty_model();
    let (handler, calls) = handler();
    model.set_host_function_handler(Some(handler));
    (model, calls)
}

fn restarts(model: &Model) -> u32 {
    model.evaluation.restarts_in_last_evaluation
}

/// Number of calls of each host function, by upper-case name.
fn counts(calls: &Calls) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (name, _) in calls.lock().unwrap().iter() {
        *map.entry(name.to_ascii_uppercase()).or_insert(0) += 1;
    }
    map
}

fn column(rows: &[f64]) -> HostArgument {
    HostArgument::Matrix(rows.iter().map(|r| vec![number(*r)]).collect())
}

/// Chain `A(row) = HOSTINC(A(row+1))+0` for rows `1..n`, `A(n) = last`.
fn host_chain(model: &mut Model, n: i32, last: &str) {
    for row in 1..n {
        model._set(&format!("A{row}"), &format!("=HOSTINC(A{})+0", row + 1));
    }
    model._set(&format!("A{n}"), last);
}

// B1 = SEQUENCE(3) is met after A1, which reads its spill area without
// touching B1: the evaluation restarts. The matrix of the last call is final.
#[test]
fn host_function_reads_a_spill_area_after_a_restart() {
    let (mut model, calls) = model_with_handler();
    model._set("A1", "=HOSTSUM(B2:B3)");
    model._set("B1", "=SEQUENCE(3)");
    model.evaluate();

    assert!(restarts(&model) > 0);
    assert_eq!(model._get_text("A1"), "5");
    assert_eq!(model._get_text("B2"), "2");
    assert_eq!(model._get_text("B3"), "3");
    {
        let calls = calls.lock().unwrap();
        assert!(!calls.is_empty());
        assert_eq!(calls.last().unwrap().1, vec![column(&[2.0, 3.0])]);
    }

    model.evaluate();
    assert_eq!(restarts(&model), 0);
    assert_eq!(model._get_text("A1"), "5");
    assert_eq!(
        calls.lock().unwrap().last().unwrap().1,
        vec![column(&[2.0, 3.0])]
    );
}

// A host function whose result is the size of a dynamic array, and another
// that reads the area of that array and so forces a restart.
#[test]
fn host_function_result_feeds_a_dynamic_array() {
    let (mut model, calls) = model_with_handler();
    model._set("E1", "=HOSTSUM(F2:F3)");
    model._set("F1", "=SEQUENCE(HOSTINC(2))");
    model.evaluate();

    assert!(restarts(&model) > 0);
    for (cell, value) in [("F1", "1"), ("F2", "2"), ("F3", "3"), ("E1", "5")] {
        assert_eq!(model._get_text(cell), value, "{cell}");
    }
    {
        let calls = calls.lock().unwrap();
        let sum_calls: Vec<_> = calls
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("HOSTSUM"))
            .collect();
        assert!(!sum_calls.is_empty());
        assert_eq!(sum_calls.last().unwrap().1, vec![column(&[2.0, 3.0])]);
        assert!(calls.iter().any(|(n, _)| n.eq_ignore_ascii_case("HOSTINC")));
    }

    model.evaluate();
    assert_eq!(restarts(&model), 0);
    for (cell, value) in [("F1", "1"), ("F2", "2"), ("F3", "3"), ("E1", "5")] {
        assert_eq!(model._get_text(cell), value, "{cell}");
    }
}

// A deep chain where every link is a host call, with a tiny limit.
#[test]
fn host_chain_longer_than_the_limit() {
    for max_depth in [1, 2, 3, 7] {
        let (mut model, calls) = model_with_handler();
        model.set_max_evaluation_depth(max_depth);
        let n = 40;
        host_chain(&mut model, n, "1");
        model.evaluate();

        for row in 1..=n {
            assert_eq!(
                model._get_text(&format!("A{row}")),
                (n - row + 1).to_string(),
                "A{row}, max_depth = {max_depth}"
            );
        }
        assert!(
            counts(&calls)["HOSTINC"] >= (n - 1) as usize,
            "max_depth = {max_depth}"
        );

        let before = counts(&calls)["HOSTINC"];
        model.evaluate();
        assert_eq!(model._get_text("A1"), n.to_string());
        assert_eq!(model._get_text("A20"), (n - 19).to_string());
        assert!(counts(&calls)["HOSTINC"] >= before);
    }
}

// The chain also holds when the host function is the last link.
#[test]
fn host_chain_with_the_host_call_at_the_bottom() {
    let (mut model, calls) = model_with_handler();
    model.set_max_evaluation_depth(2);
    for row in 1..30 {
        model._set(&format!("A{row}"), &format!("=A{}+1", row + 1));
    }
    model._set("A30", "=HOSTINC(5)");
    model.evaluate();
    assert_eq!(model._get_text("A30"), "6");
    assert_eq!(model._get_text("A1"), "35");
    assert!(counts(&calls)["HOSTINC"] >= 1);
}

// A chain into a ring through a host function: the ring is circular.
#[test]
fn host_chain_into_a_ring() {
    for max_depth in [1, 2, 3, usize::MAX] {
        let (mut model, _calls) = model_with_handler();
        model.set_max_evaluation_depth(max_depth);
        host_chain(&mut model, 12, "=B1");
        model._set("B1", "=HOSTINC(B2)");
        model._set("B2", "=HOSTINC(B3)");
        model._set("B3", "=HOSTINC(B1)");
        model.evaluate();
        for cell in ["B1", "B2", "B3", "A12", "A1"] {
            assert_eq!(model._get_text(cell), "#CIRC!", "{cell}, {max_depth}");
        }
    }
}

// An error of the handler in the middle of the chain goes up to the top.
#[test]
fn host_error_in_the_middle_of_a_deep_chain() {
    for max_depth in [1, 2, 3, usize::MAX] {
        let (mut model, _calls) = model_with_handler();
        model.set_max_evaluation_depth(max_depth);
        let n = 30;
        for row in 1..n {
            model._set(&format!("A{row}"), &format!("=HOSTERR(A{})+0", row + 1));
        }
        // A(n) = 1, A(n-1) = 2, A(n-2) = 3, A(n-3) = error.
        model._set(&format!("A{n}"), "1");
        model.evaluate();
        assert_eq!(model._get_text(&format!("A{}", n - 2)), "3", "{max_depth}");
        for row in 1..=(n - 3) {
            assert_eq!(
                model._get_text(&format!("A{row}")),
                "#VALUE!",
                "A{row}, {max_depth}"
            );
        }
        model.evaluate();
        assert_eq!(model._get_text("A1"), "#VALUE!");
        assert_eq!(model._get_text(&format!("A{}", n - 1)), "2");
    }
}
