use crate::report;
use clipboard_rs::{Clipboard, ClipboardContext};
use inquire::Text;
use std::io::{self, IsTerminal};

fn vec_string_to_underline(mut string: Vec<String>) -> String {
    for word in string.iter_mut() {
        let word_len = word.len();
        *word = "_".repeat(word_len);
    }
    string.join(" ")
}

pub fn run() -> io::Result<()> {
    let mut args = crate::utils::cli_args("redact");
    if args.is_empty() {
        if !io::stdin().is_terminal() {
            report::error("No strings provided");
            std::process::exit(1);
        }
        args = prompt_args()?;
        if args.is_empty() {
            return Ok(());
        }
    }

    let clipboard = ClipboardContext::new().unwrap();

    let mut content_flagged = false;
    let mut iter = args.iter();

    let mut redactable: Vec<String> = Vec::new();
    let mut target: Vec<String> = Vec::new();

    while let Some(arg) = iter.next() {
        if content_flagged {
            redactable.push(arg.clone());
        } else if arg == "--content" || arg == "-c" {
            content_flagged = true;
        } else {
            target.push(arg.clone());
        }
    }

    let output = if content_flagged {
        let redactable_str = redactable.join(" ");
        let redactable_underline = vec_string_to_underline(redactable);
        target
            .join(" ")
            .replace(&redactable_str, &redactable_underline)
    } else {
        vec_string_to_underline(target)
    };

    clipboard
        .set_text(output.clone())
        .expect("Failed to copy to clipboard");
    report::info(&format!("{} copied to clipboard", output));

    Ok(())
}

fn prompt_args() -> io::Result<Vec<String>> {
    let text = match Text::new("Text to redact").prompt() {
        Ok(text) => text,
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => return Ok(Vec::new()),
        Err(err) => return Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    };
    if text.trim().is_empty() {
        report::error("No strings provided");
        std::process::exit(1);
    }

    let part = match Text::new("Only redact this part (leave empty to blank every word)").prompt() {
        Ok(part) => part,
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => return Ok(Vec::new()),
        Err(err) => return Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    };

    if part.trim().is_empty() {
        return Ok(text.split_whitespace().map(str::to_string).collect());
    }

    let mut args = vec![text];
    args.push("--content".to_string());
    args.extend(part.split_whitespace().map(str::to_string));
    Ok(args)
}
