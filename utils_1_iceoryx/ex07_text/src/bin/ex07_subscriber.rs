//! Part of `ex07_text` — fixed-capacity UTF-8 text pub/sub. This is the
//! subscriber side and is where the teaching point lives.
//!
//! The payload is [`shared::TextFrame`], a `#[repr(C)] ZeroCopySend`
//! struct that pins its UTF-8 bytes in a fixed `[u8; TEXT_FRAME_CAP]`
//! array — i.e. inline, inside the SHM slot. That has one big
//! consequence for how we decode it:
//!
//!   - OK (zero-copy): borrow `&[u8]` directly out of SHM via
//!     `payload().as_bytes()`, then convert to `&str` with
//!     `str::from_utf8`. The `&str` is a *view* into shared memory; no
//!     allocation, no copy, lifetime tied to the `sample` guard.
//!
//!   - Anti-pattern (forced copy): calling `.to_string()` (or
//!     `String::from_utf8`, or `to_owned()`) on those bytes would
//!     allocate a heap `String` and memcpy the prefix into it. That
//!     defeats the whole reason a fixed-cap payload exists — you
//!     could have used a heap-owning type in the first place.
//!
//! The print line below shows the OK path. The teaching banner at the
//! end of the run repeats the contrast so it lands in the terminal
//! buffer alongside the data.
//!
//! Pairs with `ex07_publisher` over the service name
//! `utils_1_iceoryx/ex07_text`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex07_text --bin ex07_subscriber   # pane 1
//! cargo run -p ex07_text --bin ex07_publisher    # pane 2
//! ```

use core::time::Duration;
use std::str;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::TextFrame;

const SERVICE: &str = "utils_1_iceoryx/ex07_text";
// 100 ms poll = 10 Hz. 5× faster than the 2 Hz publisher, so each
// individual message is observed on its own tick (no batching).
const SUBSCRIBE_CYCLE: Duration = Duration::from_millis(100);
// Outer timeout: ~8 publisher messages at 2 Hz = ~4 s; 10 s leaves
// generous slack for startup, late-attach replay, and tail draining.
const RUN_DURATION: Duration = Duration::from_secs(10);
// Must match the publisher exactly — service config has to agree.
const BUFFER_SIZE: usize = 16;

fn main() {
    shared::section("ex07 subscriber (fixed-capacity text, zero-copy decode)");

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex07 subscriber: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<TextFrame>()
        // history_size(1): receive the last message on attach if the
        // publisher already started — keeps the demo robust to small
        // launch-order jitter.
        .history_size(1)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex07 subscriber: open service");
    let subscriber = service
        .subscriber_builder()
        .create()
        .expect("ex07 subscriber: create subscriber");

    let mut received: u64 = 0;
    let started = Instant::now();
    while started.elapsed() < RUN_DURATION {
        if node.wait(SUBSCRIBE_CYCLE).is_err() {
            break;
        }
        while let Some(sample) = subscriber.receive().expect("ex07 subscriber: receive") {
            // `payload()` returns `&TextFrame` directly into SHM —
            // the struct itself never leaves the shared page.
            let frame: &TextFrame = sample.payload();
            // `as_bytes()` returns a `&[u8]` view of the prefix the
            // publisher actually wrote. The slice points into the
            // same SHM bytes; nothing is allocated here.
            let bytes: &[u8] = frame.as_bytes();
            // `str::from_utf8` reinterprets those bytes as `&str`
            // *in place* — still zero-copy. If decoding fails (e.g.
            // the publisher truncated mid-codepoint despite our
            // safeguards, or a malicious peer wrote garbage) we
            // print the raw byte length so the run is still
            // diagnosable instead of panicking on bad input.
            match str::from_utf8(bytes) {
                Ok(text) => {
                    // `text: &str` is a borrow from SHM. We pass it
                    // straight to the formatter — printing already
                    // copies into stdout's buffer, but the SHM slot
                    // itself is never duplicated into a `String`.
                    println!("sub  seq={:>2}  msg={text:?}", frame.seq);
                }
                Err(e) => {
                    println!(
                        "sub  seq={:>2}  <invalid UTF-8: {} byte(s), {}>",
                        frame.seq,
                        bytes.len(),
                        e
                    );
                }
            }
            received += 1;
            // `sample` (and therefore the borrow `text`) drops at
            // end of iteration, returning the SHM slot to iceoryx2.
        }
    }

    shared::section("ex07 subscriber summary");
    println!("received      : {received}");
    shared::rule();
    println!("teaching:");
    println!("  OK   : str::from_utf8(payload.as_bytes())  -> &str borrows from SHM (zero copy)");
    println!("  AVOID: payload.as_bytes().to_vec() / String::from_utf8(...) / .to_string()");
    println!("         -> heap-allocates and memcpys the prefix out of SHM");
}
