//! GPU monitoring backend.
//!
//! This module abstracts "read the current GPU utilization" behind the
//! [`GpuBackend`] trait so the rest of the capstone never touches
//! platform-specific FFI. Call [`detect`] once at startup to obtain a boxed
//! backend, then poll [`GpuBackend::sample`] on each tick.
//!
//! ## macOS (Apple Silicon) implementation
//!
//! On macOS the real backend reads the I/O Kit registry. Apple's GPU driver
//! publishes a service of class **`IOAccelerator`** whose properties contain a
//! **`PerformanceStatistics`** sub-dictionary. That dictionary carries live
//! counters — crucially a GPU-utilization percentage and (often) in-use video
//! memory. These properties are **user-readable**: no `sudo`, no
//! `powermetrics`, and no private `IOReport` subscription is required, which is
//! exactly why this path was chosen over those alternatives.
//!
//! Different GPU families spell the utilization key differently, so the reader
//! tries, in order:
//!
//! 1. `"Device Utilization %"`  (Apple Silicon integrated GPUs)
//! 2. `"Device Utilization"`
//! 3. `"GPU Activity(%)"`       (older / discrete parts)
//!
//! and uses whichever exists as a `CFNumber`. VRAM, when present, is read from
//! `"In use system memory"` (falling back to `"Alloc system memory"`).
//!
//! There can be more than one `IOAccelerator` service (e.g. a laptop with both
//! integrated and discrete GPUs), so detection **iterates** all matches and
//! picks the first that actually exposes a utilization key.
//!
//! ## Other platforms
//!
//! On Linux/Windows there is no IOKit, so [`detect`] returns a [`NullGpu`]:
//! `sample()` always yields `None` and `name()` reports that no backend is
//! available. The macOS-only FFI crates are gated out of the build entirely,
//! so this module still compiles cleanly off-macOS.

/// A single GPU measurement captured at one tick.
///
/// Fields use the units documented below; missing optional data is `None`
/// rather than a sentinel value.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuSample {
    /// GPU utilization as a percentage in the closed range `0.0..=100.0`.
    ///
    /// The raw counter is clamped into this range before being stored, so
    /// callers never need to re-validate it.
    pub utilization_pct: f64,

    /// Video memory currently in use, in **bytes**, if the driver reports it.
    ///
    /// Sourced from the `PerformanceStatistics` `"In use system memory"` key
    /// (or `"Alloc system memory"`). `None` when neither key is present.
    pub vram_in_use_bytes: Option<u64>,

    /// Human-readable accelerator name, if cheaply available from the same
    /// properties dictionary (the I/O Kit `"IOClass"` / service name). `None`
    /// when it could not be read.
    pub name: Option<String>,
}

/// A source of live GPU statistics.
///
/// Implementors are expected to be cheap to poll on a UI tick (tens of hertz).
/// `sample` must never panic; on any transient failure it returns `None`.
pub trait GpuBackend {
    /// Human-readable backend/vendor name (e.g. `"Apple integrated GPU"`).
    fn name(&self) -> &str;

    /// Sample current GPU stats; `None` if unavailable this tick.
    ///
    /// A `None` is not fatal — the counter may simply be momentarily absent —
    /// so callers should keep polling rather than tearing the backend down.
    fn sample(&mut self) -> Option<GpuSample>;
}

/// Fallback backend used when no real GPU telemetry source is available.
///
/// Returned by [`detect`] on non-macOS platforms, and on macOS only if no
/// `IOAccelerator` service exposing a utilization key could be found.
#[derive(Debug, Default)]
pub struct NullGpu;

impl GpuBackend for NullGpu {
    fn name(&self) -> &str {
        "no GPU backend"
    }

    fn sample(&mut self) -> Option<GpuSample> {
        None
    }
}

#[cfg(target_os = "macos")]
pub use macos::detect;

#[cfg(not(target_os = "macos"))]
pub use other::detect;

#[cfg(not(target_os = "macos"))]
mod other {
    use super::{GpuBackend, NullGpu};

    /// Detect a GPU backend.
    ///
    /// On non-macOS platforms there is no supported telemetry source, so this
    /// always yields a [`NullGpu`].
    pub fn detect() -> Box<dyn GpuBackend> {
        Box::new(NullGpu)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    //! Apple-Silicon IOKit/CoreFoundation backend.
    //!
    //! ### Memory ownership
    //!
    //! Two distinct ownership disciplines are in play and must not be confused:
    //!
    //! * **Mach `io_object_t` handles** (the matched service and the iterator)
    //!   are *not* Core Foundation objects. Each must be released exactly once
    //!   with [`IOObjectRelease`]. We release every service handle returned by
    //!   `IOIteratorNext` before the next iteration, and release the iterator
    //!   when the scan ends.
    //! * **Core Foundation objects** are managed by the safe `core-foundation`
    //!   wrappers. The properties dictionary comes back from
    //!   `IORegistryEntryCreateCFProperties` under the *create rule* (we own a
    //!   +1 ref), so it is adopted with [`wrap_under_create_rule`] and dropped
    //!   automatically. Values fetched out of a dictionary with `find` are
    //!   borrowed under the *get rule* and are adopted with
    //!   `wrap_under_get_rule` (a +1 retain that the wrapper balances on drop)
    //!   — never `CFRelease`d by hand.
    //!
    //! [`IOObjectRelease`]: io_kit_sys::IOObjectRelease
    //! [`wrap_under_create_rule`]: core_foundation::base::TCFType::wrap_under_create_rule

    use std::ffi::CString;
    use std::os::raw::c_void;
    use std::ptr;

    use core_foundation::base::{CFType, TCFType, ToVoid};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_foundation_sys::base::CFTypeRef;
    use core_foundation_sys::dictionary::CFMutableDictionaryRef;

    use io_kit_sys::types::{io_iterator_t, io_object_t};
    use io_kit_sys::{
        IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperties,
        IOServiceGetMatchingServices, IOServiceMatching, kIOMasterPortDefault,
    };
    use mach2::kern_return::KERN_SUCCESS;

    use super::{GpuBackend, GpuSample, NullGpu};

    /// The I/O Kit class whose registry properties expose GPU counters.
    const ACCELERATOR_CLASS: &str = "IOAccelerator";

    /// Utilization keys to try inside `PerformanceStatistics`, most-specific
    /// first. See the module-level docs for why the order matters.
    const UTILIZATION_KEYS: [&str; 3] = [
        "Device Utilization %",
        "Device Utilization",
        "GPU Activity(%)",
    ];

    /// VRAM-in-use keys to try inside `PerformanceStatistics`.
    const VRAM_KEYS: [&str; 2] = ["In use system memory", "Alloc system memory"];

    /// Detect a GPU backend.
    ///
    /// Scans every `IOAccelerator` service and, if one exposes a utilization
    /// key (see [`UTILIZATION_KEYS`]), returns an [`AppleGpu`] reader for it.
    /// If no such service exists, falls back to [`NullGpu`] so the rest of the
    /// app behaves identically to a non-macOS host.
    pub fn detect() -> Box<dyn GpuBackend> {
        match AppleGpu::new() {
            Some(gpu) => Box::new(gpu),
            None => Box::new(NullGpu),
        }
    }

    /// IOKit-backed reader for an Apple GPU.
    ///
    /// ### Caching trade-off
    ///
    /// We deliberately **re-resolve** the accelerator service on every
    /// [`sample`](GpuBackend::sample) rather than caching an `io_object_t`.
    /// The registry lookup is cheap relative to a UI tick, and re-resolving
    /// keeps the type free of a raw Mach handle — there is nothing to leak, no
    /// `Drop` impl to get wrong, and the backend stays `Send`-friendly and
    /// robust if the GPU service is ever re-registered (e.g. eGPU hotplug).
    /// The only state we keep is the resolved display name, captured once at
    /// construction for `name()`.
    #[derive(Debug)]
    pub struct AppleGpu {
        name: String,
    }

    impl AppleGpu {
        /// Construct a reader if a usable accelerator is present; otherwise
        /// `None` (the caller then falls back to [`NullGpu`]).
        fn new() -> Option<Self> {
            // A successful read at construction is the detection signal; reuse
            // that sample's device name so `name()` surfaces the REAL accelerator
            // (e.g. the IOKit "IOClass") instead of a hard-coded literal.
            let sample = read_first_accelerator_sample()?;
            let name = sample
                .name
                .unwrap_or_else(|| "Apple integrated GPU".to_string());
            Some(Self { name })
        }
    }

    impl GpuBackend for AppleGpu {
        fn name(&self) -> &str {
            &self.name
        }

        fn sample(&mut self) -> Option<GpuSample> {
            read_first_accelerator_sample()
        }
    }

    /// Walk all `IOAccelerator` services and return the first sample that
    /// carries a utilization value. Returns `None` if none do (or on any FFI
    /// error). Never panics.
    fn read_first_accelerator_sample() -> Option<GpuSample> {
        // SAFETY: `IOServiceMatching` takes a NUL-terminated C string and
        // returns a +1 (create-rule) CFMutableDictionaryRef, or null on
        // failure. `ACCELERATOR_CLASS` has no interior NUL so `CString::new`
        // succeeds, and `as_ptr` is valid for the duration of this call. The
        // returned dictionary's reference is consumed by
        // `IOServiceGetMatchingServices` below (Apple documents that it takes
        // ownership), so we must NOT release it ourselves.
        let matching: CFMutableDictionaryRef = unsafe {
            let class = CString::new(ACCELERATOR_CLASS).ok()?;
            IOServiceMatching(class.as_ptr())
        };
        if matching.is_null() {
            return None;
        }

        let mut iter: io_iterator_t = 0;
        // SAFETY: `matching` is a valid, non-null create-rule dictionary and
        // `iter` is a valid out-pointer. The call consumes the `matching`
        // reference. We check the kern_return before trusting `iter`.
        let kr = unsafe { IOServiceGetMatchingServices(kIOMasterPortDefault, matching, &mut iter) };
        if kr != KERN_SUCCESS {
            return None;
        }

        let mut result = None;
        loop {
            // SAFETY: `iter` is a valid iterator from a successful
            // `IOServiceGetMatchingServices`. `IOIteratorNext` returns the
            // next service handle (a +1 Mach reference we own) or 0 when
            // exhausted.
            let service: io_object_t = unsafe { IOIteratorNext(iter) };
            if service == 0 {
                break;
            }

            result = sample_service(service);

            // SAFETY: `service` is a live Mach handle owned by us (returned by
            // `IOIteratorNext`). We release it exactly once here, after we are
            // done reading its properties. No later code touches `service`.
            unsafe { IOObjectRelease(service) };

            if result.is_some() {
                break;
            }
        }

        // SAFETY: `iter` is the live iterator handle owned by us. Released
        // exactly once, after the loop, and never used again.
        unsafe { IOObjectRelease(iter) };

        result
    }

    /// Read a [`GpuSample`] from a single accelerator service, or `None` if it
    /// has no `PerformanceStatistics` utilization key.
    fn sample_service(service: io_object_t) -> Option<GpuSample> {
        let mut props: CFMutableDictionaryRef = ptr::null_mut();
        // SAFETY: `service` is a live service handle. `props` is a valid
        // out-pointer; on success the call writes a +1 (create-rule)
        // dictionary reference into it. We pass a null allocator (default) and
        // 0 options, matching the IOKit contract. We check both the return
        // code and non-null before adopting the reference.
        let kr = unsafe { IORegistryEntryCreateCFProperties(service, &mut props, ptr::null(), 0) };
        if kr != KERN_SUCCESS || props.is_null() {
            return None;
        }

        // SAFETY: `props` is a valid, non-null dictionary handed back under the
        // create rule (we own +1). Adopting it with the create-rule wrapper
        // transfers that ownership to `dict`, which `CFRelease`s on drop —
        // exactly one balanced release, no manual `CFRelease`, no leak.
        let dict: CFDictionary<*const c_void, *const c_void> =
            unsafe { CFDictionary::wrap_under_create_rule(props) };

        let perf = lookup_dict(&dict, "PerformanceStatistics")?;

        let utilization_pct = UTILIZATION_KEYS
            .iter()
            .find_map(|key| lookup_f64(&perf, key))
            .map(|v| v.clamp(0.0, 100.0))?;

        let vram_in_use_bytes = VRAM_KEYS.iter().find_map(|key| lookup_u64(&perf, key));

        let name = lookup_string(&dict, "IOClass");

        Some(GpuSample {
            utilization_pct,
            vram_in_use_bytes,
            name,
        })
    }

    /// Fetch `key` from `dict` and adopt it as a nested `CFDictionary`, or
    /// `None` if absent / wrong type.
    fn lookup_dict(
        dict: &CFDictionary<*const c_void, *const c_void>,
        key: &str,
    ) -> Option<CFDictionary<*const c_void, *const c_void>> {
        lookup_cftype(dict, key)?.downcast::<CFDictionary<*const c_void, *const c_void>>()
    }

    /// Fetch `key` from `dict` as an `f64`, or `None` if absent / not a number.
    fn lookup_f64(dict: &CFDictionary<*const c_void, *const c_void>, key: &str) -> Option<f64> {
        lookup_cftype(dict, key)?.downcast::<CFNumber>()?.to_f64()
    }

    /// Fetch `key` from `dict` as a `u64`, or `None` if absent / not a number /
    /// negative.
    fn lookup_u64(dict: &CFDictionary<*const c_void, *const c_void>, key: &str) -> Option<u64> {
        let i = lookup_cftype(dict, key)?.downcast::<CFNumber>()?.to_i64()?;
        u64::try_from(i).ok()
    }

    /// Fetch `key` from `dict` as an owned `String`, or `None`.
    fn lookup_string(
        dict: &CFDictionary<*const c_void, *const c_void>,
        key: &str,
    ) -> Option<String> {
        Some(
            lookup_cftype(dict, key)?
                .downcast::<CFString>()?
                .to_string(),
        )
    }

    /// Look up `key` in `dict` and adopt the borrowed value as an owned
    /// [`CFType`] under the get rule.
    fn lookup_cftype(
        dict: &CFDictionary<*const c_void, *const c_void>,
        key: &str,
    ) -> Option<CFType> {
        let cf_key = CFString::new(key);
        let value = dict.find(cf_key.to_void())?;
        // SAFETY: `value` is a borrowed pointer to a CF object owned by `dict`
        // (get rule). `wrap_under_get_rule` issues a balancing +1 retain so the
        // resulting `CFType` is valid independent of `dict`'s lifetime and is
        // released on drop. The pointer is non-null because `find` returned
        // `Some`, and it is a CF object because it came from a CF dictionary.
        let cf = unsafe { CFType::wrap_under_get_rule(*value as CFTypeRef) };
        Some(cf)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Proof that the IOKit FFI reads real GPU telemetry on this
        /// Apple-Silicon dev machine: detection must succeed (the Apple
        /// backend, not the null fallback), and a sample must report a
        /// utilization in `[0, 100]`.
        ///
        /// The very first registry read can occasionally miss the counter, so
        /// we retry a few times with a short sleep to keep the test
        /// non-flaky.
        #[test]
        fn detects_apple_gpu_and_reads_utilization() {
            let mut backend = detect();
            assert_ne!(
                backend.name(),
                NullGpu.name(),
                "detection should find the Apple GPU on this macOS machine, not NullGpu"
            );
            assert!(
                !backend.name().is_empty(),
                "the detected backend should report a non-empty device name"
            );

            let mut sample = None;
            for _ in 0..5 {
                if let Some(s) = backend.sample() {
                    sample = Some(s);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }

            let sample = sample.expect("sample() should return Some on Apple Silicon");
            eprintln!("GPU sample: {sample:?}");
            assert!(
                (0.0..=100.0).contains(&sample.utilization_pct),
                "utilization_pct {} out of range",
                sample.utilization_pct
            );
        }
    }
}
