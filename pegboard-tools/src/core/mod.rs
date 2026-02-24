//! Library modules for pegboard-tools (folder named `core` to avoid conflict with crate root `lib.rs`).
//! All shared code lives under the `lib_`-prefixed modules.

pub mod lib_report;
pub mod lib_utils;
#[allow(non_snake_case)] // lib_patternMatch per project convention
pub mod lib_patternMatch;
