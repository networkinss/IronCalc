#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use crate::expressions::token::Error;
use crate::model::{Model, NamedFunctionEntry};
use crate::test::util::new_empty_model;
use crate::{HostArgument, HostFunctionHandler, HostFunctionResult, HostValue, UserModel};

type Calls = Arc<Mutex<Vec<(String, Vec<HostArgument>)>>>;

/// A handler that answers to MYFN with `answer` and keeps a log of all the
/// calls it gets, whatever the name.
fn recording(answer: fn(&[HostArgument]) -> HostFunctionResult) -> (HostFunctionHandler, Calls) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let handler: HostFunctionHandler = Box::new(move |name, args| {
        log.lock().unwrap().push((name.to_string(), args.to_vec()));
        if name.eq_ignore_ascii_case("MYFN") {
            answer(args)
        } else {
            None
        }
    });
    (handler, calls)
}

fn number(n: f64) -> HostArgument {
    HostArgument::Scalar(HostValue::Number(n))
}

fn text(s: &str) -> HostArgument {
    HostArgument::Scalar(HostValue::String(s.to_string()))
}

fn answer_42(_: &[HostArgument]) -> HostFunctionResult {
    Some(Ok(HostValue::Number(42.0)))
}

fn model_with_handler<'a>(answer: fn(&[HostArgument]) -> HostFunctionResult) -> (Model<'a>, Calls) {
    let mut model = new_empty_model();
    let (handler, calls) = recording(answer);
    model.set_host_function_handler(Some(handler));
    (model, calls)
}

#[test]
fn without_handler_name_error() {
    let mut model = new_empty_model();
    model._set("A1", "=MYFN(1)");
    model._set("A2", "=MYFN(A1:A3)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
}

#[test]
fn unknown_to_handler_name_error() {
    let mut model = new_empty_model();
    model.set_host_function_handler(Some(Box::new(|_, _| None)));
    model._set("A1", "=MYFN(1)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
}

#[test]
fn scalar_arguments_of_each_type() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(1.5, \"text\", TRUE, FALSE)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"42");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "MYFN");
    assert_eq!(
        calls[0].1,
        vec![
            number(1.5),
            text("text"),
            HostArgument::Scalar(HostValue::Boolean(true)),
            HostArgument::Scalar(HostValue::Boolean(false)),
        ]
    );
}

#[test]
fn no_arguments_and_omitted_arguments() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN()");
    model._set("A2", "=MYFN(1,,2)");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().any(|c| c.1.is_empty()));
    assert!(calls.iter().any(|c| c.1
        == vec![
            number(1.0),
            HostArgument::Scalar(HostValue::Empty),
            number(2.0)
        ]));
}

#[test]
fn single_cell_reference_is_scalar() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "7");
    model._set("A2", "hello");
    model._set("B1", "=MYFN(A1, A2, A3)");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        vec![
            number(7.0),
            text("hello"),
            HostArgument::Scalar(HostValue::Empty)
        ]
    );
}

#[test]
fn range_is_a_matrix() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "1");
    model._set("B1", "text");
    model._set("A2", "TRUE");
    // B2 is empty
    model._set("A3", "=A1+1");
    model._set("B3", "=1/0");
    model._set("D1", "=MYFN(A1:B3)");
    model.evaluate();

    assert_eq!(model._get_text("D1"), *"42");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].1,
        vec![HostArgument::Matrix(vec![
            vec![
                HostValue::Number(1.0),
                HostValue::String("text".to_string())
            ],
            vec![HostValue::Boolean(true), HostValue::Empty],
            vec![HostValue::Number(2.0), HostValue::Error(Error::DIV)],
        ])]
    );
}

#[test]
fn range_of_one_cell_is_a_matrix() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "5");
    model._set("B1", "=MYFN(A1:A1)");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        vec![HostArgument::Matrix(vec![vec![HostValue::Number(5.0)]])]
    );
}

#[test]
fn whole_column_is_bound_to_the_used_area() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");
    model._set("B1", "=MYFN(A:A)");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        vec![HostArgument::Matrix(vec![
            vec![HostValue::Number(1.0)],
            vec![HostValue::Number(2.0)],
            vec![HostValue::Number(3.0)],
        ])]
    );
}

#[test]
fn array_argument_is_a_matrix() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN({1,2;3,4})");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        vec![HostArgument::Matrix(vec![
            vec![HostValue::Number(1.0), HostValue::Number(2.0)],
            vec![HostValue::Number(3.0), HostValue::Number(4.0)],
        ])]
    );
}

#[test]
fn formula_in_range_is_calculated_before_the_call() {
    // The formula that calls is evaluated first, in sheet order, and reads
    // formulas that come after it
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(B1:B2)");
    model._set("B1", "=C1*2");
    model._set("B2", "=B1+1");
    model._set("C1", "10");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        vec![HostArgument::Matrix(vec![
            vec![HostValue::Number(20.0)],
            vec![HostValue::Number(21.0)],
        ])]
    );
}

fn sum_of_numbers(args: &[HostArgument]) -> HostFunctionResult {
    let mut total = 0.0;
    for arg in args {
        match arg {
            HostArgument::Scalar(HostValue::Number(n)) => total += n,
            HostArgument::Matrix(rows) => {
                for value in rows.iter().flatten() {
                    if let HostValue::Number(n) = value {
                        total += n;
                    }
                }
            }
            _ => {}
        }
    }
    Some(Ok(HostValue::Number(total)))
}

#[test]
fn result_is_used_by_other_formulas() {
    let (mut model, _) = model_with_handler(sum_of_numbers);
    model._set("A1", "20");
    model._set("B1", "=MYFN(A1)*2");
    model._set("B2", "=B1+1");
    model._set("B3", "=SUM(B1:B2)");
    model.evaluate();

    assert_eq!(model._get_text("B1"), *"40");
    assert_eq!(model._get_text("B2"), *"41");
    assert_eq!(model._get_text("B3"), *"81");
}

#[test]
fn host_function_nested_in_builtin_and_builtin_in_argument() {
    let (mut model, calls) = model_with_handler(sum_of_numbers);
    model._set("A1", "=SUM(MYFN(1, 2), 10)");
    model._set("A2", "=MYFN(SUM(1, 2), MAX(4, 5))");
    model._set("A3", "=MYFN(MYFN(1, 1), 3)");
    model._set("A4", "=IF(MYFN(0) = 0, \"zero\", \"other\")");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"13");
    assert_eq!(model._get_text("A2"), *"8");
    assert_eq!(model._get_text("A3"), *"5");
    assert_eq!(model._get_text("A4"), *"zero");
    assert_eq!(calls.lock().unwrap().len(), 5);
}

#[test]
fn error_in_argument_reaches_the_handler() {
    let (mut model, calls) = model_with_handler(|args| {
        // The handler recovers from the error
        Some(Ok(match args.first() {
            Some(HostArgument::Scalar(HostValue::Error(_))) => HostValue::String("seen".into()),
            _ => HostValue::String("clean".into()),
        }))
    });
    model._set("A1", "=1/0");
    model._set("B1", "=MYFN(A1)");
    model._set("B2", "=MYFN(1/0)");
    model._set("B3", "=MYFN(NOSUCHFN(1))");
    model._set("B4", "=MYFN(1)");
    model.evaluate();

    assert_eq!(model._get_text("B1"), *"seen");
    assert_eq!(model._get_text("B2"), *"seen");
    assert_eq!(model._get_text("B3"), *"seen");
    assert_eq!(model._get_text("B4"), *"clean");
    let calls = calls.lock().unwrap();
    assert!(calls
        .iter()
        .any(|c| c.1 == vec![HostArgument::Scalar(HostValue::Error(Error::DIV))]));
    assert!(calls
        .iter()
        .any(|c| c.1 == vec![HostArgument::Scalar(HostValue::Error(Error::NAME))]));
}

#[test]
fn handler_error_is_an_error_cell() {
    let (mut model, _) = model_with_handler(|_| Some(Err("no way".to_string())));
    model._set("A1", "=MYFN(1)");
    model._set("A2", "=A1+1");
    model._set("A3", "=IFERROR(MYFN(1), \"caught\")");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#VALUE!");
    assert_eq!(model._get_text("A2"), *"#VALUE!");
    assert_eq!(model._get_text("A3"), *"caught");
}

#[test]
fn returned_values_of_each_type() {
    let mut model = new_empty_model();
    let results = Arc::new(Mutex::new(Vec::new()));
    let queue = results.clone();
    model.set_host_function_handler(Some(Box::new(move |_, _| {
        queue.lock().unwrap().pop().map(Ok)
    })));
    model._set("A1", "=MYFN()");
    for (value, expected) in [
        (HostValue::Number(2.5), "2.5"),
        (HostValue::String("hi".into()), "hi"),
        (HostValue::Boolean(true), "TRUE"),
        (HostValue::Error(Error::NA), "#N/A"),
        (HostValue::Error(Error::DIV), "#DIV/0!"),
    ] {
        results.lock().unwrap().push(value);
        model.evaluate();
        assert_eq!(model._get_text("A1"), expected);
    }
}

#[test]
fn returned_non_finite_number_is_a_number_error() {
    let (mut model, _) = model_with_handler(|_| Some(Ok(HostValue::Number(f64::INFINITY))));
    model._set("A1", "=MYFN(1)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NUM!");
}

#[test]
fn lambda_argument_is_an_error_and_not_a_call() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(LAMBDA(x, x))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#VALUE!");
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn cycle_through_the_host_function() {
    let (mut model, _) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(A1)");
    model._set("B1", "=MYFN(B2)");
    model._set("B2", "=B1+1");
    model._set("C1", "=SUM(C1)");
    model.evaluate();

    // Like the cycle through a built-in function, whatever the handler says
    assert_eq!(model._get_text("C1"), *"#CIRC!");
    assert_eq!(model._get_text("A1"), *"#CIRC!");
    assert_eq!(model._get_text("B1"), *"#CIRC!");
    assert_eq!(model._get_text("B2"), *"#CIRC!");
}

#[test]
fn named_function_wins_over_the_handler() {
    let (mut model, calls) = model_with_handler(answer_42);
    model
        .new_named_function(NamedFunctionEntry::new("MYFN", "6*7+1"))
        .unwrap();
    model._set("A1", "=MYFN()");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"43");
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn bound_variable_wins_over_the_handler() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=LET(MYFN, LAMBDA(x, x + 1), MYFN(1))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"2");
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn built_in_name_never_reaches_the_handler() {
    let mut model = new_empty_model();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    model.set_host_function_handler(Some(Box::new(move |name, _| {
        log.lock().unwrap().push(name.to_string());
        Some(Ok(HostValue::Number(-1.0)))
    })));
    model._set("A1", "=SUM(1, 2)");
    model._set("A2", "=sum(1, 2)");
    model._set("A3", "=MYFN(1)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"3");
    assert_eq!(model._get_text("A2"), *"3");
    assert_eq!(model._get_text("A3"), *"-1");
    assert_eq!(*calls.lock().unwrap(), vec!["MYFN".to_string()]);
}

#[test]
fn clearing_the_handler_restores_name_error() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(1)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"42");

    model.set_host_function_handler(None);
    // Nothing changes until the next evaluation
    assert_eq!(model._get_text("A1"), *"42");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[test]
fn handler_is_kept_after_a_returned_error() {
    let (mut model, calls) = model_with_handler(|args| match args.first() {
        Some(HostArgument::Scalar(HostValue::Number(n))) if *n < 0.0 => {
            Some(Err("negative".to_string()))
        }
        _ => Some(Ok(HostValue::Number(1.0))),
    });
    model._set("A1", "=MYFN(-1)");
    model._set("A2", "=MYFN(1)");
    model._set("A3", "=LAMBDA(x, x)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#VALUE!");
    assert_eq!(model._get_text("A2"), *"1");
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[test]
fn call_count_per_evaluation() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MYFN(1)");
    model._set("A2", "=MYFN(2)");
    model._set("A3", "=A1+A2");
    model.evaluate();
    assert_eq!(calls.lock().unwrap().len(), 2);

    // Every formula is evaluated on every evaluation
    model.evaluate();
    assert_eq!(calls.lock().unwrap().len(), 4);
}

#[test]
fn letter_case_of_the_name_is_the_one_of_the_formula() {
    for name in ["MYFN", "myfn", "MyFn"] {
        let (mut model, calls) = model_with_handler(answer_42);
        model._set("A1", &format!("={name}(1)"));
        model.evaluate();

        assert_eq!(model._get_text("A1"), *"42");
        assert_eq!(calls.lock().unwrap()[0].0, name);
    }
}

#[test]
fn cross_sheet_range() {
    let (mut model, calls) = model_with_handler(answer_42);
    model.add_sheet("Data").unwrap();
    model._set("Data!A1", "1");
    model._set("Data!B1", "x");
    model._set("Data!A2", "=A1+1");
    model._set("A1", "=MYFN(Data!A1:B2)");
    model._set("A2", "=MYFN(Data!A1)");
    model.evaluate();

    let calls = calls.lock().unwrap();
    assert!(calls.iter().any(|c| c.1
        == vec![HostArgument::Matrix(vec![
            vec![HostValue::Number(1.0), HostValue::String("x".to_string())],
            vec![HostValue::Number(2.0), HostValue::Empty],
        ])]));
    assert!(calls.iter().any(|c| c.1 == vec![number(1.0)]));
}

#[test]
fn defined_name_range_is_a_matrix() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "1");
    model._set("A2", "2");
    model
        .new_defined_name(crate::DefinedNameEntry::new("Rates", "=Sheet1!$A$1:$A$2"))
        .unwrap();
    model._set("B1", "=MYFN(Rates)");
    model.evaluate();

    assert_eq!(
        calls.lock().unwrap()[0].1,
        vec![HostArgument::Matrix(vec![
            vec![HostValue::Number(1.0)],
            vec![HostValue::Number(2.0)],
        ])]
    );
}

#[test]
fn user_model() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    let (handler, calls) = recording(sum_of_numbers);
    model.set_host_function_handler(Some(handler));
    model.set_user_input(0, 1, 1, "20").unwrap();
    model.set_user_input(0, 1, 2, "=MYFN(A1:A2)*2").unwrap();
    model.set_user_input(0, 2, 1, "=MYFN(A1)").unwrap();

    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "80");
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "20");
    assert!(!calls.lock().unwrap().is_empty());

    model.set_host_function_handler(None);
    model.evaluate();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "#NAME?");
}

// The parser keeps the case as typed, but the workbook stores the name in
// lowercase and formulas that differ only in the case of the name share one
// parsed formula: the first one entered in the session, or the lowercase
// stored name after loading. The handler should compare names without case.
#[test]
fn letter_case_formulas_that_differ_only_in_case_share_the_name() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=MyFn(1)");
    model._set("A2", "=MYFN(1)");
    model.evaluate();

    let names: Vec<String> = calls.lock().unwrap().iter().map(|c| c.0.clone()).collect();
    assert_eq!(names, vec!["MyFn".to_string(), "MyFn".to_string()]);
}

#[test]
fn letter_case_after_loading_is_the_stored_one() {
    let mut model = new_empty_model();
    model._set("A1", "=MyFn(1)");
    let mut model = Model::from_workbook(model.workbook, "en").unwrap();
    let (handler, calls) = recording(answer_42);
    model.set_host_function_handler(Some(handler));
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"42");
    assert_eq!(calls.lock().unwrap()[0].0, "myfn");
}

// A name qualified with a sheet is not a call to a host function
#[test]
fn sheet_qualified_name_is_not_a_host_function() {
    let (mut model, calls) = model_with_handler(answer_42);
    model._set("A1", "=Sheet1!MYFN(1)");
    model._set("A2", "=Sheet1!MYFN");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
    assert!(calls.lock().unwrap().is_empty());
}
