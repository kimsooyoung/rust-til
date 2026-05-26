//! Part of `ex09_config` — explicit-config subscriber.
//!
//! Where `ex09_show_default` lets `NodeBuilder` fall through to whatever
//! `Config::global_config()` resolved on first use, this binary takes
//! the deterministic path:
//!
//!   1. Build a `FilePath` for the project-local config —
//!      `config/iceoryx2.toml` — via `Config::default_config_file_path()`.
//!   2. Load and parse it with `Config::from_file(&path)`.
//!   3. Hand the resulting `Config` to `NodeBuilder::config(&cfg)`.
//!
//! Step 3 is what avoids the "first caller wins forever" footgun. The
//! global cache (`Config::global_config()`) is initialised lazily and
//! *cannot* be replaced once populated — so if any earlier code in the
//! process touched it before our file was loaded, that earlier choice
//! would stick. `NodeBuilder::config()` bypasses the global entirely:
//! this specific Node uses the Config we just built, full stop.
//!
//! The pub/sub side of the demo is intentionally the same shape as
//! ex06_subscriber — same `SensorReading` payload, plain receive loop —
//! so the differences against the other examples are confined to the
//! config setup at the top of `main`. Run from `utils_1_iceoryx/` so
//! step 1's relative path (`config/iceoryx2.toml`) resolves; running
//! from a different directory will fail at step 2 with
//! `ConfigCreationError::ConfigFileDoesNotExist`, which is the
//! actionable error you want here.
//!
//! Pairs with `ex09_publisher` over the service name
//! `utils_1_iceoryx/ex09_config_demo`. Both binaries must agree on the
//! Config: the SHM segments end up under `cfg.global.root_path` with
//! filenames prefixed by `cfg.global.prefix`, so two processes that
//! disagree on either will fail to find each other's service.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex09_config --bin ex09_subscriber   # pane 1
//! cargo run -p ex09_config --bin ex09_publisher    # pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::config::Config;
use iceoryx2::prelude::*;
use shared::SensorReading;

// Service name. Same on both sides — name + payload type + Config together
// identify the SHM segment; mismatch on any of the three and `.open_or_create()`
// either creates a second incompatible service or fails outright.
const SERVICE: &str = "utils_1_iceoryx/ex09_config_demo";
// 100 ms poll = 10 Hz, matching the publisher's send rate so each
// sample lands on its own tick.
const SUBSCRIBE_CYCLE: Duration = Duration::from_millis(100);
// Publisher emits 5 samples at 10 Hz starting after an 800 ms warm-up,
// so total publish window is ~1.3 s. 4 s here covers startup jitter and
// the late-attach replay slot.
const RUN_DURATION: Duration = Duration::from_secs(4);
// Tiny buffer is fine — the publisher only sends 5 messages and we drain
// every tick.
const BUFFER_SIZE: usize = 8;

fn main() {
    shared::section("ex09 subscriber (explicit Config::from_file)");

    // ---- Config wiring ---------------------------------------------------
    //
    // `default_config_file_path()` returns the *relative* `FilePath`
    // `config/iceoryx2.toml`. It is exactly what the auto-search examines
    // at priority 1 — we are just doing that step manually so the binary's
    // behaviour is independent of whether `Config::global_config()` was
    // already initialised elsewhere in the process.
    let config_path = Config::default_config_file_path();
    println!("loading config from : {config_path}");

    // `from_file` reads + TOML-parses the file. The `?`-equivalent here is
    // `.expect(...)` because in a teaching binary we want the failure to be
    // loud and the error context to point straight at the most common
    // cause: the binary was run from the wrong directory.
    let cfg = Config::from_file(&config_path).expect(
        "ex09 subscriber: load config (run from `utils_1_iceoryx/` so \
         the relative path `config/iceoryx2.toml` resolves)",
    );

    // Mirror of `ex09_show_default`'s readout, but now reading *our* Config
    // rather than the global one. Confirms in the pane that we are about to
    // build the Node against the override values from the TOML, not the
    // compiled-in defaults.
    println!("config.global.root_path : {}", cfg.global.root_path());
    println!("config.global.prefix    : {}", cfg.global.prefix);
    shared::rule();

    // ---- Node + service --------------------------------------------------
    //
    // `.config(&cfg)` is the load-bearing call. Without it, the Node would
    // clone `Config::global_config()` and the explicit load above would be
    // visible only as a printout, never used for actual SHM placement.
    let node = NodeBuilder::new()
        .config(&cfg)
        .create::<ipc::Service>()
        .expect("ex09 subscriber: create node");

    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // history_size(1): a late-arriving subscriber receives the most
        // recent sample on attach, so the demo is robust to ~one tick of
        // start-up skew between the two panes.
        .history_size(1)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex09 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex09 subscriber: create subscriber");

    let mut received: u64 = 0;
    let started = Instant::now();
    while started.elapsed() < RUN_DURATION {
        if node.wait(SUBSCRIBE_CYCLE).is_err() {
            break;
        }
        while let Some(sample) = subscriber.receive().expect("ex09 subscriber: receive") {
            // `payload()` is `&SensorReading` borrowed straight from the
            // SHM page placed under `cfg.global.root_path` — the override
            // we loaded above is what made that path land at
            // `/tmp/iceoryx2_ex09/` instead of the default `/tmp/iceoryx2/`.
            let r: &SensorReading = sample.payload();
            received += 1;
            println!("sub  seq={:>2}  x={:>5.1}", r.seq, r.x);
        }
    }

    shared::section("ex09 subscriber summary");
    println!("received   : {received}");
    shared::rule();
    println!("teaching:");
    println!("  Config::from_file(default_config_file_path()) + NodeBuilder::config(&cfg) is the");
    println!("  belt-and-braces pattern: it does not depend on `Config::global_config()` having");
    println!("  resolved to the right file, so it works the same regardless of process startup");
    println!("  order or CWD-relative discovery. Use it when correctness of the SHM placement");
    println!("  must not depend on \"which subsystem touched the global Config first\".");
}
