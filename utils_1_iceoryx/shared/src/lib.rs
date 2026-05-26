//! Shared payload types and helpers for the utils_1_iceoryx workspace.
//!
//! Each example crate — `ex01` through `ex09`, spanning plain pub/sub,
//! zero-copy proofs, loss accounting, request/response services, and
//! iceoryx2 configuration-file loading — depends on this library to keep
//! the `ZeroCopySend` payload layout identical between every process that
//! touches the same SHM page (publisher and subscriber, or, for `ex08`,
//! requester and responder; `ex09` reuses [`SensorReading`] over a
//! pub/sub service whose SHM placement comes from
//! `utils_1_iceoryx/config/iceoryx2.toml`).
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

/// Small IMU-style reading carried by `ex01`, `ex02`, `ex04`, and `ex09`.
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

/// Maximum byte capacity for a [`TextFrame`] payload.
///
/// Sized small (64 B) on purpose — `ex07` uses [`TextFrame`] for short
/// command-style messages where the fixed-cap envelope makes the SHM slot
/// layout trivially predictable. Bumping this constant changes the
/// on-the-wire layout via the surrounding `#[repr(C)]` struct, so every
/// publisher and subscriber in the workspace must be rebuilt in lockstep
/// for the new size to be safe.
pub const TEXT_FRAME_CAP: usize = 64;

/// Fixed-capacity UTF-8 text payload used by `ex07` for command/log-style
/// pub/sub.
///
/// Unlike [`BigFrame`], the bytes here are small enough (~76 B total) that
/// `Default` + `Copy` are derived without meaningfully undermining the
/// zero-copy story: callers can either `loan_uninit()` and write the slot
/// in place, or build a value on the stack and hand it to `write_payload`
/// — for a struct this size the compiler is free to elide the temporary.
///
/// The struct stores raw `bytes` plus an explicit `len` so the wire
/// footprint is constant while the consumer only decodes the prefix the
/// publisher actually wrote. Trailing bytes past `len` are undefined
/// padding; never expose them to a UTF-8 decoder.
///
/// # Layout caveat
/// `bytes` is exactly [`TEXT_FRAME_CAP`] bytes. Because the constant is
/// baked into the `#[repr(C)]` layout, changing it requires a coordinated
/// rebuild of every binary in the workspace — see the warning on
/// [`TEXT_FRAME_CAP`] itself.
///
/// # Example
/// ```
/// use shared::TextFrame;
/// let mut frame = TextFrame::default();
/// frame.set_str("hello world").unwrap();
/// assert_eq!(frame.as_bytes(), b"hello world");
/// ```
#[derive(Debug, Copy, Clone, ZeroCopySend)]
#[repr(C)]
pub struct TextFrame {
    pub seq: u64,
    pub len: u32,
    pub bytes: [u8; TEXT_FRAME_CAP],
}

// Hand-rolled because `std`'s `Default` for `[T; N]` is only blanket-implemented
// up to `N == 32` on the toolchain this workspace targets, so `derive(Default)`
// on a struct holding `[u8; 64]` does not compile. Equivalent to what the
// derive would produce: every field zeroed.
impl Default for TextFrame {
    fn default() -> Self {
        Self {
            seq: 0,
            len: 0,
            bytes: [0; TEXT_FRAME_CAP],
        }
    }
}

impl TextFrame {
    /// Write `s` into the frame, truncating silently at the nearest UTF-8
    /// char boundary if it would overflow the fixed [`TEXT_FRAME_CAP`].
    ///
    /// Silent truncation mirrors how typical fixed-capacity text buffers
    /// behave (`strncpy`, ring-buffer log lines, etc.) — callers that need
    /// to *detect* truncation should compare `s.len()` against
    /// [`TEXT_FRAME_CAP`] before calling. Stepping back to a char boundary
    /// guarantees the resulting prefix is still valid UTF-8, which matters
    /// because the subscriber will typically hand the bytes straight to
    /// `str::from_utf8`.
    ///
    /// # Errors
    /// Returns `Err(())` if `s` is empty. The error variant is `()` rather
    /// than a richer enum because there is exactly one failure mode and no
    /// extra context to convey — promoting it to a `thiserror`-backed
    /// custom type would be cargo-cult for a tutorial payload.
    #[allow(clippy::result_unit_err)]
    pub fn set_str(&mut self, s: &str) -> Result<(), ()> {
        if s.is_empty() {
            return Err(());
        }
        let bytes = s.as_bytes();
        let mut n = bytes.len().min(TEXT_FRAME_CAP);
        while n > 0 && !s.is_char_boundary(n) {
            n -= 1;
        }
        self.bytes[..n].copy_from_slice(&bytes[..n]);
        self.len = n as u32;
        Ok(())
    }

    /// Borrow the active byte prefix written by [`set_str`](Self::set_str).
    ///
    /// `len` is clamped to [`TEXT_FRAME_CAP`] before slicing so that a
    /// corrupt or over-large length on the wire — e.g. from a publisher
    /// built against a different value of the constant — degrades to a
    /// short read instead of a panic.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        let n = (self.len as usize).min(TEXT_FRAME_CAP);
        &self.bytes[..n]
    }
}

/// Request payload for the gain-lookup RPC in `ex08`.
///
/// A single `u32` keeps the request leg of the round-trip effectively
/// free, which is exactly what you want when the interesting cost is on
/// the responder side. A production responder would validate `channel`
/// against its hardware range and refuse out-of-bounds queries.
#[derive(Debug, Default, Copy, Clone, ZeroCopySend)]
#[repr(C)]
pub struct GetGainRequest {
    pub channel: u32,
}

/// Response payload for the gain-lookup RPC in `ex08`.
///
/// `ok` is the success flag; `gain` is meaningful only when `ok == true`.
/// Splitting the success bit out as a sibling field — rather than encoding
/// it into a sentinel value of `gain` — keeps the wire format honest about
/// "no data" without losing any of the f64 range to magic numbers.
///
/// Under `#[repr(C)]` the `bool` + `f64` layout produces 7 bytes of padding
/// between the two fields so that `gain` lands on its natural 8-byte
/// alignment. That padding is identical for every consumer of this crate,
/// so it is transparent across the SHM boundary; `Default` zero-initialises
/// both the fields and the padding, which is what callers and the iceoryx2
/// machinery expect.
#[derive(Debug, Default, Copy, Clone, ZeroCopySend)]
#[repr(C)]
pub struct GetGainResponse {
    pub ok: bool,
    pub gain: f64,
}
