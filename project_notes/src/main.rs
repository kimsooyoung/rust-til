//! Binary entry point for the notes timestamp appender.
//!
//! Parses one positional argument (the target filename) and hands off to
//! [`project_notes::append_timestamp`].

use std::env;
use std::path::{Path, PathBuf};

use anyhow::Result;

fn main() -> Result<()> {
    let mut args = env::args_os();
    let argv0 = args.next().map(PathBuf::from);
    let program = argv0
        .as_deref()
        .and_then(Path::file_name)
        .map_or_else(|| "project_notes".into(), |n| n.to_string_lossy());
    let Some(filename) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: {program} <filename>");
        std::process::exit(1);
    };
    println!("filename: {}", filename.display());
    project_notes::append_timestamp(&filename)
}
