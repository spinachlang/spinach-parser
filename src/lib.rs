use lalrpop_util::ParseError;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

mod ast;
mod lexer;
mod spinach;

use ast::{Atom, Part, Statement, Target};

fn line_col(code: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (i, ch) in code.char_indices() {
        if i >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn format_error(code: &str, err: ParseError<usize, lexer::Tok<'_>, &'static str>) -> String {
    match err {
        ParseError::InvalidToken { location } => {
            let (line, col) = line_col(code, location);
            let ch = code[location..].chars().next().unwrap_or(' ');
            format!("line {line}, col {col}: invalid character '{ch}'")
        }
        ParseError::UnrecognizedEof { location, .. } => {
            let (line, col) = line_col(code, location);
            format!("line {line}, col {col}: unexpected end of input")
        }
        ParseError::UnrecognizedToken { token, .. } => {
            let (line, col) = line_col(code, token.0);
            format!("line {line}, col {col}: unexpected token '{}'", token.1)
        }
        ParseError::User { error } => error.to_string(),
        other => format!("{other:?}"),
    }
}

fn expect_q(name: &str) -> Result<(), String> {
    if name == "q" {
        Ok(())
    } else {
        Err(format!("expected 'q' before a qubit index, got '{name}'"))
    }
}

fn convert_atom(atom: &mut Atom) -> Result<(), String> {
    if let Atom::QubitRef(name, num) = atom {
        expect_q(name)?;
        *atom = Atom::Num(*num);
    }
    Ok(())
}

fn convert_target(target: &mut Target) -> Result<(), String> {
    match target {
        Target::QubitRef(name, num) => {
            expect_q(name)?;
            *target = Target::Num(*num);
        }
        Target::List(items) => {
            for item in items.iter_mut() {
                convert_atom(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn convert_parts(parts: &mut [Part]) -> Result<(), String> {
    for part in parts.iter_mut() {
        if let Part::Gate { args, .. } = part {
            for arg in args.iter_mut() {
                convert_atom(arg)?;
            }
        }
    }
    Ok(())
}

fn validate(statements: &mut [Statement]) -> Result<(), String> {
    for stmt in statements.iter_mut() {
        match stmt {
            Statement::QubitDecl { index, .. } | Statement::BitDecl { index, .. } => {
                index.as_index("declaration index")?;
            }
            Statement::ListDecl { items, .. } => {
                for item in items.iter_mut() {
                    convert_atom(item)?;
                }
            }
            Statement::InstructionDecl { pipeline, .. } => convert_parts(pipeline)?,
            Statement::Action {
                target,
                count,
                pipeline,
            } => {
                convert_target(target)?;
                if let Some(c) = count {
                    c.as_index("repeat count")?;
                }
                convert_parts(pipeline)?;
            }
            Statement::Conditional {
                target,
                if_pipeline,
                else_pipeline,
                ..
            } => {
                convert_target(target)?;
                convert_parts(if_pipeline)?;
                if let Some(else_parts) = else_pipeline {
                    convert_parts(else_parts)?;
                }
            }
        }
    }
    Ok(())
}

#[pyfunction]
fn parse(code: &str) -> PyResult<String> {
    let tokens = lexer::tokenize(code).map_err(PyValueError::new_err)?;
    let tokens: Vec<Result<(usize, lexer::Tok<'_>, usize), &'static str>> =
        tokens.into_iter().map(Ok).collect();
    match spinach::StartParser::new().parse(tokens) {
        Ok(mut statements) => {
            if let Err(msg) = validate(&mut statements) {
                return Err(PyValueError::new_err(msg));
            }
            serde_json::to_string(&statements)
                .map_err(|e| PyValueError::new_err(format!("serialization error: {e}")))
        }
        Err(e) => Err(PyValueError::new_err(format_error(code, e))),
    }
}

#[pymodule]
fn spinach_parser(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(parse, m)?)?;
    Ok(())
}
