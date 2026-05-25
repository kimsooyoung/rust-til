//! Part of `ex07_text` — fixed-capacity UTF-8 text pub/sub.
//!
//! This is the publisher side. It emits a short burst of `TextFrame`
//! messages at 2 Hz — robot-style topic strings like
//! `joint_3/temperature`, `imu/accel`, `lidar/scan`, etc. Each message
//! carries:
//!
//!   - a monotonically increasing `seq`, and
//!   - a UTF-8 payload written through [`shared::TextFrame::set_str`],
//!     which copies the bytes into the fixed `[u8; TEXT_FRAME_CAP]`
//!     in-place inside the loaned SHM slot.
//!
//! Because the payload is a POD `#[repr(C)]` struct with no heap-owning
//! fields, the subscriber can borrow the bytes straight out of shared
//! memory (`&str` via `str::from_utf8(sample.payload().as_bytes())`)
//! without a single allocation. That borrow IS the teaching point for
//! ex07 — see the subscriber for the full story.
//!
//! Service config (must match the subscriber exactly):
//!   - `history_size(1)` — a freshly-attaching subscriber gets the last
//!     published message replayed once, which keeps the demo lively
//!     even if the panes start out of phase.
//!   - `subscriber_max_buffer_size(16)` — comfortably larger than the
//!     ~8-message burst, so nothing is lost to overflow under normal
//!     conditions.
//!   - `enable_safe_overflow(true)` — defensive: if the subscriber
//!     stalls anyway, newest wins and the publisher keeps moving.
//!
//! Pairs with `ex07_subscriber` over the service name
//! `utils_1_iceoryx/ex07_text`.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex07_text --bin ex07_subscriber   # pane 1
//! cargo run -p ex07_text --bin ex07_publisher    # pane 2
//! ```

use core::time::Duration;
use std::thread;

use iceoryx2::prelude::*;
use shared::TextFrame;

const SERVICE: &str = "utils_1_iceoryx/ex07_text";
// 500 ms cycle = 2 Hz. Slow on purpose: the point of ex07 is the
// payload shape (fixed-capacity UTF-8 over SHM), not throughput.
const PUBLISH_CYCLE: Duration = Duration::from_millis(500);
// Comfortably larger than the burst length — no overflow expected.
const BUFFER_SIZE: usize = 16;

// Eight robot-style topic strings. Kept under TEXT_FRAME_CAP (64 B)
// so nothing is silently truncated by `TextFrame::set_str`.
const MESSAGES: &[&str] = &[
    "joint_3/temperature",
    "imu/accel",
    "lidar/scan",
    "joint_1/position",
    "battery/voltage",
    "camera/front/frame",
    "wheel/left/encoder",
    "gripper/force",
];

fn main() {
    shared::section("ex07 publisher (fixed-capacity text)");

    // Subscriber goes first; give it time to attach before the burst.
    thread::sleep(Duration::from_millis(800));

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex07 publisher: create node");
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<TextFrame>()
        // history_size(1): a late-arriving subscriber gets the most
        // recent message replayed, so the demo is not silent if the
        // panes come up slightly out of order.
        .history_size(1)
        .subscriber_max_buffer_size(BUFFER_SIZE)
        // safe_overflow=true: even with a 16-slot buffer for an 8-msg
        // burst there is no reason to ever block the publisher; keep
        // the newest-wins semantics consistent with the rest of the
        // workspace.
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex07 publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex07 publisher: create publisher");

    for (i, msg) in MESSAGES.iter().enumerate() {
        let seq = (i as u64) + 1;

        // `loan_uninit()` reserves a slot in the publisher's SHM ring;
        // the `MaybeUninit<TextFrame>` bytes are uninitialised. We
        // initialise them in place by:
        //   (1) writing a zeroed `TextFrame::default()` into the slot
        //       with `write_payload`, then
        //   (2) mutating the now-initialised `&mut TextFrame` through
        //       `payload_mut()` to stamp `seq` and call `set_str`.
        // This avoids materialising a 76-byte stack temp; the bytes
        // never leave the SHM slot we ultimately publish.
        let sample = publisher
            .loan_uninit()
            .expect("ex07 publisher: loan_uninit");
        let mut sample = sample.write_payload(TextFrame::default());
        {
            let payload: &mut TextFrame = sample.payload_mut();
            payload.seq = seq;
            // set_str copies the UTF-8 bytes directly into the
            // [u8; TEXT_FRAME_CAP] buffer that lives inside the SHM
            // slot — no allocation, no detour through a String.
            payload.set_str(msg).expect("ex07 publisher: set_str");
        }
        sample.send().expect("ex07 publisher: send");

        println!("pub  seq={seq:>2}  msg={msg:?}");

        // `node.wait` instead of `thread::sleep` so any iceoryx2
        // bookkeeping for this Node gets a chance to run.
        if node.wait(PUBLISH_CYCLE).is_err() {
            break;
        }
    }

    println!("\nex07 publisher: published {} messages.", MESSAGES.len());
}
