//! Binary entry point for the NHTSA manufacturer lookup CLI.
//!
//! Parses one positional argument (the search keyword) and hands off to
//! [`project_manufacturers::run`].

use std::env;

use anyhow::Result;

#[tokio::main(flavor = "current_thread")] // one sequential GET; a worker pool is pure startup cost
async fn main() -> Result<()> {
    let Some(keyword) = env::args().nth(1) else {
        eprintln!("Usage: cargo run -- <manufacturer>");
        std::process::exit(2);
    };
    project_manufacturers::run(&keyword).await
}
