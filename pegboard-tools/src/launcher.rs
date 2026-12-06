use crate::report;
use crate::tools::{
    audioextract, clipcut, clipshow, clipsort, defolder, flac2mp3, pic2png, picsort, quickgif,
    quickhevc, redact, songsort, unbox,
};
use inquire::Select;
use std::io::{self, Write};

struct Tool {
    name: &'static str,
    summary: &'static str,
    run: fn() -> io::Result<()>,
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "audioextract",
        summary: "Extract each audio stream to a WAV",
        run: audioextract::run,
    },
    Tool {
        name: "clipcut",
        summary: "Cut a clip after previewing a proxy",
        run: clipcut::run,
    },
    Tool {
        name: "clipshow",
        summary: "Build a slideshow from images and video clips",
        run: clipshow::run,
    },
    Tool {
        name: "clipsort",
        summary: "Sort video clips by date, resolution, and duration",
        run: clipsort::run,
    },
    Tool {
        name: "defolder",
        summary: "Move nested files up and clear empty folders",
        run: defolder::run,
    },
    Tool {
        name: "flac2mp3",
        summary: "Convert FLAC and WAV files to MP3",
        run: flac2mp3::run,
    },
    Tool {
        name: "pic2png",
        summary: "Convert images to PNG",
        run: pic2png::run,
    },
    Tool {
        name: "picsort",
        summary: "Sort photos by date and location",
        run: picsort::run,
    },
    Tool {
        name: "quickgif",
        summary: "Convert a video to a GIF",
        run: quickgif::run,
    },
    Tool {
        name: "quickhevc",
        summary: "Encode MP4 to HEVC and remux it to MP4",
        run: quickhevc::run,
    },
    Tool {
        name: "redact",
        summary: "Blank out words and copy the result to the clipboard",
        run: redact::run,
    },
    Tool {
        name: "songsort",
        summary: "Sort music by artist and album",
        run: songsort::run,
    },
    Tool {
        name: "unbox",
        summary: "Extract RAR, ZIP, and 7Z archives",
        run: unbox::run,
    },
];

pub fn run() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => interactive(),
        Some("help" | "--help" | "-h") => {
            print_help(&mut io::stdout());
            Ok(())
        }
        Some(name) => match tool_by_name(name) {
            Some(tool) => (tool.run)(),
            None => {
                let mut err = io::stderr();
                report::error(&format!("No tool named '{name}'."));
                let _ = writeln!(err);
                print_help(&mut err);
                std::process::exit(1);
            }
        },
    }
}

fn interactive() -> io::Result<()> {
    let labels: Vec<String> = TOOLS
        .iter()
        .map(|tool| format!("{:<13} {}", tool.name, tool.summary))
        .collect();

    match Select::new("What would you like to use?", labels).prompt() {
        Ok(label) => {
            let name = label.split_whitespace().next().unwrap_or("");
            match tool_by_name(name) {
                Some(tool) => (tool.run)(),
                None => Ok(()),
            }
        }
        Err(inquire::error::InquireError::OperationCanceled)
        | Err(inquire::error::InquireError::OperationInterrupted) => Ok(()),
        Err(err) => Err(io::Error::new(io::ErrorKind::Other, err.to_string())),
    }
}

fn tool_by_name(name: &str) -> Option<&'static Tool> {
    TOOLS
        .iter()
        .find(|tool| tool.name.eq_ignore_ascii_case(name))
}

fn print_help(out: &mut impl Write) {
    let _ = writeln!(out, "Pegboard runs one of the tools below.");
    let _ = writeln!(out);
    let _ = writeln!(out, "Usage:");
    let _ = writeln!(out, "  pegboard                 Choose a tool");
    let _ = writeln!(out, "  pegboard <tool> [args]   Run that tool");
    let _ = writeln!(out, "  pegboard help            Show this message");
    let _ = writeln!(out);
    let _ = writeln!(out, "Tools:");
    for tool in TOOLS {
        let _ = writeln!(out, "  {:<13} {}", tool.name, tool.summary);
    }
}
