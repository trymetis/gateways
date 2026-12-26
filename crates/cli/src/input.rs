use std::io::{IsTerminal, Write};

use crate::args::GlobalArgs;
use crate::error::CliError;

pub fn confirm(question: &str, global: &GlobalArgs) -> Result<(), CliError> {
    if global.yes {
        return Ok(());
    }
    if global.json || !std::io::stdin().is_terminal() {
        return Err(CliError::Unconfirmed);
    }
    let mut answer = String::new();
    let read = write!(std::io::stderr(), "{question} [y/N] ")
        .and_then(|()| std::io::stderr().flush())
        .and_then(|()| std::io::stdin().read_line(&mut answer));
    match (read, answer.trim().to_ascii_lowercase().as_str()) {
        (Ok(_), "y" | "yes") => Ok(()),
        _ => Err(CliError::Unconfirmed),
    }
}
