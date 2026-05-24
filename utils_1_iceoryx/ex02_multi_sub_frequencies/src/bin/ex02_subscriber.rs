//! Part of `ex02_multi_sub_frequencies` — multiple subscribers polling the same
//! service at different rates. This binary is the subscriber side and is
//! intended to be launched multiple times concurrently with different
//! `<cycle_ms>` values to compare behaviour.
//!
//! Argv: `<cycle_ms> <label>` — e.g. `1 fast`, `10 med`, `100 slow`.
//!
//! On each cycle the subscriber drains the entire receive queue, measures how
//! long the drain took, and at the end prints a one-line summary with
//! `received`, `mean_latency`, `p99_latency`, and `duty_cycle`. The duty-cycle
//! number is a proxy for "how much of wall time is this consumer actually
//! busy?" — computed as Σ(drain duration) / wall, so a value above ~80%
//! means the consumer is near its ceiling.
//!
//! Latency is measured cross-process: the publisher stamps each payload with
//! `shared::epoch_ns()` (wall-clock ns since `UNIX_EPOCH`) just before
//! `send()`, and the subscriber reads `shared::epoch_ns()` again on receive.
//! Both ends read `CLOCK_REALTIME`, the same clock on the host, so the
//! difference is the real transit-plus-buffering time.
//!
//! The teaching point lives in the contrast between cycle rates:
//!   - a 1 kHz subscriber drains continuously and sees microsecond-scale
//!     latencies (essentially the SHM hop plus scheduler wake-up);
//!   - a 10 Hz subscriber wakes once per 100 ms and sees latencies dominated
//!     by its own polling cycle, because samples wait up to ~100 ms in the
//!     buffer between drains. Mean latency therefore creeps toward
//!     `cycle / 2` for slower pollers — exactly what the summary line shows.
//!
//! Wall-clock runtime is `publisher duration (10 s) + 1 s grace = 11 s`,
//! giving the subscriber an extra second after the publisher stops to drain
//! the tail of the queue.
//!
//! Pairs with `ex02_publisher` over the service name
//! `utils_1_iceoryx/ex02_multi_sub`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 1   fast
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 10  med
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_subscriber -- 100 slow
//! cargo run -p ex02_multi_sub_frequencies --bin ex02_publisher
//! ```

use core::time::Duration;
use std::env;
use std::process;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::SensorReading;

const SERVICE: &str = "utils_1_iceoryx/ex02_multi_sub";
// Publisher runs for 10 s; we wait 11 s (10 s + 1 s grace) to give the tail
// time to drain.
const RUN_DURATION: Duration = Duration::from_millis(11000);
// Must match the publisher exactly — both ends agree on queue capacity.
const BUFFER_SIZE: usize = 256;
const MAX_SUBSCRIBERS: usize = 8;

fn main() {
    // Argv parsing — two required positional args. We deliberately validate
    // up front so a typo in the dispatcher script fails loudly.
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: {} <cycle_ms> <label>", args[0]);
        process::exit(1);
    }
    let cycle_ms: u64 = match args[1].parse() {
        Ok(n) if n > 0 => n,
        _ => {
            eprintln!(
                "usage: {} <cycle_ms> <label>   (cycle_ms must be > 0)",
                args[0]
            );
            process::exit(1);
        }
    };
    let label = args[2].clone();
    let cycle = Duration::from_millis(cycle_ms);

    shared::section(&format!(
        "ex02 subscriber  label={label}  cycle={cycle_ms}ms"
    ));

    // Standard Node + cross-process service setup.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex02 subscriber: create node");
    // The service config below must match the publisher's exactly — same
    // history, buffer, max_subscribers, and overflow strategy. iceoryx2
    // would reject `open_or_create` if these were inconsistent.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<SensorReading>()
        .history_size(0)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        .max_subscribers(MAX_SUBSCRIBERS)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex02 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex02 subscriber: create subscriber");

    // `started` paces the run-duration check below — it is process-local and
    // never crosses the SHM boundary, so `Instant` is the correct anchor.
    // Cross-process timestamping (the `nanos` field on each payload) is
    // handled separately via `shared::epoch_ns()` on both sides.
    let started = Instant::now();
    let mut received: u64 = 0;
    // Sized for the worst case: ~10000 samples + slack.
    let mut latencies_ns: Vec<u64> = Vec::with_capacity(16384);
    // Σ(time spent draining on each tick). Compared with wall time at the
    // end, this becomes a duty-cycle proxy — i.e. "of total wall time, how
    // much was spent inside the receive loop, rather than sleeping?"
    let mut active = Duration::ZERO;

    while started.elapsed() < RUN_DURATION {
        // Subscribers with different `cycle` values produce different
        // backlog-vs-latency trade-offs:
        //   - small cycle (1 ms): drains constantly, low per-sample latency,
        //     but high duty cycle and CPU footprint.
        //   - large cycle (100 ms): wakes up rarely, drains a fat batch each
        //     time, low duty cycle but higher per-sample latency.
        if node.wait(cycle).is_err() {
            break;
        }
        // Bracket the inner drain so we can attribute its wall time to
        // `active`. Anything outside this block is "sleeping" from the
        // duty-cycle proxy's perspective.
        let tick_start = Instant::now();
        // Drain everything the queue currently holds. `receive()` returns
        // `Ok(Some(sample))` when a slot is available, `Ok(None)` when the
        // queue is empty — that is our loop exit condition.
        while let Some(sample) = subscriber.receive().expect("ex02 subscriber: receive") {
            // `payload()` is a `&SensorReading` into SHM. No copy yet.
            let r: &SensorReading = sample.payload();
            // Cross-process latency: subscriber reads the same wall clock the
            // publisher stamped into `nanos` at send-time. Both processes call
            // `shared::epoch_ns()` which reads `CLOCK_REALTIME`, so the
            // difference is the real transit + buffering time (modulo any
            // wall-clock jumps, which are negligible over the 10 s demo
            // window). `saturating_sub` defends against transient clock skew.
            let now_ns = shared::epoch_ns();
            latencies_ns.push(now_ns.saturating_sub(r.nanos));
            received += 1;
        }
        active += tick_start.elapsed();
    }

    let wall = started.elapsed();
    // Sort once for percentile lookup. `sort_unstable` is fine here — values
    // are `u64` so stability is irrelevant.
    latencies_ns.sort_unstable();
    let mean_us = if latencies_ns.is_empty() {
        0u64
    } else {
        // Accumulate in `u128` so a few thousand large nanosecond values
        // cannot possibly overflow.
        let sum: u128 = latencies_ns.iter().map(|v| *v as u128).sum();
        (sum / latencies_ns.len() as u128) as u64 / 1_000
    };
    // p99 = sorted[len * 99 / 100], clamped to a valid index. For very small
    // sample sets this collapses to "the largest observed value", which is
    // the right behaviour for a tail-latency metric.
    let p99_us = if latencies_ns.is_empty() {
        0u64
    } else {
        let idx = (latencies_ns.len() * 99 / 100).min(latencies_ns.len() - 1);
        latencies_ns[idx] / 1_000
    };
    // Duty cycle: Σ(drain duration) / wall. A value approaching 100% means
    // the consumer spent essentially the whole run inside its drain loop and
    // is at risk of falling behind; a value near 0% means the consumer is
    // idle most of the time.
    let duty_pct = if wall.as_nanos() == 0 {
        0.0
    } else {
        100.0 * active.as_nanos() as f64 / wall.as_nanos() as f64
    };

    shared::rule();
    println!(
        "[{label:<6}] received= {received:>5}   mean_latency= {mean_us:>6} µs   p99_latency= {p99_us:>6} µs   duty_cycle= {duty_pct:>5.2}%"
    );
}
