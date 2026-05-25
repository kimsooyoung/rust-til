//! Part of `ex05_overflow_tradeoff` — subscriber side. The CLI selects the
//! mode and decides which trade-off you observe:
//!
//! - `on` — service `utils_1_iceoryx/ex05_on`, `enable_safe_overflow(true)`.
//! - `off` — service `utils_1_iceoryx/ex05_off`, `enable_safe_overflow(false)`.
//!
//! In `on` mode the publisher streams 1 kHz / 2 s without ever blocking;
//! the 8-slot queue overflows and the in-band `seq` numbers reveal the
//! gaps — same shape as ex04. In `off` mode the publisher is back-pressured
//! to (roughly) this subscriber's drain rate; the subscriber sees fewer
//! total samples but no gaps.
//!
//! At the end we print the same summary block as ex04: `received`,
//! `first_seq`, `last_seq`, `seq_span`, `gaps`, and an estimated drop
//! percentage versus the nominal 2000 samples — followed by a one-line
//! teaching takeaway that depends on the mode.
//!
//! Pairs with `ex05_publisher`. The same CLI arg must be passed to both.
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
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE_ON: &str = "utils_1_iceoryx/ex05_on";
const SERVICE_OFF: &str = "utils_1_iceoryx/ex05_off";
// 50 Hz polling — 20× slower than the 1 kHz publisher, same rate gap
// as ex04. With BUFFER_SIZE=8 this guarantees the queue saturates in
// `on` mode.
const SUBSCRIBE_CYCLE: Duration = Duration::from_millis(20);
// Publisher runs for 2 s; we wait a little longer so we drain the tail.
const RUN_DURATION: Duration = Duration::from_millis(2300);
// Must match the publisher exactly — service config has to agree.
const BUFFER_SIZE: usize = 8;
// Nominal sample count from the publisher (1 kHz × 2 s). In `off` mode the
// publisher will fall short of this because back-pressure caps it at
// roughly the subscriber's drain rate; the resulting `drop_pct` is therefore
// not really "drops" in `off` mode — it's "samples never produced".
const EXPECTED_NOMINAL: u64 = 2000;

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
            eprintln!("usage: ex05_subscriber on|off");
            std::process::exit(2);
        }
    }
}

fn main() {
    let mode = parse_mode();
    shared::section(&format!("ex05 subscriber [overflow={}]", mode.label()));

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex05 subscriber: create node");
    let service = node
        .service_builder(&mode.service().try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        .enable_safe_overflow(mode.enable_safe_overflow())
        .open_or_create()
        .expect("ex05 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex05 subscriber: create subscriber");

    let mut received: u64 = 0;
    // `Option` distinguishes "haven't seen any sample yet" from "first seen
    // seq happened to be 0" — sentinel-0 would be ambiguous after wraparound.
    let mut first_seq: Option<u64> = None;
    let mut last_seq: Option<u64> = None;
    let mut prev_seq: Option<u64> = None;
    // Sum of inferred missing samples between consecutive received seqs.
    let mut gaps: u64 = 0;

    let started = Instant::now();
    while started.elapsed() < RUN_DURATION {
        // Sleeping 20 ms here is what makes us "slow" relative to the
        // publisher's 1 ms cycle; in `off` mode it is also what throttles
        // the publisher itself via back-pressure on the SHM ring.
        if node.wait(SUBSCRIBE_CYCLE).is_err() {
            break;
        }
        while let Some(sample) = subscriber.receive().expect("ex05 subscriber: receive") {
            // `payload()` is `&SensorReading` directly into SHM — no copy.
            let r: &SensorReading = sample.payload();
            if first_seq.is_none() {
                first_seq = Some(r.seq);
            }
            // let-chain (Rust 2024) keeps the gap-detection condition flat.
            if let Some(prev) = prev_seq
                && r.seq > prev + 1
            {
                gaps += r.seq - prev - 1;
            }
            prev_seq = Some(r.seq);
            last_seq = Some(r.seq);
            received += 1;
        }
    }

    // ---- Summary printout ------------------------------------------------
    //
    // `received`     — number of samples this binary actually processed.
    // `seq_span`     — last_seq - first_seq + 1; the publisher emitted at
    //                   least this many samples while we were attached.
    // `gaps`         — sum of detected gaps between consecutive seqs. The
    //                   key differentiator: `on` mode produces large gaps,
    //                   `off` mode produces ~zero gaps.
    // `drop_pct`     — `1 - received / EXPECTED_NOMINAL`. In `off` mode this
    //                   reflects samples NEVER PRODUCED by the throttled
    //                   publisher rather than dropped at the queue.
    shared::section(&format!(
        "ex05 subscriber [overflow={}] summary",
        mode.label()
    ));
    println!("received      : {received}");
    match first_seq {
        Some(f) => println!("first_seq     : {f}"),
        None => println!("first_seq     : none"),
    }
    match last_seq {
        Some(l) => println!("last_seq      : {l}"),
        None => println!("last_seq      : none"),
    }
    let span = match (first_seq, last_seq) {
        (Some(f), Some(l)) if l >= f => l - f + 1,
        _ => 0,
    };
    println!("seq_span      : {span}   (= last_seq - first_seq + 1)");
    println!("gaps          : {gaps}");
    let drop_pct = if EXPECTED_NOMINAL == 0 {
        0.0
    } else {
        100.0 * (1.0 - received as f64 / EXPECTED_NOMINAL as f64)
    };
    println!("estimated drops vs expected ~{EXPECTED_NOMINAL}: {drop_pct:.0}%");
    match mode {
        Mode::On => println!(
            "teaching: overflow=on  -> pub steady at 1 kHz, queue silently drops oldest, big gaps + big drop_pct."
        ),
        Mode::Off => println!(
            "teaching: overflow=off -> pub back-pressured to consumer rate, ~no gaps but fewer total samples."
        ),
    }
}
