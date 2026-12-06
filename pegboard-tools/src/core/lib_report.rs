//! Consistent CLI styling for pegboard tools.

#[cfg(feature = "report")]
use colored::Colorize;
use std::path::Path;

// Info & Progress

pub fn scanning(path: &Path) {
    println!("Scanning: {}", path.display());
}

pub fn found_count(label: &str, n: usize) {
    let s = if n == 1 { "" } else { "s" };
    println!("Found {} {}{}.", n, label, s);
}

pub fn progress(current: usize, total: usize) {
    let pct = if total > 0 {
        (current as f64 * 100.0) / total as f64
    } else {
        0.0
    };
    println!("  Processed {} / {} files ({:.1}%)", current, total, pct);
}

pub fn title(text: &str) {
    #[cfg(feature = "report")]
    println!("{}", text.cyan());
    #[cfg(not(feature = "report"))]
    println!("{}", text);
}

pub fn info(msg: &str) {
    println!("{}", msg);
}

pub fn info_indent(msg: &str) {
    println!("  {}", msg);
}

// Results

pub fn moved(path: &Path) {
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string());
    println!("→ Moved: {}", label);
}

fn action_done(label: &str, detail: &str) {
    #[cfg(feature = "report")]
    println!("{}: {}", label, detail.green());
    #[cfg(not(feature = "report"))]
    println!("{}: {}", label, detail);
}

pub fn converted(detail: &str) {
    action_done("Converted", detail);
}

pub fn extracted(detail: &str) {
    action_done("Extracted", detail);
}

pub fn created(path: &Path) {
    #[cfg(feature = "report")]
    println!("Created: {}", path.display().to_string().green());
    #[cfg(not(feature = "report"))]
    println!("Created: {}", path.display());
}

pub fn deleted(path: &Path) {
    println!("Deleted: {}", path.display());
}

pub fn deleted_empty_folder(path: &Path) {
    println!("🗑 Deleted empty folder: {}", path.display());
}

pub fn ok() {
    #[cfg(feature = "report")]
    println!("{}", "OK".green());
    #[cfg(not(feature = "report"))]
    println!("OK");
}

pub fn failed() {
    #[cfg(feature = "report")]
    println!("{}", "FAILED".red());
    #[cfg(not(feature = "report"))]
    println!("FAILED");
}

pub fn success(msg: &str) {
    #[cfg(feature = "report")]
    println!("✓ {}", msg.green());
    #[cfg(not(feature = "report"))]
    println!("✓ {}", msg);
}

// Errors & Warnings

pub fn skipped(detail: &str) {
    #[cfg(feature = "report")]
    println!("{}", detail.yellow());
    #[cfg(not(feature = "report"))]
    println!("{}", detail);
}

pub fn warn(msg: &str) {
    #[cfg(feature = "report")]
    eprintln!("{}", msg.yellow());
    #[cfg(not(feature = "report"))]
    eprintln!("{}", msg);
}

pub fn error(msg: &str) {
    #[cfg(feature = "report")]
    eprintln!("{}", msg.red());
    #[cfg(not(feature = "report"))]
    eprintln!("{}", msg);
}

pub fn error_action(action: &str, detail: &str) {
    #[cfg(feature = "report")]
    eprintln!("{}", format!("Failed to {}: {}", action, detail).red());
    #[cfg(not(feature = "report"))]
    eprintln!("Failed to {}: {}", action, detail);
}

pub fn error_path(action: &str, path: &Path, cause: Option<&dyn std::fmt::Display>) {
    #[cfg(feature = "report")]
    {
        eprintln!(
            "{}",
            format!("Failed to {}: {}", action, path.display()).red()
        );
        if let Some(c) = cause {
            eprintln!("  {}", c);
        }
    }
    #[cfg(not(feature = "report"))]
    {
        eprintln!("Failed to {}: {}", action, path.display());
        if let Some(c) = cause {
            eprintln!("  {}", c);
        }
    }
}

pub fn error_section_header(msg: &str) {
    #[cfg(feature = "report")]
    eprintln!("\n{}", msg.red());
    #[cfg(not(feature = "report"))]
    eprintln!("\n{}", msg);
}

// Complete

pub fn done() {
    #[cfg(feature = "report")]
    println!("\n{}", "Done.".green());
    #[cfg(not(feature = "report"))]
    println!("\nDone.");
}

pub fn done_summary(msg: &str) {
    println!("\n{}", msg);
}

pub fn done_with_summary(summary: &str) {
    println!("  {}", summary);
    done();
}
