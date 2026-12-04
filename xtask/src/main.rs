//! Repository quality gate: `cargo xtask <command>`.
//!
//! Every check inspects tracked workspace files and cargo metadata and reports
//! violations without modifying the tree.

mod check;
mod commits;
mod lexer;
mod process;
mod report;
mod workspace;

use std::process::ExitCode;

/// Command-level error rendered as `error: <message>` on stderr.
pub(crate) type Outcome<T = ()> = Result<T, String>;

const USAGE: &str = "\
cargo xtask check
cargo xtask commits <revision-range>
cargo xtask commits --message-file <path>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome: Outcome<Vec<String>> = match args.as_slice() {
        [one] if one == "check" => check::run().map(|violations| {
            violations
                .iter()
                .map(check::Violation::render)
                .collect::<Vec<String>>()
        }),
        [one, range] if one == "commits" => commits::in_range(range),
        [one, flag, path] if one == "commits" && flag == "--message-file" => {
            commits::message_file(path)
        }
        _ => {
            for line in USAGE.lines() {
                report::line(line);
            }
            return ExitCode::from(2);
        }
    };
    match outcome {
        Err(message) => {
            report::line(&format!("error: {message}"));
            ExitCode::FAILURE
        }
        Ok(problems) => {
            for problem in &problems {
                report::line(problem);
            }
            if problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
