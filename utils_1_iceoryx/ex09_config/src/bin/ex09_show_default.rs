//! Part of `ex09_config` — first of three binaries that teach how iceoryx2
//! discovers and loads its configuration file. This binary is the
//! "no-config" baseline: it does NOT supply a `Config` to the
//! `NodeBuilder`, so it triggers the exact same auto-search-then-fallback
//! path that ex01..ex08 silently relied on.
//!
//! ## What you should observe in the pane
//!
//! Running this binary from somewhere that is NOT
//! `utils_1_iceoryx/` (e.g. from the repo root, or after `cd ..`) will
//! produce one of these stderr lines from iceoryx2's internal logger
//! before our `println!` output:
//!
//! ```text
//! [W] [Config::global_config()] No config file was loaded ... default config will be used
//! ```
//!
//! That warning is iceoryx2 telling you the auto-search came up empty and
//! it fell back to the compiled-in `Config::default()`. The printed
//! `root_path` will then be `/tmp/iceoryx2/` (the default) and `prefix`
//! will be `iox2_`. Run it from `utils_1_iceoryx/` instead and the same
//! logger emits an `[I]` info line that *did* find
//! `./config/iceoryx2.toml`, and the printed values change to
//! `/tmp/iceoryx2_ex09/` + `ex09_` — i.e. the values from
//! `utils_1_iceoryx/config/iceoryx2.toml`.
//!
//! ## Discovery order (encoded in `Config::iterate_over_config_files`)
//!
//! 1. `$PWD/config/iceoryx2.toml` — project-local. This is what the
//!    `utils_1_iceoryx/config/iceoryx2.toml` file in the workspace is
//!    aiming at, and why you have to run from `utils_1_iceoryx/` for it
//!    to be picked up.
//! 2. `<user-config-dir>/iceoryx2/iceoryx2.toml` — per-user, e.g.
//!    `~/.config/iceoryx2/iceoryx2.toml` on Linux,
//!    `~/Library/Application Support/iceoryx2/iceoryx2.toml` on macOS.
//! 3. `/etc/iceoryx2/iceoryx2.toml` (or platform equivalent) — system-wide.
//!
//! The *first* file that exists wins; the rest are not consulted. If
//! none exist, iceoryx2 logs the warning above and uses compiled-in
//! defaults from `iceoryx2_pal_configuration::ICEORYX2_ROOT_PATH`.
//!
//! ## Why this matters
//!
//! Every `NodeBuilder::new().create::<ipc::Service>()` call in ex01..ex08
//! goes through `Config::global_config()` internally. They all share
//! whatever the first such call resolved to — and crucially, *once
//! initialised, the global config cannot be replaced*. That's why
//! ex09_subscriber / ex09_publisher have to either (a) rely on the
//! project-local file being present so the auto-search picks it up
//! before anything else touches `global_config()`, or (b) build a Config
//! explicitly and feed it to `NodeBuilder::config(&Config)`, which
//! sidesteps the global entirely for that Node.
//!
//! This binary does no IPC and creates no service — it just shows what
//! the auto-search produced and exits. There is no companion process and
//! no tmux pane orchestration needed.
//!
//! Run manually with:
//! ```text
//! # from utils_1_iceoryx/ — project-local file is found, no warning
//! cargo run -p ex09_config --bin ex09_show_default
//!
//! # from outside the workspace — auto-search comes up empty, warning surfaces
//! cd .. && cargo run --manifest-path utils_1_iceoryx/Cargo.toml \
//!     -p ex09_config --bin ex09_show_default
//! ```

use iceoryx2::prelude::*;

fn main() {
    shared::section("ex09 show_default (no explicit Config)");

    // No `.config(&cfg)` call here — this is the whole point. `NodeBuilder`
    // will call `Config::global_config()` internally, which (a) runs the
    // discovery order documented above on its first invocation, then (b)
    // caches the resulting `&'static Config` forever. The warning from
    // iceoryx2's logger surfaces during step (a) only.
    //
    // We use `ipc::Service` to match ex01..ex08 — the local-process
    // variant would not exercise the same SHM-path / file-prefix machinery
    // and so would not be a faithful reproduction of the warning behaviour.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex09 show_default: create node");

    // `node.config()` returns the `&Config` this specific Node was
    // constructed with. When `.config(...)` was not called on the builder,
    // that is a clone of `Config::global_config()` — i.e. either the
    // discovered file's contents or the compiled-in defaults if the
    // search came up empty.
    let cfg = node.config();
    let root_path = cfg.global.root_path();
    let prefix = &cfg.global.prefix;

    shared::rule();
    // `Path` and `FileName` both implement `Display` via the
    // `semantic_string!` macro, so the `{}` formatter prints the bytes
    // as-is without quoting.
    println!("global.root_path : {root_path}");
    println!("global.prefix    : {prefix}");
    shared::rule();
    println!("teaching:");
    println!("  If you see iceoryx2 log `[W] ... No config file was loaded`, the auto-search");
    println!("  found nothing and fell back to compiled-in defaults (root_path=/tmp/iceoryx2/,");
    println!("  prefix=iox2_). To fix, either run from `utils_1_iceoryx/` so the project-local");
    println!("  `config/iceoryx2.toml` is picked up, or build a Config explicitly and pass it");
    println!("  to `NodeBuilder::config(&cfg)` (see ex09_subscriber / ex09_publisher).");
}
