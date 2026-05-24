//! Part of `ex04_message_loss` — demonstrates how a small buffer plus a slow
//! consumer plus `safe_overflow=true` produces visible message loss. This
//! binary is the subscriber side and is where the teaching point lives.
//!
//! It polls at 50 Hz (20 ms cycle) while the publisher fires at 1 kHz (1 ms
//! cycle) — a 20× consumer/producer rate mismatch. With a tiny 8-slot buffer,
//! roughly 20 new samples accrue between consecutive polls but only 8 can
//! ever be in the queue at once. Because `safe_overflow` is enabled,
//! iceoryx2 silently keeps the freshest 8 and discards the rest:
//!
//!   - publisher produces ~2000 samples
//!   - subscriber receives ~10% of them (one batch of ~8 per 20 ms tick)
//!   - the in-band `seq` numbers reveal the gaps directly
//!
//! At the end we print `received`, the observed `first_seq` / `last_seq`,
//! the derived `seq_span` (= last - first + 1), the number of detected
//! `gaps`, and an estimated drop percentage versus the nominal 2000 samples.
//!
//! Pairs with `ex04_publisher` over the service name
//! `utils_1_iceoryx/ex04_message_loss`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex04_message_loss --bin ex04_subscriber   # in pane 1
//! cargo run -p ex04_message_loss --bin ex04_publisher    # in pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex04_message_loss";
// 20 ms cycle = 50 Hz polling. Roughly 20× slower than the publisher's 1 kHz.
const SUBSCRIBE_CYCLE: Duration = Duration::from_millis(20);
// Publisher runs for 2 s; we wait a little longer so we drain the tail.
const RUN_DURATION: Duration = Duration::from_millis(2300);
// Must match the publisher exactly — service config has to agree.
const BUFFER_SIZE: usize = 8;
// Nominal sample count from the publisher (~1 kHz * 2 s). Used to estimate
// drop percentage in the summary.
const EXPECTED_NOMINAL: u64 = 2000;

fn main() {
    shared::section("ex04 subscriber");

    // Standard Node + cross-process service setup.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex04 subscriber: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // safe_overflow=true: when the 8-slot queue is full, the OLDEST
        // queued sample is silently overwritten by the newest one. From this
        // subscriber's perspective the lost samples simply do not exist —
        // which is exactly what makes ex04's teaching point interesting:
        // the loss is invisible without an in-band counter.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex04 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex04 subscriber: create subscriber");

    let mut received: u64 = 0;
    // `Option` distinguishes "haven't seen any sample yet" from "first seen
    // seq happened to be 0" — sentinel-0 would be ambiguous after wraparound.
    let mut first_seq: Option<u64> = None;
    let mut last_seq: Option<u64> = None;
    let mut prev_seq: Option<u64> = None;
    // Total inferred missing samples: for any received pair (prev, curr)
    // with curr > prev + 1, we attribute curr - prev - 1 drops to the gap.
    let mut gaps: u64 = 0;

    let started = Instant::now();
    while started.elapsed() < RUN_DURATION {
        // Sleeping 20 ms here is what makes us "slow" relative to the
        // publisher's 1 ms cycle. Each wakeup drains as much as the queue
        // holds — at most 8 samples thanks to `BUFFER_SIZE`.
        if node.wait(SUBSCRIBE_CYCLE).is_err() {
            break;
        }
        while let Some(sample) = subscriber.receive().expect("ex04 subscriber: receive") {
            // `payload()` is `&SensorReading` directly into SHM — no copy.
            let r: &SensorReading = sample.payload();
            if first_seq.is_none() {
                first_seq = Some(r.seq);
            }
            // Detect gaps in the monotonically-incremented sequence number.
            // The use of `let ... && ...` (let-chains, Rust 2024) keeps the
            // condition flat — no nested `if let` indentation. Each gap of
            // `curr - prev - 1` is added to the running total.
            if let Some(prev) = prev_seq
                && r.seq > prev + 1
            {
                gaps += r.seq - prev - 1;
            }
            prev_seq = Some(r.seq);
            last_seq = Some(r.seq);
            received += 1;
            // `sample` drops at end of iteration, returning the slot.
        }
    }

    // ---- Summary printout ------------------------------------------------
    //
    // `received`     — number of samples this binary actually processed.
    // `seq_span`     — last_seq - first_seq + 1; the publisher emitted at
    //                   least this many samples while we were attached.
    // `gaps`         — sum of detected gaps between consecutive `seq` values.
    // `drop_pct`     — `1 - received / EXPECTED_NOMINAL`, capped to [0, 100].
    //                   A value near 90-95% is the expected result of an
    //                   8-slot buffer paired with a 20× rate mismatch.
    shared::section("ex04 subscriber summary");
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
    println!("teaching: buffer=8, sub 20x slower -> safe_overflow drops most of the stream.");
}
