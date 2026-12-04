//! The sculpta script language: lexer, parser, interpreter and built-in functions.

pub mod builtins;
pub mod interp;
pub mod lexer;
pub mod parser;
pub mod templates;

/// Parse and run a script, returning the program (parts, bones, poses, settings).
pub fn run(src: &str) -> Result<interp::Program, String> {
    let toks = lexer::lex(src)?;
    let stmts = parser::Parser::new(toks).program()?;
    let mut it = interp::Interp::new();
    it.run(&stmts)?;
    Ok(it.prog)
}
