//! Part of `ex08_request_response` — first request/response (RPC) example in
//! the workspace. This binary is the client side.
//!
//! It fires three `GetGainRequest`s in turn (channels 0, 1, 2) and prints
//! the `GetGainResponse` it gets back from `ex08_server`. Each request is
//! sent with `client.loan_uninit()?.write_payload(...).send()?`, which
//! returns a `PendingResponse` — the unique handle that ties *this* request
//! to *its* eventual reply. The client polls `pending.receive()` on each
//! tick until the response shows up (or a fallback budget expires).
//!
//! Where pub/sub is one-to-many broadcast — anyone subscribed sees the
//! latest sample — request/response is one-to-one correlated. Two clients
//! firing the same `GetGainRequest { channel: 7 }` see *their own* response
//! land in *their own* `PendingResponse`, even if they share the same
//! server. That correlation is the whole point of the pattern.
//!
//! Pairs with `ex08_server` over the service name
//! `utils_1_iceoryx/ex08_gain`. The dispatcher starts the server first
//! (which *creates* the service) and waits ~1.5 s before launching this
//! binary; this binary additionally sleeps 800 ms on startup so the
//! server's `.create()` has fully published before our `.open()`.
//!
//! Run manually with:
//! ```text
//! just cleanup-ipc                                       # if stale state
//! cargo run -p ex08_request_response --bin ex08_server   # in pane 1
//! cargo run -p ex08_request_response --bin ex08_client   # in pane 2
//! ```

use core::time::Duration;
use std::thread;
use std::time::Instant;

use iceoryx2::prelude::*;
use shared::{GetGainRequest, GetGainResponse};

// Service name + payload types must match the server bit-for-bit. The
// server is the sole creator; this client only `.open()`s, so a mismatch
// surfaces as an `.open()` failure rather than silently creating a
// second incompatible service.
const SERVICE: &str = "utils_1_iceoryx/ex08_gain";
// 50 ms tick = 20 Hz polling — matches the server's CYCLE so end-to-end
// request->response latency is bounded by roughly one tick on each side.
const CYCLE: Duration = Duration::from_millis(50);
// Per-request response budget. If the server never replies (e.g. it was
// never started) we give up on this request and move on, instead of
// hanging the whole client forever.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
// We probe channels 0, 1, 2 — all in range, so the server should reply
// `ok=true` with gains 0.0, 0.1, 0.2 respectively. Three requests is just
// enough to demonstrate the request/response correlation without flooding
// the pane output.
const NUM_REQUESTS: u32 = 3;

fn main() {
    shared::section("ex08 client (request/response)");

    // Server is launched first by the dispatcher; brief pause matches the
    // 800 ms convention every other publisher in this workspace uses. If
    // we fired before the server attached, the request would queue in SHM
    // but no responder would be configured yet, so the poll loop below
    // would just spin until RESPONSE_TIMEOUT.
    thread::sleep(Duration::from_millis(800));

    let node = NodeBuilder::new()
        .create::<ipc::Service>()
        .expect("ex08 client: create node");
    // `.open()` (not `.open_or_create()`): the server is the sole
    // creator, so if `.open()` fails the service genuinely is not there.
    // A `HangsInCreation` error here almost always means the server
    // crashed mid-`.create()` and left stale `/tmp/iceoryx2` config
    // behind — recover with `just cleanup-ipc` then rerun the demo.
    let service = node
        .service_builder(&SERVICE.try_into().expect("valid service name"))
        .request_response::<GetGainRequest, GetGainResponse>()
        .open()
        .expect("ex08 client: open service (HangsInCreation? `just cleanup-ipc`)");
    // A client port is the requester-side handle. Multiple clients per
    // service are allowed; each one's outstanding requests stay
    // independently tracked via their own `PendingResponse`s.
    let client = service
        .client_builder()
        .create()
        .expect("ex08 client: create client");

    for channel in 0u32..NUM_REQUESTS {
        // The familiar `loan_uninit -> write_payload -> send` chain — but
        // here `send()` returns a `PendingResponse` rather than `()`. That
        // handle carries the correlation token: polling `.receive()` on it
        // returns *only* the response to this particular request, and
        // dropping it tells the server "I no longer care about the reply".
        let pending = client
            .loan_uninit()
            .expect("ex08 client: loan_uninit")
            .write_payload(GetGainRequest { channel })
            .send()
            .expect("ex08 client: send");

        println!("client  -> request ch={channel}");

        let deadline = Instant::now() + RESPONSE_TIMEOUT;
        let mut got_response = false;
        while Instant::now() < deadline {
            // Non-blocking poll: `Ok(None)` while the response is still in
            // flight, `Ok(Some(response))` once the server has sent. The
            // 50 ms wait below keeps this from busy-looping.
            if let Some(response) = pending.receive().expect("ex08 client: receive") {
                // `response.payload()` returns `&GetGainResponse` pointing
                // straight at the SHM-backed slot — no copy.
                let resp: &GetGainResponse = response.payload();
                println!(
                    "client  <- response ch={channel}  gain={:>4.1}  ok={}",
                    resp.gain, resp.ok
                );
                got_response = true;
                break;
            }
            if node.wait(CYCLE).is_err() {
                break;
            }
        }

        if !got_response {
            println!("client  !! timeout waiting for response to ch={channel}");
        }
    }

    shared::rule();
    // Teaching line. Pub/sub: "shout into the room and whoever is listening
    // hears it" — fan-out, one-to-many, no reply path. Request/response:
    // "ask one specific server a question and wait for its specific answer"
    // — point-to-point, correlated, every request has a unique reply slot.
    // Both ride the same iceoryx2 zero-copy SHM machinery; only the
    // *correlation* shape of the conversation differs.
    println!(
        "ex08 client: done. Pub/sub fans data OUT to many subscribers; \
         request/response correlates each request to its own response."
    );
}
