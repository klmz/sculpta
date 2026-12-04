//! sculpta-mcp: stdio MCP server for the sculpta sculpting engine.
//!
//! Register with Claude Code: `claude mcp add sculpta -- sculpta-mcp`

use std::io::{BufRead, Write};

fn main() {
    if let Some(a) = std::env::args().nth(1) {
        match a.as_str() {
            "--version" | "-V" => println!("sculpta-mcp {}", env!("CARGO_PKG_VERSION")),
            _ => eprintln!("sculpta-mcp speaks MCP (JSON-RPC 2.0, one message per line) on stdin/stdout; it takes no arguments.\nRegister it with: claude mcp add sculpta -- sculpta-mcp"),
        }
        return;
    }
    let mut server = sculpta_mcp::Server::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(resp) = server.handle_line(&line) {
            if writeln!(stdout, "{resp}").and_then(|_| stdout.flush()).is_err() {
                break;
            }
        }
    }
}
