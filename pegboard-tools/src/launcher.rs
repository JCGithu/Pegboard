use crate::report;
use crate::tools::{
    audioextract, clipcut, clipshow, clipsort, defolder, flac2mp3, pic2png, picsort, quickgif,
    quickhevc, redact, songsort, unbox,
};
use crate::utils::command_available;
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
        summary: "Encode MP4 to HEVC, skipping existing H.265 and keeping metadata",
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
        Some("-d" | "-deps" | "--deps" | "-dependencies" | "--dependencies") => {
            print_dependencies()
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
    let _ = writeln!(
        out,
        "  pegboard -d              Show external commands and where they are used"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "Tools:");
    for tool in TOOLS {
        let _ = writeln!(out, "  {:<13} {}", tool.name, tool.summary);
    }
}

struct ExternalDep {
    /// Commands that satisfy this dependency. One match is enough.
    commands: &'static [&'static str],
    /// Shown when more than one command can satisfy it.
    label: &'static str,
    tools: &'static [(&'static str, bool)],
}

const EXTERNAL_DEPS: &[ExternalDep] = &[
    ExternalDep {
        commands: &["ffmpeg"],
        label: "ffmpeg",
        tools: &[
            ("audioextract", true),
            ("clipcut", true),
            ("clipshow", true),
            ("flac2mp3", true),
            ("quickgif", true),
            ("quickhevc", true),
            ("songsort", true),
        ],
    },
    ExternalDep {
        commands: &["ffprobe"],
        label: "ffprobe",
        tools: &[
            ("audioextract", true),
            ("clipshow", true),
            ("clipsort", true),
            ("quickhevc", true),
            ("songsort", true),
        ],
    },
    ExternalDep {
        commands: &["ffplay"],
        label: "ffplay",
        tools: &[("clipcut", true), ("quickgif", false)],
    },
    ExternalDep {
        commands: &["gifski"],
        label: "gifski",
        tools: &[("quickgif", true)],
    },
    ExternalDep {
        commands: &["7z"],
        label: "7z",
        tools: &[("unbox", true)],
    },
    ExternalDep {
        commands: &["magick", "convert"],
        label: "magick or convert",
        tools: &[("clipshow", true), ("pic2png", true)],
    },
];

struct DepStatus {
    label: &'static str,
    installed: bool,
    /// True when every tool that calls it can run without it.
    optional: bool,
    tools: Vec<(&'static str, bool)>,
}

fn dependency_status(installed: impl Fn(&str) -> bool) -> Vec<DepStatus> {
    EXTERNAL_DEPS
        .iter()
        .map(|dep| DepStatus {
            label: dep.label,
            installed: dep.commands.iter().any(|command| installed(command)),
            optional: dep.tools.iter().all(|(_, required)| !required),
            tools: dep.tools.to_vec(),
        })
        .collect()
}

fn print_dependencies() -> io::Result<()> {
    let status = dependency_status(command_available);
    let mut out = io::stdout();
    let missing: Vec<&DepStatus> = status.iter().filter(|dep| !dep.installed).collect();
    let installed: Vec<&DepStatus> = status.iter().filter(|dep| dep.installed).collect();
    write_dep_group(&mut out, "Missing", &missing)?;
    write_dep_group(&mut out, "Installed", &installed)?;
    out.flush()?;
    if missing.is_empty() {
        report::success("Every external command is installed.");
    } else {
        report::warn("Some external commands are not installed.");
    }
    if missing.iter().any(|dep| !dep.optional) {
        std::process::exit(1);
    }
    Ok(())
}

fn write_dep_group(out: &mut impl Write, title: &str, deps: &[&DepStatus]) -> io::Result<()> {
    if deps.is_empty() {
        return Ok(());
    }
    writeln!(out, "{title}")?;
    for dep in deps {
        let note = if dep.optional { " (optional)" } else { "" };
        writeln!(out, "  {}{note}", dep.label)?;
        let uses = dep
            .tools
            .iter()
            .map(|(tool, required)| {
                if *required {
                    (*tool).to_string()
                } else {
                    format!("{tool} (optional)")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "    {uses}")?;
    }
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn present<'a>(commands: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |command| commands.iter().any(|name| *name == command)
    }

    #[test]
    fn missing_commands_name_the_tools_that_call_them() {
        let status = dependency_status(present(&["ffmpeg", "ffprobe", "ffplay"]));
        let gifski = status.iter().find(|dep| dep.label == "gifski").unwrap();
        assert!(!gifski.installed);
        assert!(!gifski.optional);
        assert_eq!(gifski.tools, vec![("quickgif", true)]);

        let ffplay = status.iter().find(|dep| dep.label == "ffplay").unwrap();
        assert!(ffplay.installed);
        assert!(!ffplay.optional);
        assert!(ffplay.tools.contains(&("quickgif", false)));
    }

    #[test]
    fn either_imagemagick_command_counts_as_installed() {
        let with_magick = dependency_status(present(&["magick"]));
        let imagemagick = with_magick
            .iter()
            .find(|dep| dep.label == "magick or convert")
            .unwrap();
        assert!(imagemagick.installed);
        assert!(imagemagick
            .tools
            .iter()
            .any(|(tool, _)| *tool == "clipshow"));
        assert!(imagemagick.tools.iter().any(|(tool, _)| *tool == "pic2png"));

        let with_neither = dependency_status(present(&[]));
        assert!(
            !with_neither
                .iter()
                .find(|dep| dep.label == "magick or convert")
                .unwrap()
                .installed
        );
    }
}
