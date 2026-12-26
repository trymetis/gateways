use std::io::{IsTerminal, Write};

use crate::args::GlobalArgs;
use crate::error::CliError;

fn answered(question: &str) -> bool {
    let mut answer = String::new();
    let read = write!(std::io::stderr(), "{question} [y/N] ")
        .and_then(|()| std::io::stderr().flush())
        .and_then(|()| std::io::stdin().read_line(&mut answer));
    read.is_ok() && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

pub fn confirm(question: &str, global: &GlobalArgs) -> Result<(), CliError> {
    if global.yes {
        return Ok(());
    }
    let asked = !global.json && std::io::stdin().is_terminal();
    if asked && answered(question) {
        Ok(())
    } else {
        Err(CliError::Unconfirmed(question.to_owned()))
    }
}
