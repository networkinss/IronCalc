#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// A call to a name that is not a built-in function, not bound by LET or
// LAMBDA and not a workbook named function is a #NAME? error.

#[test]
fn unknown_function_is_name_error() {
    let mut model = new_empty_model();
    model._set("A1", "=NOSUCHFN(1)");
    model._set("A2", "=NOSUCHFN()");
    model._set("A3", "=NOSUCHFN(1, \"a\", TRUE)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
    assert_eq!(model._get_text("A3"), *"#NAME?");
}

#[test]
fn unknown_function_with_range_argument() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("B1", "=NOSUCHFN(A1:A2)");
    model._set("B2", "=NOSUCHFN(A:A)");
    model._set("B3", "=NOSUCHFN(A1)");
    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#NAME?");
    assert_eq!(model._get_text("B2"), *"#NAME?");
    assert_eq!(model._get_text("B3"), *"#NAME?");
}

#[test]
fn unknown_function_nested_in_builtin() {
    let mut model = new_empty_model();
    model._set("A1", "=SUM(NOSUCHFN(1), 2)");
    model._set("A2", "=NOSUCHFN(1) * 2");
    model._set("A3", "=IFERROR(NOSUCHFN(1), 5)");
    model._set("A4", "=ISERROR(NOSUCHFN(1))");
    model._set("A5", "=SUM(1, NOSUCHFN(SUM(1, 2)))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
    assert_eq!(model._get_text("A3"), *"5");
    assert_eq!(model._get_text("A4"), *"TRUE");
    assert_eq!(model._get_text("A5"), *"#NAME?");
}

#[test]
fn unknown_function_argument_is_not_calculated_into_the_result() {
    // The result is #NAME? whatever the arguments are, also errors
    let mut model = new_empty_model();
    model._set("A1", "=1/0");
    model._set("B1", "=NOSUCHFN(A1)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#DIV/0!");
    assert_eq!(model._get_text("B1"), *"#NAME?");
}

#[test]
fn unknown_function_name_keeps_its_case_in_the_formula() {
    let mut model = new_empty_model();
    model._set("A1", "=NoSuchFn(1)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_formula("A1"), "=NoSuchFn(1)");

    let mut model = new_empty_model();
    model._set("A1", "=nosuchfn(1)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_formula("A1"), "=nosuchfn(1)");
}

#[test]
fn unknown_function_in_other_sheet_is_name_error() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("Sheet2!A1", "=NOSUCHFN(Sheet1!A1)");
    model.evaluate();

    assert_eq!(model._get_text("Sheet2!A1"), *"#NAME?");
}

#[test]
fn unknown_function_inside_lambda_body() {
    let mut model = new_empty_model();
    model._set("A1", "=LAMBDA(x, NOSUCHFN(x))(1)");
    model._set("A2", "=LET(f, LAMBDA(x, NOSUCHFN(x)), f(1))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
}

#[test]
fn unknown_sheet_qualified_function_is_name_error() {
    let mut model = new_empty_model();
    model._set("A1", "=Sheet1!NOSUCHFN");
    model._set("A2", "=Sheet1!NOSUCHFN(1)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
}

#[test]
fn unknown_defined_name_is_name_error() {
    let mut model = new_empty_model();
    model._set("A1", "=NoSuchName");
    model._set("A2", "=NoSuchName + 1");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
    assert_eq!(model._get_text("A2"), *"#NAME?");
}

// A LET variable that is not a lambda, called as a function
#[test]
fn calling_a_variable_that_is_not_a_lambda() {
    let mut model = new_empty_model();
    model._set("A1", "=LET(x, 1, x(2))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#VALUE!");
}

#[test]
fn calling_a_variable_that_is_a_lambda() {
    let mut model = new_empty_model();
    model._set("A1", "=LET(f, LAMBDA(x, x + 1), f(2))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"3");
}

// A lambda that is returned out of the call that bound its free variable is
// called after that variable is gone: "Variable ... not found in scope"
#[test]
fn calling_a_closure_out_of_scope() {
    let mut model = new_empty_model();
    model._set("A1", "=LET(f, LAMBDA(x, LAMBDA(y, x + y)), g, f(1), g(2))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#NAME?");
}

// A lambda passed as an argument and called inside
#[test]
fn calling_a_lambda_parameter() {
    let mut model = new_empty_model();
    model._set("A1", "=LET(f, LAMBDA(g, g(1)), f(LAMBDA(h, h + 1)))");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"2");
}
