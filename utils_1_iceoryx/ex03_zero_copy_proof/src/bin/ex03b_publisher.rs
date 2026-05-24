//! Part of `ex03_zero_copy_proof` — Part B turns the zero-copy invariant into
//! a *measurement*: publish N = 200 BigFrames (1 MiB each) as fast as
//! possible, then compare two subscribers that differ only in whether they
//! call `.to_vec()` on the payload.
//!
//! This binary is the publisher. It loans an SHM slot for each frame,
//! initialises it IN PLACE (never on the stack), and sends. The two paired
//! subscribers are:
//!
//!   - `ex03b_subscriber_zero_copy`   — reads one byte directly from SHM
//!   - `ex03b_subscriber_forced_copy` — calls `.to_vec()` per frame
//!
//! Both report wall time + MiB/s, so the throughput delta between them
//! quantifies the cost of breaking zero-copy at the receive site.
//!
//! Service name: `utils_1_iceoryx/ex03_partB`. `safe_overflow=false` is
//! deliberate: we want the publisher to wait (rather than silently drop
//! samples) so the two subscribers see exactly the same N frames and the
//! comparison is apples-to-apples.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex03_zero_copy_proof --bin ex03b_subscriber_zero_copy     # pane 1
//! cargo run -p ex03_zero_copy_proof --bin ex03b_subscriber_forced_copy   # pane 2
//! cargo run -p ex03_zero_copy_proof --bin ex03b_publisher                # pane 3
//! ```

use core::mem::MaybeUninit;
use core::time::Duration;
use std::thread;

use iceoryx2::prelude::*;
use shared::BigFrame;

const SERVICE: &str = "utils_1_iceoryx/ex03_partB";
const N: u64 = 200;

fn main() {
    shared::section("ex03b publisher (Part B — throughput)");

    // Subscribers go first; give them time to attach.
    thread::sleep(Duration::from_millis(800));

    // Standard Node + cross-process service setup.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex03b publisher: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<BigFrame>()
        // history_size(0): late joiners do not replay older frames. We
        // assume both subscribers attach before the publisher starts.
        .history_size(0)
        // 256-slot per-subscriber queue. Combined with `safe_overflow=false`
        // this gives plenty of room for receivers to fall transiently
        // behind before back-pressure kicks in.
        .subscriber_max_buffer_size(256)
        // safe_overflow=false: if any subscriber's queue is full,
        // `publisher.loan_uninit()` returns an error rather than silently
        // overwriting the oldest queued sample. We use this to GUARANTEE
        // that both subscribers see all N frames, so the zero-copy vs
        // forced-copy throughput numbers are directly comparable.
        .enable_safe_overflow(false)
        // Two subscribers (zero-copy + forced-copy) plus headroom.
        .max_subscribers(4)
        .open_or_create()
        .expect("ex03b publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex03b publisher: create publisher");

    for seq in 1..=N {
        // Spin until a SHM slot is available. With `safe_overflow=false`,
        // the publisher must wait for the subscribers to drop returned
        // chunks (which releases slots back to the publisher's ring).
        // `thread::yield_now()` is enough back-off here because the
        // subscribers are draining as fast as they can.
        loop {
            match publisher.loan_uninit() {
                Ok(mut sample) => {
                    // ---- IN-PLACE INITIALISATION OF A 1 MiB PAYLOAD ----
                    //
                    // Same pattern as ex03a_publisher (see that file for
                    // the long-form explanation). Briefly: `payload_mut()`
                    // hands us `&mut MaybeUninit<BigFrame>` pointing AT
                    // the SHM-backed slot. Building a `BigFrame` on the
                    // stack first and moving it in would defeat the
                    // zero-copy lesson and probably blow the stack budget.
                    // `write_bytes` zeroes the whole struct, then we
                    // overwrite the one field we care about (`seq`).
                    let uninit: &mut MaybeUninit<BigFrame> = sample.payload_mut();
                    let frame_ptr = uninit.as_mut_ptr();
                    // SAFETY: BigFrame is repr(C) POD; zeroing is a valid bit
                    // pattern. We hold the only reference to the slot.
                    unsafe {
                        core::ptr::write_bytes(
                            frame_ptr.cast::<u8>(),
                            0,
                            core::mem::size_of::<BigFrame>(),
                        );
                        (*frame_ptr).seq = seq;
                    }
                    // SAFETY: every field of BigFrame was just initialised.
                    let sample = unsafe { sample.assume_init() };
                    // `send()` publishes the slot and returns its ownership
                    // to iceoryx2's internal bookkeeping.
                    sample.send().expect("ex03b publisher: send");
                    break;
                }
                // All subscriber queues are full — yield and retry. With
                // `safe_overflow=false` this is the entire mechanism that
                // makes the publisher wait for the slowest consumer.
                Err(_) => thread::yield_now(),
            }
        }
    }

    println!("pub  sent N={N} BigFrames (1 MiB each) — {N} MiB nominal");

    // Hold the SHM mapping alive so late receives can complete. If the
    // publisher exited the instant after the last `send()`, a subscriber
    // that had not yet polled the final samples could miss them.
    thread::sleep(Duration::from_millis(500));
}
