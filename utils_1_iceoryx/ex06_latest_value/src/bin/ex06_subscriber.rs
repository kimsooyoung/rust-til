//! Part of `ex06_latest_value` — slow consumer of a latest-value cache.
//!
//! `subscriber_max_buffer_size(1)` + `safe_overflow=true` + a slow
//! consumer (10 Hz vs the publisher's 100 Hz) means each poll returns at
//! most ONE sample, and that sample is whatever the publisher most
//! recently wrote into the single-slot queue. Consecutive received `seq`
//! values therefore typically jump forward by ~10, so the gap count is
//! large by design — but the value the subscriber acts on is always the
//! freshest one available. This is the right trade-off for state-style
//! data: motor command, latest sensor reading, current set-point, etc.
//!
//! Pairs with `ex06_publisher` over the service name
//! `utils_1_iceoryx/ex06_latest`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex06_latest_value --bin ex06_subscriber   # pane 1
//! cargo run -p ex06_latest_value --bin ex06_publisher    # pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex06_latest";
// 100 ms cycle = 10 Hz. 10× slower than the 100 Hz publisher.
const SUBSCRIBE_CYCLE: Duration = Duration::from_millis(100);
// Publisher runs for 3 s; we wait a little longer so we drain the tail.
const RUN_DURATION: Duration = Duration::from_millis(3300);
// Must match the publisher exactly — service config has to agree.
const BUFFER_SIZE: usize = 1;
// Nominal sample count from the publisher (100 Hz × 3 s).
const EXPECTED_NOMINAL: u64 = 300;

fn main() {
    shared::section("ex06 subscriber (latest-value cache)");

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex06 subscriber: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // safe_overflow=true: the publisher freely overwrites the single
        // queued slot. From this side that means each poll either returns
        // the most recent sample written since the last poll, or nothing
        // if the publisher hasn't written since then.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex06 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex06 subscriber: create subscriber");

    let mut received: u64 = 0;
    // `Option` distinguishes "haven't seen any sample yet" from "first
    // seen seq happened to be 0" — sentinel-0 would be ambiguous after
    // wraparound.
    let mut first_seq: Option<u64> = None;
    let mut last_seq: Option<u64> = None;
    let mut prev_seq: Option<u64> = None;
    // Sum of inferred missing samples between consecutive received seqs.
    // With BUFFER_SIZE=1 this number is the entire teaching point: it
    // should be roughly `EXPECTED_NOMINAL - received`, since every poll
    // skips ~9 of the 10 samples written since the previous poll.
    let mut gaps: u64 = 0;

    let started = Instant::now();
    while started.elapsed() < RUN_DURATION {
        if node.wait(SUBSCRIBE_CYCLE).is_err() {
            break;
        }
        // With BUFFER_SIZE=1 the inner loop yields at most one sample per
        // outer tick, but expressing it as `while let` keeps the shape
        // identical to ex04/ex05 and would still correctly drain a larger
        // buffer if the constant changed.
        while let Some(sample) = subscriber.receive().expect("ex06 subscriber: receive") {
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
    //                   Should be roughly `RUN_DURATION / SUBSCRIBE_CYCLE`,
    //                   i.e. ~33 for 3.3 s @ 10 Hz.
    // `seq_span`     — last_seq - first_seq + 1; the publisher emitted at
    //                   least this many samples while we were attached.
    // `gaps`         — sum of detected gaps. Large by design here.
    // `drop_pct`     — `1 - received / EXPECTED_NOMINAL`. Expected ~89%
    //                   for 33 received vs 300 nominal — and that is the
    //                   feature, not the bug, of latest-value caching.
    shared::section("ex06 subscriber summary");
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
    println!(
        "teaching: buffer=1 + overflow=on -> always freshest sample, large gaps expected (newest-wins cache)."
    );
}
