//! Part of `ex03_zero_copy_proof` — Part A subscriber. Receives the single
//! `BigFrame` published by `ex03a_publisher`, prints the subscriber-side
//! virtual address of `data[0]` plus the marker byte, and concludes with a
//! one-line interpretation.
//!
//! The teaching point: the publisher's printed address and this binary's
//! printed address will differ — they are two separate virtual-memory
//! mappings — yet the bytes at those addresses are identical because both
//! virtual pages are backed by the same physical RAM. iceoryx2 delivered
//! the 1 MiB payload without copying any of its bytes.
//!
//! Service name: `utils_1_iceoryx/ex03_partA`. Polls every 50 ms with a
//! 5-second hard timeout, so the binary cannot hang if the publisher never
//! starts.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex03_zero_copy_proof --bin ex03a_subscriber   # in pane 1
//! cargo run -p ex03_zero_copy_proof --bin ex03a_publisher    # in pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::BigFrame;

const SERVICE: &str = "utils_1_iceoryx/ex03_partA";
const POLL: Duration = Duration::from_millis(50);
const TIMEOUT: Duration = Duration::from_secs(5);

fn main() {
    shared::section("ex03a subscriber (Part A — addresses)");

    // Standard Node + cross-process service setup.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex03a subscriber: create node");
    // The service config below must match the publisher's exactly.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<BigFrame>()
        .history_size(1)
        .subscriber_max_buffer_size(4)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex03a subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex03a subscriber: create subscriber");

    let deadline = Instant::now() + TIMEOUT;
    let mut got_one = false;

    while Instant::now() < deadline {
        // `node.wait(POLL)` sleeps for the cycle while servicing iceoryx2
        // bookkeeping; returning `Err` signals shutdown.
        if node.wait(POLL).is_err() {
            break;
        }
        // Part A only ever publishes one sample, so we deliberately use
        // `if let` (not `while let`) — receive it, print, and exit. The
        // sample borrow is `&BigFrame` directly into the publisher-side
        // SHM page; reading `p.data[0]` traverses NO copy on the data path.
        if let Some(sample) = subscriber.receive().expect("ex03a subscriber: receive") {
            let p: &BigFrame = sample.payload();
            // Subscriber-side virtual address of `data[0]`. Compare with
            // the publisher's printed value — different VAs, same content.
            let addr = (&p.data[0]) as *const u8;
            let marker = p.data[0];
            println!(
                "sub  addr = {addr:p}  marker = 0x{marker:02x}  seq = {}",
                p.seq
            );
            got_one = true;
            break;
            // `sample` is dropped at end of scope, returning the slot to
            // the ring buffer.
        }
    }

    if !got_one {
        eprintln!("ex03a subscriber: timed out waiting for sample");
        return;
    }

    shared::rule();
    println!(
        "different VAs map the same physical SHM page — 1 MiB delivered with NO memcpy on the data path."
    );
}
