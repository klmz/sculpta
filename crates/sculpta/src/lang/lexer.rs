//! Tokenizer for sculpta scripts. Newlines end statements except inside brackets or before a
//! line that starts with `|` (pipe continuation).

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    Newline,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

const OPS: [&str; 22] = [
    "<=", ">=", "==", "!=", "**", "(", ")", "[", "]", ",", "=", "|", "+", "-", "*", "/", "%", "^",
    "<", ">", ".", ":",
];

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    let mut line = 1;
    let mut depth: i32 = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '\n' {
            if depth == 0 && !matches!(out.last().map(|t| &t.tok), Some(Tok::Newline) | None) {
                out.push(Token {
                    tok: Tok::Newline,
                    line,
                });
            }
            line += 1;
            i += 1;
            continue;
        }
        if c == '\\' && chars.get(i + 1) == Some(&'\n') {
            i += 2;
            line += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let save = i;
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                if i < chars.len() && chars[i].is_ascii_digit() {
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = save;
                }
            }
            let s: String = chars[start..i].iter().filter(|c| **c != '_').collect();
            let v: f64 = s
                .parse()
                .map_err(|_| format!("line {line}: bad number '{s}'"))?;
            out.push(Token {
                tok: Tok::Num(v),
                line,
            });
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Ident(chars[start..i].iter().collect()),
                line,
            });
            continue;
        }
        if c == '"' || c == '\'' {
            let q = c;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != q {
                if chars[i] == '\n' {
                    return Err(format!("line {line}: unterminated string"));
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                    s.push(match chars[i] {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                } else {
                    s.push(chars[i]);
                }
                i += 1;
            }
            if i >= chars.len() {
                return Err(format!("line {line}: unterminated string"));
            }
            i += 1;
            out.push(Token {
                tok: Tok::Str(s),
                line,
            });
            continue;
        }
        let mut matched = None;
        for op in OPS {
            let oc: Vec<char> = op.chars().collect();
            if chars[i..].starts_with(&oc) {
                matched = Some(op);
                break;
            }
        }
        let op = matched.ok_or_else(|| format!("line {line}: unexpected character '{c}'"))?;
        match op {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "|" => {
                // a pipe at the start of a line continues the previous statement
                if let Some(Tok::Newline) = out.last().map(|t| &t.tok) {
                    out.pop();
                }
            }
            _ => {}
        }
        out.push(Token {
            tok: Tok::Op(if op == "**" { "^" } else { op }),
            line,
        });
        i += op.len();
    }
    if !matches!(out.last().map(|t| &t.tok), Some(Tok::Newline) | None) {
        out.push(Token {
            tok: Tok::Newline,
            line,
        });
    }
    out.push(Token {
        tok: Tok::Eof,
        line,
    });
    Ok(out)
}
