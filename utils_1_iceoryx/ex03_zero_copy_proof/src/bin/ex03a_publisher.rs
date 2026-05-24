//! Part of `ex03_zero_copy_proof` — Part A demonstrates the zero-copy
//! invariant by printing publisher-side and subscriber-side addresses of the
//! same 1 MiB payload and asking the reader to compare them. This binary is
//! the publisher.
//!
//! It publishes a single `BigFrame` (1 MiB) initialised IN PLACE inside the
//! SHM-backed slot returned by `loan_uninit()`, then prints the publisher
//! virtual address of `data[0]` plus a marker byte. Pairs with
//! `ex03a_subscriber`, which prints the subscriber-side virtual address of
//! the same byte. Different virtual addresses pointing at the same physical
//! page is the hallmark of zero-copy SHM IPC.
//!
//! Service name: `utils_1_iceoryx/ex03_partA`. The publisher terminates a
//! short time after sending so the subscriber has a window in which to
//! receive while the SHM mapping is still live.
//!
//! Run manually with:
//! ```text
//! cargo run -p ex03_zero_copy_proof --bin ex03a_subscriber   # in pane 1
//! cargo run -p ex03_zero_copy_proof --bin ex03a_publisher    # in pane 2
//! ```

use core::mem::MaybeUninit;
use core::time::Duration;
use std::thread;

use iceoryx2::prelude::*;
use shared::BigFrame;

const SERVICE: &str = "utils_1_iceoryx/ex03_partA";

fn main() {
    shared::section("ex03a publisher (Part A — addresses)");

    // Subscriber goes first; give it time to attach.
    thread::sleep(Duration::from_millis(800));

    // A Node owns this process's iceoryx2 resources; `ipc::Service` selects
    // the cross-process (shared-memory) backend.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex03a publisher: create node");
    // Pub and sub must agree on the full service config: name, payload type,
    // history, buffer size, overflow strategy. The payload type alone makes
    // this service incompatible with ex01/ex02/ex04 even with a matching name.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .publish_subscribe::<BigFrame>()
        // History 1: if the subscriber attaches slightly after the publisher
        // sends, it can still receive the one frame.
        .history_size(1)
        // Small queue: Part A only ever publishes a single sample.
        .subscriber_max_buffer_size(4)
        .enable_safe_overflow(true)
        .open_or_create()
        .expect("ex03a publisher: open service");
    let publisher = service
        .publisher_builder()
        .create()
        .expect("ex03a publisher: create publisher");

    // ---- IN-PLACE INITIALISATION OF A 1 MiB PAYLOAD --------------------
    //
    // Why we cannot just write `loan_uninit().write_payload(<a fresh BigFrame>)`
    // here, even though that shortcut works fine for ex01's `SensorReading`:
    //
    // (a) Building a `BigFrame` struct literal at the call site — i.e. naming
    //     each field, including `data: [0u8; 1<<20]` — would materialise 1 MiB
    //     of bytes somewhere — most likely on the stack — before they were
    //     moved into the loaned slot. That stack
    //     temporary IS a memcpy, and it is exactly the cost zero-copy IPC
    //     is supposed to eliminate. Worse, `[0u8; 1<<20]` on the stack would
    //     usually blow the default 8 MiB stack budget in debug builds.
    //
    // (b) `payload_mut()` on a `SampleMutUninit<…, MaybeUninit<BigFrame>>`
    //     returns `&mut MaybeUninit<BigFrame>` pointing AT the loaned SHM
    //     slot. Writing through that pointer puts our bytes directly into
    //     shared memory — no intermediate buffer, no memcpy.
    //
    // (c) For a POD payload (`#[repr(C)]`, no padding semantics we care
    //     about, no `Drop`, all-zero bit pattern is valid), `write_bytes`
    //     plus a handful of per-field writes through a raw pointer is
    //     sufficient to fully initialise the value. We do not need to
    //     touch every byte of `data` — `write_bytes(_, 0, _)` already
    //     zeroes the entire struct, including `seq` and `data`.
    //
    // (d) `unsafe { sample.assume_init() }` is the final promotion: we
    //     promise the runtime that every byte of `BigFrame` is now in a
    //     valid state, allowing iceoryx2 to hand the sample to `send()`.
    let mut sample = publisher
        .loan_uninit()
        .expect("ex03a publisher: loan_uninit");
    let uninit: &mut MaybeUninit<BigFrame> = sample.payload_mut();
    let frame_ptr = uninit.as_mut_ptr();
    // SAFETY: BigFrame is repr(C) POD (u64 + [u8; 1 MiB]); the all-zero bit
    // pattern is a valid value, and we hold the only reference to the slot.
    unsafe {
        // Zero the entire struct in one shot. This both initialises every
        // byte (so `assume_init` is sound) and gives the rest of the
        // function a clean canvas to overwrite specific fields on.
        core::ptr::write_bytes(frame_ptr.cast::<u8>(), 0, core::mem::size_of::<BigFrame>());
        // Write the sequence number and a marker byte at `data[0]` so we
        // can recognise this exact sample on the subscriber side.
        (*frame_ptr).seq = 42;
        (*frame_ptr).data[0] = 0xAB;
    }
    // SAFETY: every field of BigFrame was just initialised in place above.
    let sample = unsafe { sample.assume_init() };

    // The address printed here is the *publisher process's* virtual address
    // of `data[0]`. The subscriber will print its own — different — virtual
    // address for the same byte. Both addresses map the same physical page,
    // which is the entire point of Part A.
    let addr = (&sample.payload().data[0]) as *const u8;
    let marker = sample.payload().data[0];
    println!("pub  addr = {addr:p}  marker = 0x{marker:02x}");

    // Publish the slot. After this call the subscriber's next `receive()`
    // can see the sample.
    sample.send().expect("ex03a publisher: send");

    // Hold the SHM mapping alive briefly so the subscriber can receive before
    // we tear down the publisher process. Without this sleep the publisher
    // might exit and free its mapping before the subscriber's poll loop
    // ticks again.
    thread::sleep(Duration::from_millis(500));
}
