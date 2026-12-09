//! Host functions: functions in formulas that are supplied by the program that
//! embeds the engine.
//!
//! A formula such as `=VatFor(C2)` calls a function that is not a built-in
//! function and not a named function of the workbook. If the embedding program
//! has set a handler with [`Model::set_host_function_handler`], the engine
//! evaluates the arguments of the call, hands them to the handler and uses
//! what it returns as the value of the call. Without a handler, or if the
//! handler does not know the name, the result is `#NAME?` as always.
//!
//! The handler is runtime state of the model: it is not part of the workbook
//! and it is never saved.

use crate::calc_result::CalcResult;
use crate::expressions::parser::{ArrayNode, Node};
use crate::expressions::token::Error;
use crate::expressions::types::CellReferenceIndex;
use crate::model::Model;

/// A value that crosses the boundary between the engine and the host.
#[derive(Debug, Clone, PartialEq)]
pub enum HostValue {
    /// An empty cell or an omitted argument
    Empty,
    Number(f64),
    String(String),
    Boolean(bool),
    Error(Error),
}

/// An argument of a host function call, as the engine has evaluated it.
#[derive(Debug, Clone, PartialEq)]
pub enum HostArgument {
    /// A single value: a constant, the result of a formula, or a reference to
    /// one cell (`A1`).
    Scalar(HostValue),
    /// A range or an array, as rows of columns. A range of one cell (`A1:A1`)
    /// is still a matrix.
    Matrix(Vec<Vec<HostValue>>),
}

/// What the host answers to a call: `None` if it does not know the name, in
/// which case the result is `#NAME?`; `Some(Err(message))` is a `#VALUE!` error
/// carrying the message; `Some(Ok(value))` is the value of the call.
pub type HostFunctionResult = Option<Result<HostValue, String>>;

/// The handler of the calls to host functions. It receives the name of the
/// function as written in the formula and its evaluated arguments.
pub type HostFunctionHandler =
    Box<dyn FnMut(&str, &[HostArgument]) -> HostFunctionResult + Send + Sync>;

impl From<ArrayNode> for HostValue {
    fn from(node: ArrayNode) -> Self {
        match node {
            ArrayNode::Boolean(b) => HostValue::Boolean(b),
            ArrayNode::Number(n) => HostValue::Number(n),
            ArrayNode::String(s) => HostValue::String(s),
            ArrayNode::Error(e) => HostValue::Error(e),
            ArrayNode::Empty => HostValue::Empty,
        }
    }
}

impl<'a> Model<'a> {
    /// Sets the handler of the calls to host functions, or removes it with
    /// `None`.
    ///
    /// A call to a name that is not a built-in function, not bound by `LET` or
    /// `LAMBDA` and not a named function of the workbook is passed to the
    /// handler together with its arguments, which the engine has evaluated:
    ///
    /// * a reference to one cell, a number, a text, a logical value or the
    ///   result of a formula is a [`HostArgument::Scalar`]; an omitted
    ///   argument is `Empty`.
    /// * a range or an array is a [`HostArgument::Matrix`]. The cells of a
    ///   range are read like a built-in function reads them: a formula in it
    ///   is evaluated first. A range of whole rows or columns, such as `A:A`,
    ///   only covers the used area of the sheet.
    /// * an error in an argument is not an error of the call: it is passed on
    ///   as [`HostValue::Error`] and the handler decides.
    /// * a `LAMBDA` as an argument is a `#VALUE!` error and the handler is not
    ///   called.
    ///
    /// The name is the one in the parsed formula, and its letter case is not
    /// reliable: the parser keeps the case as typed, but the workbook stores
    /// the name in lowercase and formulas that differ only in the case of the
    /// name share one parsed formula. So `=VatFor(1)` calls the handler with
    /// `VatFor`, but also `=VATFOR(1)` does if it was entered second, and
    /// after loading a workbook the name is `vatfor`. Compare the names
    /// without regard to case.
    ///
    /// The handler is called once per evaluation of the cell, but the engine
    /// may evaluate a cell more than once in an [`Model::evaluate`]: when it
    /// starts the evaluation again because of a dynamic array, or when it
    /// unwinds and replays a very deep chain of formulas. The handler must be
    /// free of side effects, and give the same result for the same arguments.
    /// It cannot reach the model, so it cannot change the workbook.
    ///
    /// The handler is not saved with the workbook and is not part of what is
    /// cloned or serialized; set it again after loading.
    pub fn set_host_function_handler(&mut self, handler: Option<HostFunctionHandler>) {
        self.host_function_handler = handler;
    }

    /// The value of a call to `name` that no built-in function, variable or
    /// named function answers to: the host's, or `#NAME?`.
    pub(crate) fn evaluate_host_function(
        &mut self,
        name: &str,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let unknown =
            || CalcResult::new_error(Error::NAME, cell, format!("Invalid function: {name}"));
        if self.host_function_handler.is_none() {
            return unknown();
        }
        let mut host_args = Vec::with_capacity(args.len());
        for arg in args {
            match self.host_argument(arg, cell) {
                Ok(host_arg) => host_args.push(host_arg),
                Err(error) => return error,
            }
        }
        if self.evaluation.restart.is_some() || self.evaluation.unwinding {
            // The pass is being abandoned or unwound: the arguments read above
            // are not values and nothing computed now is kept.
            return CalcResult::EmptyCell;
        }
        // The handler is out of its slot during the call, so that the model is
        // free; it goes back also if the result is an error.
        let Some(mut handler) = self.host_function_handler.take() else {
            return unknown();
        };
        let answer = handler(name, &host_args);
        self.host_function_handler = Some(handler);
        match answer {
            None => unknown(),
            Some(Err(message)) => CalcResult::new_error(Error::VALUE, cell, message),
            Some(Ok(value)) => match value {
                HostValue::Empty => CalcResult::EmptyCell,
                HostValue::Number(n) => CalcResult::Number(n),
                HostValue::String(s) => CalcResult::String(s),
                HostValue::Boolean(b) => CalcResult::Boolean(b),
                HostValue::Error(error) => CalcResult::new_error(
                    error,
                    cell,
                    format!("Error returned by host function {name}"),
                ),
            },
        }
    }

    /// Evaluates an argument of a host function call. The `Err` is the result
    /// of the call.
    fn host_argument(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<HostArgument, CalcResult> {
        let scalar = |value| Ok(HostArgument::Scalar(value));
        match self.evaluate_node_in_context(node, cell) {
            CalcResult::Number(n) => scalar(HostValue::Number(n)),
            CalcResult::String(s) => scalar(HostValue::String(s)),
            CalcResult::Boolean(b) => scalar(HostValue::Boolean(b)),
            CalcResult::Error { error, .. } => scalar(HostValue::Error(error)),
            CalcResult::EmptyCell | CalcResult::EmptyArg => scalar(HostValue::Empty),
            CalcResult::Array(array) => Ok(HostArgument::Matrix(to_matrix(array))),
            CalcResult::Range { left, right } => {
                if left.sheet != right.sheet {
                    return Err(CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "Ranges are in different sheets".to_string(),
                    ));
                }
                let (row2, column2) = self
                    .clip_to_used_area(left.sheet, left.row, left.column, right.row, right.column)
                    .map_err(|message| CalcResult::new_error(Error::ERROR, cell, message))?;
                let right = CellReferenceIndex {
                    sheet: right.sheet,
                    row: row2,
                    column: column2,
                };
                Ok(HostArgument::Matrix(to_matrix(
                    self.evaluate_range(left, right),
                )))
            }
            CalcResult::Lambda(_) => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "LAMBDA cannot be an argument of a host function".to_string(),
            )),
        }
    }
}

fn to_matrix(array: Vec<Vec<ArrayNode>>) -> Vec<Vec<HostValue>> {
    array
        .into_iter()
        .map(|row| row.into_iter().map(HostValue::from).collect())
        .collect()
}
