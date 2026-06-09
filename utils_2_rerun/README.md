# utils_2_rerun

Runnable [rerun](https://rerun.io) 0.32 logging examples. Unlike the sibling
`utils_1_iceoryx/` (one crate per example), this is a **single crate** that keeps
each example as its own binary under `src/bin/exNN.rs`. Add a new example by
dropping in `src/bin/ex02.rs`, `ex03.rs`, … — no new crate, no workspace member.

Each example logs to the **rerun viewer**, which is a separate process. The code
uses the SDK only (`rerun = { default-features = false, features = ["sdk"] }`);
`RecordingStreamBuilder::spawn()` shells out to the installed viewer CLI.

## Prerequisites

- Rust ≥ 1.92 (rerun 0.32 MSRV); this crate is edition 2024.
- The rerun viewer CLI, installed once:

  ```sh
  cargo install rerun-cli --locked
  ```

## Running

With [`just`](https://github.com/casey/just):

```sh
just            # list recipes
just run_ex01   # build + run ex01 (release), spawning the viewer
just run_ex02   # time axis: set_time_sequence + Scalars (spawns the viewer)
just run_ex03   # animated end-effector trajectory (spawns the viewer)
just run_ex04   # robot debug session -> recording.rrd (saves, no viewer spawn)
just replay_ex04     # open recording.rrd in the rerun viewer
just run_ex01_04     # build every bin, then echo how to run each example
just install-viewer  # one-shot rerun CLI install
just build-all  # release-build every binary
just check      # fmt + clippy
just fmt        # rustfmt --check
just clippy     # clippy with -D warnings
```

`run_ex04` takes an optional output path, e.g. `just run_ex04 session.rrd`;
`replay_ex04` accepts the matching path, e.g. `just replay_ex04 session.rrd`.

Or directly with cargo:

```sh
cargo run --release --bin ex01
cargo run --release --bin ex04 -- recording.rrd
```

For ex01-ex03 a viewer window opens showing the logged data; the example then
sleeps a few seconds to keep the stream connected (Ctrl-C to quit early). ex04 is
different: it **saves** an `.rrd` file with `RecordingStreamBuilder::save(path)`
instead of spawning a viewer, then exits — replay it later with `just replay_ex04`.

## Examples

| Example | Entry point      | What it shows |
| ------- | ---------------- | ------------- |
| ex01    | `src/bin/ex01.rs` | The "hello world" of rerun: a `world` coordinate frame (`Transform3D`) plus three RGB-colored 3D points (`Points3D`) under `world/points`. |
| ex02    | `src/bin/ex02.rs` | The temporal model: advance a custom `frame` timeline with `set_time_sequence` and log one `Scalars` sample per step, then scrub the Timeline slider in the viewer. |
| ex03    | `src/bin/ex03.rs` | An animated end-effector tracing a circle: per-frame `Points3D` for the current tip plus a growing `LineStrips3D` trail showing the full swept path. |
| ex04    | `src/bin/ex04.rs` | A larger robot debug session that **saves** to an `.rrd` instead of spawning: a static scene (`log_static`) of a coordinate frame, RGB markers, and a kinematic chain, plus per-frame `Scalars`, end-effector `Points3D`/`LineStrips3D`, and an animated `camera/rgb` `Image`. Replay with `just replay_ex04`. |
