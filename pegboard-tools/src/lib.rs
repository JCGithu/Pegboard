mod core;

#[cfg(feature = "pegboard")]
mod launcher;

pub mod tools;

/// Shared utilities (args, prompts, flags, folder helpers, pattern detection).
pub use core::lib_utils as utils;

/// Consistent CLI styling (errors, success, info, done) for all pegboard tools.
/// Enable the "report" feature for colored output.
pub use core::lib_report as report;

#[cfg(feature = "pegboard")]
pub use launcher::run;

#[cfg(test)]
mod tests {
    use crate::utils::{check_dependencies, command_available, format_file_size};

    #[test]
    fn test_format_file_size() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1024), "1.00 KB");
        assert_eq!(format_file_size(1536), "1.50 KB");
        assert_eq!(format_file_size(10 * 1024 * 1024), "10.0 MB");
        assert_eq!(format_file_size(5 * 1024 * 1024 * 1024), "5.00 GB");
        assert_eq!(format_file_size(2 * 1024_u64.pow(4)), "2.00 TB");
    }

    #[test]
    fn test_check_dependencies_required() {
        if command_available("gifski") {
            let deps = check_dependencies(&["gifski"], None).unwrap();
            assert!(deps.ready());
            assert!(deps.is_available("gifski"));
        } else {
            let err = check_dependencies(&["gifski"], None).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        }
    }

    #[test]
    fn test_check_dependencies_optional_does_not_fail_when_missing() {
        if command_available("gifski") {
            let deps = check_dependencies(&["gifski"], Some(&["ffplay-not-a-real-cmd"])).unwrap();
            assert!(deps.ready());
            assert!(!deps.is_available("ffplay-not-a-real-cmd"));
        }
    }
}
