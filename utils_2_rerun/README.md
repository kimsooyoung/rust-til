# utils_2_rerun

Runnable [rerun](https://rerun.io) 0.32 logging examples. Unlike the sibling
`utils_1_iceoryx/` (one crate per example), this is a **single crate** that keeps
each example as its own binary under `src/bin/exNN.rs`. Add a new example by
dropping in `src/bin/ex02.rs`, `ex03.rs`, … — no new crate, no workspace member.

Each example logs to the **rerun viewer**, which is a separate process. The code
uses the SDK plus the URDF importer
(`rerun = { default-features = false, features = ["sdk", "importers"] }`);
`RecordingStreamBuilder::spawn()` shells out to the installed viewer CLI. ex05
additionally uses `anyhow`, `clap`, and `eframe` for its slider UI; ex06 adds
`image`, `serde`, and `serde_yaml` for the glove photo and taxel mapping.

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
just run_ex05   # URDF import + egui joint sliders (spawns the viewer)
just run_ex06   # dual-hand tactile glove: two 2D heatmaps + two 3D clouds (spawns viewer)
just run_ex06_save   # ex06 -> recording_ex06.rrd (no spawn)
just replay_ex06     # open recording_ex06.rrd in the rerun viewer
just run_ex01_06     # build every bin, then echo how to run each example
just install-viewer  # one-shot rerun CLI install
just build-all  # release-build every binary
just check      # fmt + clippy
just fmt        # rustfmt --check
just clippy     # clippy with -D warnings
```

`run_ex04` takes an optional output path, e.g. `just run_ex04 session.rrd`;
`replay_ex04` accepts the matching path, e.g. `just replay_ex04 session.rrd`.
`run_ex05` uses the default ProHand left-hand URDF. Override with a **positional**
path only (just 1.x does not treat `path=...` as a named argument):

```sh
just run_ex05
just run_ex05 ../third-party/pro-models/assets/urdf/gen_1_A_R/ASY_ProHand_1AR_SIM_optimized.urdf
```

`run_ex06`, like ex05, spawns BOTH ProHand hands (left + right) by default and
takes a `gap` (meters between the hands on the Y axis) plus `frames`. The default
`frames=600` runs the live playback for ~30s (50ms/frame, 20 fps) with the arms
swinging energetically; `frames` scales both the length and the smoothness of the
moving-arm animation:

```sh
just run_ex06
just run_ex06 frames="1200" gap="0.4"
```

Or directly with cargo:

```sh
cargo run --release --bin ex01
cargo run --release --bin ex04 -- recording.rrd
cargo run --release --bin ex05 -- path/to/robot.urdf
cargo run --release --bin ex06 -- --frames 600 --gap 0.3
cargo run --release --bin ex06 -- --left L.urdf --right R.urdf --output recording_ex06.rrd
```

For ex01-ex03 a viewer window opens showing the logged data; the example then
sleeps a few seconds to keep the stream connected (Ctrl-C to quit early). ex04 is
different: it **saves** an `.rrd` file with `RecordingStreamBuilder::save(path)`
instead of spawning a viewer, then exits — replay it later with `just replay_ex04`.
ex05 spawns the viewer like ex01-ex03, but stays open as long as its egui slider
window is running: it imports a URDF once, then re-logs joint transforms live as
you drag the sliders (close the slider window to quit). ex06 spawns the viewer
(or saves an `.rrd` with `--output` / `just run_ex06_save`) and plays back dummy
tactile data on the `frame` timeline for BOTH hands at once: per hand a 2D heatmap
over the glove photo (the right hand reuses a horizontally mirrored copy of the
bundled left photo) plus 3D pressure points on its imported ProHand URDF. The two
hands are treated as if mounted on **moving robot arms** — each hand's base sweeps
a smooth, deterministic pseudo-random trajectory (translation + rotation) so the
whole hand and its tactile cloud drift through space while the fingers stay rigid.
The viewer has exactly three panels: the shared 3D URDF view and the two 2D
heatmaps (left + right).

## Examples

| Example | Entry point      | What it shows |
| ------- | ---------------- | ------------- |
| ex01    | `src/bin/ex01.rs` | The "hello world" of rerun: a `world` coordinate frame (`Transform3D`) plus three RGB-colored 3D points (`Points3D`) under `world/points`. |
| ex02    | `src/bin/ex02.rs` | The temporal model: advance a custom `frame` timeline with `set_time_sequence` and log one `Scalars` sample per step, then scrub the Timeline slider in the viewer. |
| ex03    | `src/bin/ex03.rs` | An animated end-effector tracing a circle: per-frame `Points3D` for the current tip plus a growing `LineStrips3D` trail showing the full swept path. |
| ex04    | `src/bin/ex04.rs` | A larger robot debug session that **saves** to an `.rrd` instead of spawning: a static scene (`log_static`) of a coordinate frame, RGB markers, and a kinematic chain, plus per-frame `Scalars`, end-effector `Points3D`/`LineStrips3D`, and an animated `camera/rgb` `Image`. Replay with `just replay_ex04`. |
| ex05    | `src/bin/ex05.rs` | Interactive, shaded URDF: `rec.log_file_from_contents` imports a robot's meshes + default transforms (to `tf_static`) once via rerun's built-in URDF importer, while `UrdfTree::from_file_path` + `compute_joint_transform` drive each actuated (`Revolute`/`Prismatic`) joint from an `eframe`/egui slider, re-logging `Transform3D`s to the `transforms` entity live. To match rerun's `animated_urdf` look, ProHand meshes (OBJ with no normals) get smooth vertex normals cached under `.cache/ex05_normals/` (meshes keep rerun's default white albedo, with all shading coming from those normals), and a `Spatial3DView` blueprint hides the duplicate `collision_geometries`. Defaults to the bundled ProHand left hand. |
| ex06    | `src/bin/ex06.rs` | **Dual-hand** tactile glove demo: imports BOTH static ProHand URDFs (left + right, `--gap` apart on Y) into one viewer using ex05's per-hand transform-entity bridge, then overlays tactile data on each. Per hand, dummy playback on the `frame` timeline drives a `pressures[100]` flat buffer into a 2D Gaussian heatmap composite (`tactile/2d/{left,right}/display`) over the glove photo — the right hand reuses a horizontally-mirrored copy of `assets/glove/hand_front_left.png`, matching the YAML's mirrored `right_hand` coords — and world-space FK `Points3D` dots (`tactile/3d/{left,right}/points`, prohand-studio `SEGMENTS` layout; the right layout ports prohand-studio's per-segment mirror — palm = X/Y/Z inversion, thumb MCP = Z, other fingers unmirrored). Both hands are animated as if on moving robot arms: each hand's root bridge `Transform3D` follows a smooth deterministic pseudo-random trajectory (sum-of-sines, per-hand seed) re-logged every frame, so the tactile cloud rides along. Viewer layout is just the 3D view + the two 2D heatmaps (no max-pressure plot). Spawn with `just run_ex06` or save/replay with `just run_ex06_save` + `just replay_ex06`. |
