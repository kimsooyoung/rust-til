//! Part of `ex03_zero_copy_proof` — Part B "forced-copy" receiver. Identical
//! to `ex03b_subscriber_zero_copy` except for ONE LINE: it calls `.to_vec()`
//! on `BigFrame.data` before dropping the sample, forcing a 1 MiB heap
//! allocation plus a memcpy out of SHM per received frame.
//!
//! This is the variable arm of the experiment — it represents what every
//! `.clone()`, `.to_vec()`, or "push the payload into a `Vec<Payload>`"
//! pattern costs in practice. The throughput delta versus the zero-copy
//! variant is the headline failure mode for `ex03c_notes`.
//!
//! Service name: `utils_1_iceoryx/ex03_partB`. Pairs with `ex03b_publisher`
//! and runs concurrently with `ex03b_subscriber_zero_copy`.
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
    shared::section("ex03b subscriber [forced-copy]");

    // Service config must match the publisher and the zero-copy subscriber
    // exactly — otherwise iceoryx2 would refuse to join the existing service.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex03b forced-copy: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<BigFrame>()
        .history_size(0)
        .subscriber_max_buffer_size(256)
        // safe_overflow=false: the publisher waits on this subscriber too,
        // so the only thing that distinguishes the two arms of the
        // experiment is what each does inside its inner loop.
        .enable_safe_overflow(false)
        .max_subscribers(4)
        .open_or_create()
        .expect("ex03b forced-copy: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex03b forced-copy: create subscriber");

    let deadline = Instant::now() + TIMEOUT;
    let mut received: u64 = 0;
    // `t_first` / `t_last` — same convention as the zero-copy variant.
    // Wall time = `t_last - t_first` excludes attach latency.
    let mut t_first: Option<Instant> = None;
    let mut t_last: Option<Instant> = None;

    while received < N && Instant::now() < deadline {
        let mut got_any = false;
        while let Some(sample) = subscriber.receive().expect("ex03b forced-copy: receive") {
            if t_first.is_none() {
                t_first = Some(Instant::now());
            }
            // FORCED COPY: `.to_vec()` heap-allocates a fresh 1 MiB `Vec<u8>`
            // and memcpys the SHM slot's `data` array into it. This is the
            // exact cost a careless `.clone()` or `Vec<Payload>` pattern
            // would impose. `std::hint::black_box` is a no-op at runtime
            // but stops the optimiser from eliding the allocation; without
            // it, an aggressive optimiser could see `_owned` is never read
            // and remove the entire copy, defeating the measurement.
            // The owned Vec is dropped immediately when this scope ends.
            let _owned: Vec<u8> = std::hint::black_box(sample.payload().data.to_vec());
            received += 1;
            got_any = true;
            t_last = Some(Instant::now());
            if received >= N {
                break;
            }
        }
        if !got_any {
            thread::yield_now();
        }
    }

    let wall = match (t_first, t_last) {
        (Some(a), Some(b)) => b.duration_since(a),
        _ => Duration::ZERO,
    };
    let secs = wall.as_secs_f64();
    let mib = received as f64;
    let mib_per_s = if secs > 0.0 {
        mib / secs
    } else {
        f64::INFINITY
    };

    shared::rule();
    println!(
        "[forced-copy] received= {received}   wall= {:.1} ms   throughput= {:.1} MiB/s",
        wall.as_secs_f64() * 1000.0,
        mib_per_s
    );
    println!(
        "calling `.to_vec()` reintroduced 1 MiB memcpy per sample — see the throughput delta vs the zero-copy pane."
    );
}
