//! Part of `ex05_overflow_tradeoff` — the same workload (1 kHz / 2 s,
//! buffer=8) is published twice, once with `safe_overflow=true` and once
//! with `safe_overflow=false`. The teaching point is the *trade-off*:
//! with overflow ON the publisher never blocks but the subscriber sees
//! gaps; with overflow OFF the publisher back-pressures down to the
//! subscriber's drain rate, producing no gaps but fewer total samples.
//!
//! This binary is the publisher. The CLI selects the mode:
//!
//! - `on` — service `utils_1_iceoryx/ex05_on`, `enable_safe_overflow(true)`.
//! - `off` — service `utils_1_iceoryx/ex05_off`, `enable_safe_overflow(false)`,
//!   spin on `loan_uninit()` `Err` (the ex03b pattern) so back-pressure
//!   is what slows the loop down.
//!
//! Pairs with `ex05_subscriber`. The same CLI arg must be passed to both
//! sides — each mode uses a distinct service name to keep the two runs
//! cleanly isolated.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex05_overflow_tradeoff --bin ex05_subscriber on   # pane 1
//! cargo run -p ex05_overflow_tradeoff --bin ex05_publisher  on   # pane 2
//!
//! cargo run -p ex05_overflow_tradeoff --bin ex05_subscriber off  # pane 1
//! cargo run -p ex05_overflow_tradeoff --bin ex05_publisher  off  # pane 2
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE_ON: &str = "utils_1_iceoryx/ex05_on";
const SERVICE_OFF: &str = "utils_1_iceoryx/ex05_off";
// 1 kHz nominal publish rate, 2 s total — same workload in both modes so
// the only independent variable is the `safe_overflow` flag.
const PUBLISH_CYCLE: Duration = Duration::from_millis(1);
const TOTAL_DURATION: Duration = Duration::from_millis(2000);
// Same tiny 8-slot buffer as ex04: small enough that the 20× publisher /
// subscriber rate mismatch is guaranteed to fill it.
const BUFFER_SIZE: usize = 8;

#[derive(Copy, Clone)]
enum Mode {
    On,
    Off,
}

impl Mode {
    fn service(self) -> &'static str {
        match self {
            Mode::On => SERVICE_ON,
            Mode::Off => SERVICE_OFF,
        }
    }

    fn enable_safe_overflow(self) -> bool {
        matches!(self, Mode::On)
    }

    fn label(self) -> &'static str {
        match self {
            Mode::On => "on",
            Mode::Off => "off",
        }
    }
}

fn parse_mode() -> Mode {
    match std::env::args().nth(1).as_deref() {
        Some("on") => Mode::On,
        Some("off") => Mode::Off,
        _ => {
            eprintln!("usage: ex05_publisher on|off");
            std::process::exit(2);
        }
    }
}

fn main() {
    let mode = parse_mode();
    shared::section(&format!("ex05 publisher [overflow={}]", mode.label()));

    // Subscriber goes first; give it time to attach before the first send.
    thread::sleep(Duration::from_millis(800));

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex05 publisher: create node");
    let service = node
        .service_builder(&mode.service().try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        // history_size(0): no replay; the subscriber's measurement starts
        // when its poll loop starts, just like ex04.
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // The whole point of ex05: this single flag flips the trade-off.
        //   - on  : oldest queued sample is silently overwritten by newest;
        //           the publisher loop never blocks.
        //   - off : `loan_uninit()` returns Err while the queue is full;
        //           the publisher must back off and wait for the consumer.
        .enable_safe_overflow(mode.enable_safe_overflow())
        .open_or_create()
        .expect("ex05 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex05 publisher: create publisher");

    let started = Instant::now();
    let mut seq: u64 = 0;

    while started.elapsed() < TOTAL_DURATION {
        seq += 1;
        // `SensorReading: Copy`, so we can build it once per iteration and
        // reuse the value across the two send sites below without moving.
        let reading = SensorReading {
            seq,
            nanos: 0,
            x: seq as f64,
            y: 0.0,
            z: 0.0,
        };

        match mode {
            Mode::On => {
                // safe_overflow=true: `loan_uninit` always succeeds; the
                // SHM ring overwrites whatever was previously queued.
                let sample = publisher
                    .loan_uninit()
                    .expect("ex05 publisher: loan_uninit (on)");
                sample
                    .write_payload(reading)
                    .send()
                    .expect("ex05 publisher: send (on)");
            }
            Mode::Off => {
                // safe_overflow=false: spin on Err until a slot is free.
                // `thread::yield_now()` is enough back-off here because the
                // subscriber is draining as fast as it can — same shape as
                // ex03b_publisher's spin loop.
                loop {
                    match publisher.loan_uninit() {
                        Ok(sample) => {
                            sample
                                .write_payload(reading)
                                .send()
                                .expect("ex05 publisher: send (off)");
                            break;
                        }
                        Err(_) => thread::yield_now(),
                    }
                }
            }
        }

        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    println!(
        "\nex05 publisher [{}]: published {seq} samples (nominal 2000).",
        mode.label()
    );
}
