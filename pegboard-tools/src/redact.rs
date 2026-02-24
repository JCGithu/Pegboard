use clipboard_rs::{Clipboard, ClipboardContext};
use pegboard_tools::report;
use std::env;
use std::io;

fn vec_string_to_underline(mut string: Vec<String>) -> String {
    for word in string.iter_mut() {
        let word_len = word.len();
        *word = "_".repeat(word_len);
    }
    string.join(" ")
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        report::error("No strings provided");
        std::process::exit(1);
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
