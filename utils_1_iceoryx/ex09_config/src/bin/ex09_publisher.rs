//! Part of `ex09_config` — explicit-config publisher.
//!
//! Mirror image of `ex09_subscriber`: loads the same project-local
//! `config/iceoryx2.toml` via `Config::from_file(default_config_file_path())`,
//! passes the resulting Config to `NodeBuilder::config(&cfg)`, then
//! publishes 5 `SensorReading` samples at 10 Hz so the subscriber pane
//! has something to print.
//!
//! Both processes MUST resolve to the same Config — same `root_path`,
//! same `prefix` — otherwise the iceoryx2 service-discovery layer treats
//! them as living on different "iceoryx2 instances" and they never see
//! each other's SHM segments. That is precisely what makes the workspace
//! config file a single source of truth: the publisher and the
//! subscriber both call `Config::from_file(default_config_file_path())`,
//! so they cannot drift.
//!
//! Pairs with `ex09_subscriber` over the service name
//! `utils_1_iceoryx/ex09_config_demo`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex09_config --bin ex09_subscriber   # pane 1
//! cargo run -p ex09_config --bin ex09_publisher    # pane 2
//! ```

use core::time::Duration;
use std::thread;

use iceoryx2::config::Config;
use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex09_config_demo";
// 100 ms cycle = 10 Hz; the subscriber polls at the same rate, so each
// sample is observed exactly once.
const PUBLISH_CYCLE: Duration = Duration::from_millis(100);
// Five samples is enough to see the seq stream and confirm both
// processes resolved to the same Config. More would just be noise; the
// teaching point is the wiring, not throughput.
const TOTAL_SAMPLES: u64 = 5;
// Must match the subscriber exactly — service config has to agree.
const BUFFER_SIZE: usize = 8;

fn main() {
    shared::section("ex09 publisher (explicit Config::from_file)");

    // Subscriber goes first; give it ~800 ms to attach before we send.
    // Same convention as every other publisher in this workspace.
    thread::sleep(Duration::from_millis(800));

    // ---- Config wiring ---------------------------------------------------
    //
    // Identical four lines to ex09_subscriber by construction — there is no
    // teaching value in having the two sides load the Config differently,
    // and an asymmetric load is exactly the kind of drift that would cause
    // the two processes to silently land on different iceoryx2 instances.
    let config_path = Config::default_config_file_path();
    println!("loading config from : {config_path}");
    let cfg = Config::from_file(&config_path).expect(
        "ex09 publisher: load config (run from `utils_1_iceoryx/` so \
         the relative path `config/iceoryx2.toml` resolves)",
    );
    println!("config.global.root_path : {}", cfg.global.root_path());
    println!("config.global.prefix    : {}", cfg.global.prefix);
    shared::rule();

    // ---- Node + service --------------------------------------------------

    let node = NodeBuilder::new()
        .config(&cfg)
        .create::<ipc::Service>()
        .expect("ex09 publisher: create node");

    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        .history_size(1)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex09 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex09 publisher: create publisher");

    for i in 0..TOTAL_SAMPLES {
        let seq = i + 1;
        // `SensorReading` is 40 bytes of POD — `write_payload` is the
        // ergonomic choice. `x = seq as f64` makes the subscriber's
        // output easy to eyeball against this loop.
        let sample = publisher
            .loan_uninit()
            .expect("ex09 publisher: loan_uninit");
        let sample = sample.write_payload(SensorReading {
            seq,
            nanos: 0,
            x: seq as f64,
            y: 0.0,
            z: 0.0,
        });
        sample.send().expect("ex09 publisher: send");

        println!("pub  seq={:>2}  x={:>5.1}", seq, seq as f64);

        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    println!("\nex09 publisher: sent {TOTAL_SAMPLES} samples, exiting.");
}
