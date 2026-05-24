//! Shared payload types and helpers for the utils_1_iceoryx workspace.
//!
//! Each example crate depends on this library to keep the `ZeroCopySend`
//! payload layout identical between publisher and subscriber processes.
//!
//! These payloads cross process boundaries via iceoryx2 shared memory, so the
//! `ZeroCopySend` constraint is load-bearing: no heap pointers, no `Drop`, no
//! references — only fixed-size POD fields. Any indirection (`Vec`, `String`,
//! `Box`, `Rc`, `&T`) would dangle the instant another process maps the page.
//!
//! ## Why a separate crate
//! iceoryx2 services are typed by their payload struct, and the publisher and
//! subscriber processes must agree byte-for-byte on the layout. If you defined
//! the payload twice — once in the publisher binary and once in the subscriber
//! binary — a stray field addition on one side would silently produce undefined
//! behaviour at the SHM boundary. Centralising the definitions here eliminates
//! that drift entirely.

use iceoryx2::prelude::*;

/// Small IMU-style reading carried by `ex01`, `ex02`, and `ex04`.
///
/// The struct is `#[repr(C)]` and contains only fixed-size scalar fields, which
/// is what makes it eligible for `ZeroCopySend`: the bytes can be memory-mapped
/// straight into another process without any pointer fix-up.
///
/// `nanos` is a publisher-side timestamp captured immediately before `send()`.
/// For cross-process latency measurement, stamp it with [`epoch_ns`] (wall-clock
/// nanoseconds since `UNIX_EPOCH`) so the subscriber can subtract its own
/// [`epoch_ns`] reading and recover the real transit time. Per-process
/// `Instant::now()` values must NOT be used here: each process anchors `Instant`
/// to its own program-start, so a publisher-stamped `Instant` and a
/// subscriber-read `Instant` are not comparable across the SHM boundary.
///
/// `Default` and `Copy` are derived so that the convenience `write_payload`
/// shortcut — which moves a fully-formed value into the loaned SHM slot — works
/// ergonomically. For a 40-byte struct the compiler is free to elide any stack
/// temp, and even if it cannot, the cost is negligible. Contrast this with
/// [`BigFrame`], which deliberately omits both impls.
///
/// # Example
/// ```
/// use shared::SensorReading;
/// let mut r = SensorReading::default();
/// r.seq = 1;
/// r.x = 0.5;
/// ```
#[derive(Debug, Default, Copy, Clone, ZeroCopySend)]
#[repr(C)]
pub struct SensorReading {
    pub seq: u64,
    pub nanos: u64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// 1 MiB payload used by ex03 to make memcpy cost observable.
///
/// Deliberately no `Default` or `Copy` impl: constructing this on the stack
/// would silently materialise a 1 MiB temporary, which is precisely the cost
/// zero-copy IPC is supposed to avoid. The absence of `Default` is a tripwire
/// — it forces publishers to obtain a slot directly from iceoryx2's shared
/// memory ring via `publisher.loan_uninit()` and initialise the bytes in
/// place through `payload_mut()`, after which `unsafe { assume_init() }`
/// promotes the slot to a fully-initialised `SampleMut`.
///
/// See `ex03a_publisher.rs` and `ex03b_publisher.rs` for the canonical
/// in-place initialisation pattern; see `ex03c_notes.rs` for the narrative
/// around why heap-owning fields (`Vec`, `String`, `Box`, …) are rejected by
/// the compiler in `ZeroCopySend` types.
///
/// # Example
/// ```ignore
/// // Inside a publisher loop — pseudo-code, see ex03a/ex03b for the real thing.
/// let mut sample = publisher.loan_uninit()?;
/// let uninit = sample.payload_mut(); // &mut MaybeUninit<BigFrame> into SHM
/// // ... write each field through the raw pointer ...
/// let sample = unsafe { sample.assume_init() };
/// sample.send()?;
/// ```
#[derive(Debug, ZeroCopySend)]
#[repr(C)]
pub struct BigFrame {
    pub seq: u64,
    pub data: [u8; 1 << 20],
}

/// Size of a [`BigFrame`] in bytes — exported so callers can do throughput math
/// without re-deriving the constant from `1 << 20`.
pub const BIG_FRAME_BYTES: usize = core::mem::size_of::<BigFrame>();

/// Section banner — used by every binary's startup line so tmux panes are easy
/// to identify at a glance.
pub fn section(title: &str) {
    println!("\n=== {title} ===\n");
}

/// 60-dash horizontal rule, for separating summary blocks inside a binary's
/// output.
pub fn rule() {
    println!("{}", "-".repeat(60));
}

/// Wall-clock nanoseconds since `UNIX_EPOCH`.
///
/// Use this when timestamping data that crosses a process boundary — e.g.
/// stamping a payload at publisher-side `send()` time and reading it again
/// at subscriber-side `receive()` time to compute end-to-end latency.
///
/// Why not `Instant::now()`? `Instant` is an *opaque per-process anchor* —
/// each process picks its own zero point at program start, so two
/// `Instant`s from two different processes are not comparable; subtracting
/// one from the other returns `(actual delay) + (constant cross-process
/// startup offset)`. `SystemTime::now()` reads `CLOCK_REALTIME` which is
/// shared by every process on the host, so the offset term disappears.
///
/// `CLOCK_REALTIME` can jump (NTP, leap-second smear). For short demo
/// windows this is irrelevant; for production latency tracking prefer a
/// monotonic shared clock such as `clock_gettime(CLOCK_MONOTONIC)` exposed
/// via `libc`.
///
/// # Example
/// ```ignore
/// // Publisher:
/// payload.nanos = shared::epoch_ns();
/// sample.send().unwrap();
///
/// // Subscriber:
/// let now = shared::epoch_ns();
/// let latency_ns = now.saturating_sub(payload.nanos);
/// ```
pub fn epoch_ns() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before UNIX_EPOCH")
        .as_nanos() as u64
}
