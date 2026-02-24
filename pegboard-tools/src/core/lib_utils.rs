#![allow(dead_code)]

use crate::report;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use which::which;

// Re-export pattern types so existing `pegboard_tools::utils::{detect_pattern, PatternToken}` still works.
pub use super::lib_patternMatch::{detect_pattern, PatternToken};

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

#[allow(dead_code)]
pub fn is_command_available(command: &str) -> bool {
    which(command).is_ok()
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

    if dir != base_dir {
        if fs::remove_dir(dir).is_ok() {
            report::deleted_empty_folder(dir);
        }
    }

    Ok(())
}
