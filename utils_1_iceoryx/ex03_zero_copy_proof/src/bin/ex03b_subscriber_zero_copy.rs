//! Part of `ex03_zero_copy_proof` — Part B "zero-copy" receiver. Reads one
//! field directly out of each `BigFrame` slot in shared memory, never calls
//! `.to_vec()` / `.clone()`, drops the sample immediately. Reports wall time
//! and MiB/s from first sample to last so the result can be compared with
//! `ex03b_subscriber_forced_copy`.
//!
//! This is the "control" arm of the experiment — it represents the cheapest
//! the receive path can possibly be on the iceoryx2 SHM transport. The
//! throughput it prints is the ceiling against which the forced-copy
//! variant's number is judged.
//!
//! Service name: `utils_1_iceoryx/ex03_partB`. Pairs with `ex03b_publisher`
//! and runs concurrently with `ex03b_subscriber_forced_copy`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex03_zero_copy_proof --bin ex03b_subscriber_zero_copy     # pane 1
//! cargo run -p ex03_zero_copy_proof --bin ex03b_subscriber_forced_copy   # pane 2
//! cargo run -p ex03_zero_copy_proof --bin ex03b_publisher                # pane 3
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::BigFrame;

const SERVICE: &str = "utils_1_iceoryx/ex03_partB";
const N: u64 = 200;
const TIMEOUT: Duration = Duration::from_secs(30);

fn main() {
    shared::section("ex03b subscriber [zero-copy]");

    // Standard Node + cross-process service setup. The full service config
    // must match the publisher's (and the forced-copy subscriber's) exactly.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex03b zero-copy: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<BigFrame>()
        .history_size(0)
        .subscriber_max_buffer_size(256)
        // safe_overflow=false: the publisher waits rather than dropping
        // samples, so this binary is guaranteed to see all N frames as long
        // as we can drain the queue eventually.
        .enable_safe_overflow(false)
        .max_subscribers(4)
        .open_or_create()
        .expect("ex03b zero-copy: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex03b zero-copy: create subscriber");

    let deadline = Instant::now() + TIMEOUT;
    let mut received: u64 = 0;
    // `t_first` is set on the first sample, `t_last` on every subsequent
    // sample. The reported wall time is `t_last - t_first` — i.e. how long
    // it took to receive N samples once the stream actually began. This
    // excludes startup attach latency from the throughput number.
    let mut t_first: Option<Instant> = None;
    let mut t_last: Option<Instant> = None;

    while received < N && Instant::now() < deadline {
        let mut got_any = false;
        // Drain everything currently available before yielding back to the
        // OS — keeps the comparison fair against the forced-copy variant.
        while let Some(sample) = subscriber.receive().expect("ex03b zero-copy: receive") {
            if t_first.is_none() {
                t_first = Some(Instant::now());
            }
            // True zero-copy: read one byte directly from the SHM-backed
            // slot via `sample.payload().seq`. No allocation, no memcpy,
            // no second touch of the 1 MiB `data` array.
            // `std::hint::black_box` is a no-op at runtime but stops the
            // optimiser from eliding the load — without it, an aggressive
            // optimiser could conclude the read is unused and remove it,
            // turning the loop into a meaningless counter.
            std::hint::black_box(sample.payload().seq);
            received += 1;
            got_any = true;
            t_last = Some(Instant::now());
            if received >= N {
                break;
            }
            // `sample` is dropped at the next loop iteration, returning
            // its slot to the publisher's pool so the next `loan_uninit`
            // can succeed.
        }
        // No sample this tick — yield rather than tight-spinning so we
        // do not falsely inflate `t_last` while the publisher is
        // catching up.
        if !got_any {
            thread::yield_now();
        }
    }

    let wall = match (t_first, t_last) {
        (Some(a), Some(b)) => b.duration_since(a),
        _ => Duration::ZERO,
    };
    let secs = wall.as_secs_f64();
    let mib = received as f64; // 1 MiB per frame
    let mib_per_s = if secs > 0.0 {
        mib / secs
    } else {
        f64::INFINITY
    };

    shared::rule();
    println!(
        "[zero-copy] received= {received}   wall= {:.1} ms   throughput= {:.1} MiB/s",
        wall.as_secs_f64() * 1000.0,
        mib_per_s
    );
}
