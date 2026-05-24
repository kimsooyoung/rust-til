//! Part of `ex03_zero_copy_proof` — Part C standalone narrative + live demos.
//! No iceoryx2 service is opened: this binary keeps the explanation of the
//! two ways zero-copy breaks in practice (failure mode 1, failure mode 2,
//! rule of thumb) and *augments* each with a runnable in-process
//! demonstration so the reader can see the underlying mechanics without
//! standing up a publisher / subscriber pair.
//!
//! What runs:
//!
//!   - Demo 1a — `size_of` / `align_of` for the two valid SHM payload types
//!     in `shared` (`SensorReading`, `BigFrame`), proving they are
//!     self-contained POD blobs.
//!   - Demo 1b — constructs a `Vec<u8>` and prints its `(ptr, len, cap)`
//!     handle, showing the heap pointer that would dangle the moment a
//!     second process mapped the SHM page. The `ZeroCopySend` derive
//!     rejects payloads containing `Vec` for exactly this reason; this
//!     demo only inspects a normal `Vec`, it does NOT try to derive
//!     `ZeroCopySend` on one.
//!   - Demo 2 — a single 1 MiB `BigFrame` is heap-allocated in place
//!     (mirroring the `loan_uninit` + `assume_init` dance in
//!     `ex03b_publisher`), then N = 200 iterations measure the cost of
//!     `payload().seq` versus `payload().data.to_vec()` with `Instant` +
//!     `black_box`. This is the same workload the two `ex03b` subscriber
//!     panes run across processes — here it isolates just the memcpy cost.
//!   - Demo 3 — annotated pseudo-code for the canonical good receive
//!     pattern, plus a tiny `consume_good(&BigFrame)` function showing the
//!     same shape against an in-process buffer.
//!
//! Run with `cargo run -p ex03_zero_copy_proof --bin ex03c_notes`; the
//! workspace `justfile` also wires it into `just run_ex03c`.

use core::mem::MaybeUninit;
use std::time::Instant;

use shared::{BIG_FRAME_BYTES, BigFrame, SensorReading};

/// Number of iterations for Demo 2 — matches `ex03b`'s N so the
/// per-sample cost prints here are directly comparable to the wall-time
/// numbers the cross-process subscribers report.
const N: u32 = 200;

fn main() {
    shared::section("ex03c — when zero-copy breaks");

    // === Failure mode 1: the type-system tripwire ===
    //
    // ZeroCopySend types must be safe to map into another process's address
    // space, which means they cannot embed any pointer that is meaningful
    // only in the publisher's address space.
    println!("1. ZeroCopySend payloads cannot contain Vec / String / Box / Rc / &T.");
    println!("   The compiler rejects them — for example, this does NOT compile:");
    println!();
    println!("       #[derive(ZeroCopySend)]");
    println!("       #[repr(C)]");
    println!("       struct Bad {{ v: Vec<u8> }}   // Vec is a (ptr, len, cap) into the heap");
    println!();
    println!("   Reason: the inner heap pointer would be a dangling address the moment another");
    println!("   process maps the shared page. Heap-owning fields cannot live in shared memory.");
    println!();

    demo_1a_valid_payloads();
    demo_1b_vec_handle();

    shared::rule();

    // === Failure mode 2: the runtime trap ===
    //
    // The compiler cannot help here — the payload type is fine, the
    // receive-side code is what introduces the copy.
    println!("2. On the receive side, calling .to_vec() / .clone() / pushing samples into a");
    println!("   Vec<MyPayload> defeats zero-copy — each call re-introduces a heap allocation");
    println!("   AND a memcpy of the entire payload.");
    println!();
    println!("   Part B's two panes measured this directly: identical workload, the only");
    println!("   difference being a `.to_vec()` call per receive, produced a measurable");
    println!("   throughput cliff.");
    println!();

    demo_2_receive_copy_cost();

    shared::rule();

    // === Punch line: the receive pattern that keeps zero-copy honest ===
    println!("Rule of thumb: read fields directly from `sample.payload()` and let `sample`");
    println!("drop when you're done. The SHM slot is returned to the pool without any memcpy.");
    println!();

    demo_3_good_pattern();
}

/// Demo 1a — proves the two `shared` payload types are valid `ZeroCopySend`
/// candidates: fixed size, fixed alignment, no embedded indirection. We
/// print `size_of` / `align_of` for both and construct a `SensorReading`
/// on the stack to show it is just a 40-byte POD blob.
fn demo_1a_valid_payloads() {
    println!("Demo 1a — what *is* allowed as a ZeroCopySend payload:");
    println!(
        "  SensorReading: size_of = {} B   align_of = {} B",
        core::mem::size_of::<SensorReading>(),
        core::mem::align_of::<SensorReading>()
    );
    println!(
        "  BigFrame:      size_of = {} B   align_of = {} B",
        core::mem::size_of::<BigFrame>(),
        core::mem::align_of::<BigFrame>()
    );

    // SensorReading has Default + Copy, so constructing one on the stack
    // is cheap and idiomatic — this is the contrast with BigFrame in
    // Demo 2 below. Struct-update syntax keeps clippy's
    // `field_reassign_with_default` happy without forcing us to spell
    // every field out by hand.
    let r = SensorReading {
        seq: 42,
        x: 1.0,
        ..SensorReading::default()
    };
    println!(
        "  built `SensorReading {{ seq: {}, x: {:.1}, .. }}` on the stack at address {:p}",
        r.seq, r.x, &r
    );
    println!(
        "  -> every byte is self-contained; mapping this struct into another process's SHM is trivially safe."
    );
    println!();
}

/// Demo 1b — shows *why* a `Vec<u8>` field would dangle across process
/// boundaries. We DO NOT derive `ZeroCopySend` on a `Vec`-bearing struct
/// here (that would not compile and is exactly what failure mode 1 is
/// about). Instead we construct a plain `Vec<u8>`, print its
/// `(ptr, len, cap)` handle, and explain what each component would mean
/// to a second process that mapped the same SHM page.
fn demo_1b_vec_handle() {
    println!("Demo 1b — why a Vec<u8> would dangle across the SHM boundary:");
    let v: Vec<u8> = vec![0xAA; 16];
    println!(
        "  let v: Vec<u8> = vec![0xAA; 16]   ->   ptr = {:p}   len = {}   cap = {}",
        v.as_ptr(),
        v.len(),
        v.capacity()
    );
    println!(
        "  - the (ptr, len, cap) handle is itself only {} B and *would* fit on an SHM page,",
        core::mem::size_of::<Vec<u8>>()
    );
    println!("  - but `ptr` is an address in THIS process's heap allocator,");
    println!(
        "  - a second process that mapped that page would see the same numeric address pointing"
    );
    println!(
        "    into ITS OWN unrelated heap (or, more likely, unmapped memory) — use-after-free."
    );
    println!(
        "  - the `ZeroCopySend` derive rejects `Vec` / `String` / `Box` / `&T` fields at compile"
    );
    println!("    time so this class of bug cannot reach a running publisher.");
    println!();
}

/// Demo 2 — micro-benchmark of the receive-side copy cost, isolated from
/// iceoryx2. One 1 MiB `BigFrame` is heap-allocated in place (mirroring
/// the canonical `publisher.loan_uninit()` + write-through-`MaybeUninit`
/// + `assume_init()` dance), then we run `N` iterations of:
///
///   - Path A — read `frame.seq` only, no copy
///   - Path B — `frame.data.to_vec()`, allocates + memcpys 1 MiB
///
/// `std::hint::black_box` stops the optimiser from eliding either path
/// (without it Path A would compile away to nothing and Path B would
/// have its `Vec` dropped before allocation).
fn demo_2_receive_copy_cost() {
    println!(
        "Demo 2 — receive-side copy cost in-process (no iceoryx2, just measures the memcpy):"
    );

    // --- Allocate one BigFrame on the heap, init in place ---
    //
    // BigFrame deliberately omits `Default` and `Copy` so callers cannot
    // accidentally materialise a 1 MiB stack temporary. The canonical
    // workaround inside iceoryx2 is `publisher.loan_uninit()` + write
    // through `&mut MaybeUninit<BigFrame>` + `assume_init()`. Without
    // iceoryx2 we get the same effect from `Box::new_uninit()` (which
    // allocates straight on the heap, never on the stack) and the same
    // raw-pointer init pattern as `ex03b_publisher`.
    let frame: Box<BigFrame> = {
        let mut uninit: Box<MaybeUninit<BigFrame>> = Box::new_uninit();
        let p: *mut BigFrame = uninit.as_mut_ptr();
        // SAFETY: `BigFrame` is `#[repr(C)]` POD (one `u64` followed by a
        // byte array); the all-zero bit pattern is valid for every
        // field. After `write_bytes` the entire struct is initialised,
        // so dereferencing `p` to overwrite `seq` is sound.
        unsafe {
            core::ptr::write_bytes(p.cast::<u8>(), 0u8, BIG_FRAME_BYTES);
            (*p).seq = 1;
            // SAFETY: every field of the `BigFrame` behind this Box was
            // just initialised by the `write_bytes` above (plus the
            // explicit `seq` write).
            uninit.assume_init()
        }
    };

    // --- Path A: zero-copy read ---
    let t0 = Instant::now();
    for _ in 0..N {
        // Same shape as `ex03b_subscriber_zero_copy`: touch one field
        // through the borrow, no allocation, no second touch of `data`.
        std::hint::black_box(frame.seq);
    }
    let zero_copy = t0.elapsed();

    // --- Path B: forced copy ---
    let t0 = Instant::now();
    for _ in 0..N {
        // Same shape as `ex03b_subscriber_forced_copy`: heap-allocate a
        // fresh 1 MiB `Vec<u8>` and memcpy `data` into it. The owned
        // `Vec` is dropped immediately when this scope ends.
        let _owned: Vec<u8> = std::hint::black_box(frame.data.to_vec());
    }
    let forced_copy = t0.elapsed();

    let zc_us = zero_copy.as_secs_f64() * 1e6;
    let fc_us = forced_copy.as_secs_f64() * 1e6;
    // Guard against the zero-copy path measuring as 0 ns on very fast
    // machines (the loop is ~N register loads). f64::MIN_POSITIVE keeps
    // the ratio finite and obviously huge rather than NaN / Inf.
    let ratio = fc_us / zc_us.max(f64::MIN_POSITIVE);

    println!(
        "  buffer: 1 BigFrame ({BIG_FRAME_BYTES} B) initialised in place on the heap, N = {N} iterations"
    );
    println!("  Path A — read frame.seq only:           {zc_us:>10.3} µs total");
    println!("  Path B — frame.data.to_vec():           {fc_us:>10.3} µs total");
    println!("  Path B / Path A ratio:                  {ratio:>10.0}x");
    println!(
        "  (Part B reproduces this delta *across processes* via iceoryx2; the IPC overhead is"
    );
    println!(
        "   identical in both arms, so the throughput gap there is exactly this memcpy cost.)"
    );
    println!();
}

/// Demo 3 — print the annotated good receive pattern and exercise it
/// against the in-process `BigFrame`. The pseudo-code is what `ex03b`'s
/// zero-copy subscriber actually does; `consume_good` shows the same
/// borrow-only shape so the reader can see no allocation happens.
fn demo_3_good_pattern() {
    println!("Demo 3 — annotated good receive pattern:");
    println!();
    println!("    while let Some(sample) = subscriber.receive()? {{");
    println!("        let payload: &BigFrame = sample.payload();   // borrow points into SHM");
    println!(
        "        consume(payload);                              // touch only the fields you need"
    );
    println!(
        "        // `sample` drops here -> slot is returned to the publisher's ring, no memcpy"
    );
    println!("    }}");
    println!();

    // Re-do the in-place init from Demo 2 so this function is independent
    // — useful if a reader wants to comment out Demo 2 and still see
    // Demo 3 work standalone.
    let frame: Box<BigFrame> = {
        let mut uninit: Box<MaybeUninit<BigFrame>> = Box::new_uninit();
        let p: *mut BigFrame = uninit.as_mut_ptr();
        // SAFETY: same justification as `demo_2_receive_copy_cost`.
        unsafe {
            core::ptr::write_bytes(p.cast::<u8>(), 0u8, BIG_FRAME_BYTES);
            (*p).seq = 7;
            uninit.assume_init()
        }
    };

    let observed = consume_good(&frame);
    println!("  simulated consume_good(&BigFrame) -> read seq via borrow: {observed}");
    println!("  -> no allocation, no memcpy, no ownership transfer.");
}

/// Mirror of the zero-copy receive body, applied to an in-process
/// `&BigFrame` instead of an iceoryx2 `sample.payload()`. The call site
/// shape is intentionally identical: read one field through the borrow,
/// never touch the 1 MiB `data` array, never call `.to_vec()` /
/// `.clone()`. `std::hint::black_box` keeps the load from being elided.
fn consume_good(frame: &BigFrame) -> u64 {
    std::hint::black_box(frame.seq)
}
