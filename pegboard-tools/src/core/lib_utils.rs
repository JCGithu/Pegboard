#![allow(dead_code)]

use crate::report;
use std::collections::HashMap;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use which::which;

// Re-export pattern types so existing `pegboard_tools::utils::{detect_pattern, PatternToken}` still works.
pub use super::lib_patternMatch::{detect_pattern, PatternToken};

/// Arguments meant for one tool.
///
/// `songsort --dry` returns `["--dry"]`.
/// `pegboard songsort --dry` returns the same list, with the tool name removed.
pub fn cli_args(tool: &str) -> Vec<String> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let launched_by_pegboard = env::args().next().is_some_and(|exe| {
        Path::new(&exe)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("pegboard"))
    });

    if launched_by_pegboard
        && args
            .first()
            .is_some_and(|arg| arg.eq_ignore_ascii_case(tool))
    {
        args.remove(0);
    }
    args
}

pub fn user_prompt(prompt: &str) -> bool {
    print!("{} [y/N] :", prompt);
    io::stdout().flush().unwrap();
    let mut input = String::new();
    io::stdin().read_line(&mut input).unwrap();
    matches!(input.trim().to_lowercase().as_str(), "y" | "yes")
}

#[derive(Clone, Debug)]
pub struct FlagSpec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub expects_value: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FlagResult {
    pub is_set: bool,
    pub value: Option<String>,
}

pub const PEGBOARD_FLAGS: &[FlagSpec] = &[
    FlagSpec {
        name: "logging",
        aliases: &["-l", "--logging"],
        expects_value: false,
    },
    FlagSpec {
        name: "dry",
        aliases: &["-d", "--dry"],
        expects_value: false,
    },
    FlagSpec {
        name: "profile",
        aliases: &["-p", "--profile"],
        expects_value: false,
    },
];

pub fn parse_args(
    args: &[String],
    specs: &[FlagSpec],
) -> io::Result<(PathBuf, HashMap<String, FlagResult>)> {
    let mut flag_lookup: HashMap<&str, &FlagSpec> = HashMap::new();
    let mut parsed_flags: HashMap<String, FlagResult> = HashMap::new();

    for spec in specs {
        for &alias in spec.aliases {
            flag_lookup.insert(alias, spec);
        }
        parsed_flags.insert(
            spec.name.to_string(),
            FlagResult {
                is_set: false,
                value: None,
            },
        );
    }

    let mut positional: Vec<String> = Vec::new();
    let mut iter = args.iter().peekable();

    while let Some(arg) = iter.next() {
        if let Some(spec) = flag_lookup.get(arg.as_str()) {
            let entry = parsed_flags
                .get_mut(spec.name)
                .expect("Flag entry must exist for spec");

            if spec.expects_value {
                let value = iter.next().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("Flag '{}' ({}) expects a value", arg, spec.name),
                    )
                })?;

                if value.starts_with('-') {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "Flag '{}' ({}) expects a value, received '{}'",
                            arg, spec.name, value
                        ),
                    ));
                }

                entry.is_set = true;
                entry.value = Some(value.clone());
            } else {
                entry.is_set = true;
            }
        } else if arg.starts_with('-') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unknown flag '{}'", arg),
            ));
        } else {
            positional.push(arg.clone());
        }
    }

    if positional.len() > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Only one target directory is supported, received: {}",
                positional.join(", ")
            ),
        ));
    }

    let target_directory = if let Some(path_str) = positional.pop() {
        let path = PathBuf::from(&path_str);
        if !path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Path '{}' does not exist", path.display()),
            ));
        }
        path
    } else {
        env::current_dir()?
    };

    Ok((target_directory, parsed_flags))
}

fn command_on_path(command: &str) -> bool {
    which(command).is_ok()
}

/// Check a single command on PATH without printing.
pub fn command_available(command: &str) -> bool {
    command_on_path(command)
}

/// Format a byte count as a human-readable size (B, KB, MB, GB, TB).
pub fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

    let unit = (bytes.max(1).ilog2() / 10).min(4) as usize;
    if unit == 0 {
        return format!("{bytes} {}", UNITS[0]);
    }

    let size = bytes as f64 / (1u64 << (unit * 10)) as f64;
    let prec = usize::from(size < 10.0) + usize::from(size < 100.0);
    format!("{size:.prec$} {}", UNITS[unit])
}

/// Read a file and return its size in human-readable form.
pub fn file_size(path: &Path) -> io::Result<String> {
    Ok(format_file_size(fs::metadata(path)?.len()))
}

pub fn confirm_file_exists(src: &Path, dst: &Path) -> io::Result<bool> {
    if src == dst {
        return Ok(true);
    }
    if !src.exists() {
        return Ok(true);
    }
    if !dst.exists() {
        return Ok(false);
    }
    match (fs::canonicalize(src), fs::canonicalize(dst)) {
        (Ok(a), Ok(b)) => Ok(a == b),
        _ => Ok(false),
    }
}

pub fn remove_empty_folders(dir: &Path, base_dir: &Path) -> io::Result<()> {
    // Process children first
    if let Ok(entries) = fs::read_dir(dir) {
        let subdirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();

        for subdir in subdirs {
            remove_empty_folders(&subdir, base_dir)?;
        }
    }

    if dir != base_dir && fs::remove_dir(dir).is_ok() {
        report::deleted_empty_folder(dir);
    }

    Ok(())
}

/// Result of checking whether commands are available on PATH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DependencyKind {
    Required,
    Optional,
}

/// Result of checking whether commands are available on PATH.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DependencyCheck {
    commands: Vec<(String, bool, DependencyKind)>,
}

impl DependencyCheck {
    pub fn is_available(&self, command: &str) -> bool {
        self.commands
            .iter()
            .find(|(name, _, _)| name == command)
            .map(|(_, ok, _)| *ok)
            .unwrap_or(false)
    }

    /// All required commands are available.
    pub fn ready(&self) -> bool {
        self.commands
            .iter()
            .all(|(_, ok, kind)| *kind == DependencyKind::Optional || *ok)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, bool)> {
        self.commands
            .iter()
            .map(|(name, ok, _)| (name.as_str(), *ok))
    }
}

fn build_dependency_check(required: &[&str], optional: Option<&[&str]>) -> DependencyCheck {
    let optional = optional.unwrap_or(&[]);
    let mut commands = Vec::new();
    let mut seen = HashSet::new();

    for &cmd in required {
        if seen.insert(cmd.to_string()) {
            commands.push((
                cmd.to_string(),
                command_on_path(cmd),
                DependencyKind::Required,
            ));
        }
    }
    for &cmd in optional {
        if seen.insert(cmd.to_string()) {
            commands.push((
                cmd.to_string(),
                command_on_path(cmd),
                DependencyKind::Optional,
            ));
        }
    }

    DependencyCheck { commands }
}

fn report_dependencies(check: &DependencyCheck, include_available: bool) {
    for (cmd, ok, kind) in &check.commands {
        match (*ok, *kind) {
            (true, _) if include_available => report::info_indent(&format!("{cmd}: OK")),
            (true, _) => {}
            (false, DependencyKind::Required) => {
                report::error_action(cmd, "not found in PATH");
            }
            (false, DependencyKind::Optional) => {
                report::warn(&format!("{cmd}: not found in PATH"));
            }
        }
    }
}

const MISSING_REQUIRED: &str = "Missing required dependencies";

/// Check required and optional commands on PATH.
/// Missing required commands are reported as errors; missing optional commands as warnings.
pub fn check_dependencies(
    required: &[&str],
    optional: Option<&[&str]>,
) -> io::Result<DependencyCheck> {
    let check = build_dependency_check(required, optional);
    report_dependencies(&check, false);
    if check.ready() {
        Ok(check)
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, MISSING_REQUIRED))
    }
}
