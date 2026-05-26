//! Part of `ex08_request_response` — first request/response (RPC) example in
//! the workspace. This binary is the server side.
//!
//! Every other `exNN` so far has been one-way pub/sub broadcast (one
//! producer, N consumers, fire-and-forget). `ex08` introduces iceoryx2's
//! request/response pattern: each client request is bound to exactly one
//! server response, like a function call across the SHM boundary. Reach for
//! this pattern when you need *answers* (a config lookup, a capability
//! query, a control-plane command) rather than a continuous data stream.
//!
//! This binary creates an iceoryx2 request/response service typed on
//! `GetGainRequest` / `GetGainResponse`, polls every 50 ms for incoming
//! requests, and for each one computes `gain = channel as f64 * 0.1` with
//! `ok = channel < 8` (an in-range flag — eight is the demo's hardware
//! channel cap). It loans a response slot, writes the payload, sends, and
//! continues until a wall-clock deadline elapses. The deadline keeps the
//! tmux pane from hanging forever when no client ever attaches.
//!
//! Pairs with `ex08_client` over the service name
//! `utils_1_iceoryx/ex08_gain`. The dispatcher starts this binary first
//! and gives it ~1.5 s of head-start; the server *creates* the service,
//! the client only *opens* it. Splitting the roles avoids an iceoryx2
//! footgun where two racing `open_or_create()` callers can wedge a
//! service into `HangsInCreation` (or, on stale `/tmp/iceoryx2` state,
//! stack-overflow the second creator).
//!
//! Run manually with:
//! ```text
//! just cleanup-ipc                                       # if stale state
//! cargo run -p ex08_request_response --bin ex08_server   # in pane 1
//! cargo run -p ex08_request_response --bin ex08_client   # in pane 2
//! ```

use core::time::Duration;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::{GetGainRequest, GetGainResponse};

// Service name + payload types together identify the SHM segment. The
// server is the sole *creator*; the client only `.open()`s. Both sides
// must agree on the name and on both payload types, otherwise the
// client's `.open()` would fail to find a matching service.
const SERVICE: &str = "utils_1_iceoryx/ex08_gain";
// 50 ms tick = 20 Hz polling. Tight enough that a 3-shot client is serviced
// promptly; loose enough that the server thread is not pegging a CPU core
// between requests.
const CYCLE: Duration = Duration::from_millis(50);
// Hard wall-clock budget. Belt-and-braces — if no client ever attaches,
// this keeps the binary from hanging the tmux pane indefinitely.
const HARD_TIMEOUT: Duration = Duration::from_secs(5);
// In-range cap for the demo "hardware" — channels 0..MAX_CHANNEL are valid;
// anything else reports `ok=false`. Pulling this out as a named constant
// keeps the validation predicate from looking like a magic number.
const MAX_CHANNEL: u32 = 8;

fn main() {
    shared::section("ex08 server (request/response)");

    // A Node is the per-process owner of all iceoryx2 entities. `ipc::Service`
    // selects the cross-process SHM backend so the client running in a
    // different OS process can reach us.
    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex08 server: create node");
    // `service_builder(name).request_response::<Req, Resp>()` selects the
    // request/response messaging pattern and binds it to two payload types
    // — request *in*, response *out*. Compare ex01..ex07 which use
    // `publish_subscribe::<T>()` — the wire-level mechanism is still
    // zero-copy SHM, but the semantic shape is "function call" instead of
    // "broadcast".
    //
    // `.create()` (not `.open_or_create()`) is deliberate: this binary is
    // the sole service creator; the client only `.open()`s. iceoryx2 can
    // stack-overflow inside `open_or_create()` when `/tmp/iceoryx2` holds
    // stale dynamic-config files from a prior crashed run — and an aborted
    // creator leaves the service in `HangsInCreation`, which the client
    // then trips on. Splitting create/open keeps the failure mode confined
    // to the server, where a stale-IPC error is actionable
    // (`just cleanup-ipc`).
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .request_response::<GetGainRequest, GetGainResponse>()
        .create()
        .expect("ex08 server: create service (stale IPC? `just cleanup-ipc`)");
    // A server port is the responder-side handle. Multiple servers per
    // service are allowed (subject to `max_servers`); when present, the
    // requests are load-balanced across them.
    let server = service
        .server_builder()
        .create()
        .expect("ex08 server: create server");

    let deadline = Instant::now() + HARD_TIMEOUT;
    let mut handled: u64 = 0;

    while Instant::now() < deadline {
        // Drain everything available on this tick. `server.receive()` is
        // non-blocking: `Ok(Some(active_request))` if a request is queued,
        // `Ok(None)` if the queue is empty. The returned `ActiveRequest` is
        // a *handle* into the SHM-backed request — reading `.payload()` is
        // a borrow into shared memory, no copy. Dropping it without sending
        // is allowed; iceoryx2 simply records that this request will never
        // get a reply.
        while let Some(active_request) = server.receive().expect("ex08 server: receive") {
            let channel = active_request.payload().channel;
            let ok = channel < MAX_CHANNEL;
            // Linear 0.1-step lookup keeps the gains exactly representable
            // enough for the demo and trivially predictable from the input
            // channel — easy to eyeball against the client output.
            let gain = channel as f64 * 0.1;

            // Mirror of the publisher's `loan_uninit -> write_payload ->
            // send` dance, but obtained from the `ActiveRequest` so that
            // iceoryx2 can route the response back to *this specific*
            // request's `PendingResponse` on the client side. There is no
            // "publish to anyone listening" semantics here — the response
            // is point-to-point.
            active_request
                .loan_uninit()
                .expect("ex08 server: loan_uninit")
                .write_payload(GetGainResponse { ok, gain })
                .send()
                .expect("ex08 server: send");

            handled += 1;
            println!("server  ch={channel}  -> gain={gain:>4.1}  ok={ok}");
        }

        // `node.wait(cycle)` sleeps for the cycle while servicing iceoryx2
        // bookkeeping. Returning `Err` means the Node was instructed to
        // shut down (e.g. Ctrl-C), so we bail out early.
        if node.wait(CYCLE).is_err() {
            break;
        }
    }

    println!("\nex08 server: handled {handled} requests, exiting.");
}
