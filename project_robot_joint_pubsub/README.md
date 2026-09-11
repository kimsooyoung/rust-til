# Robot Joint Angles Pub/Sub over ZMQ

Publish/subscribe messaging for robot joint angles over ZeroMQ, with an optional
MuJoCo viewer subscriber and an egui slider publisher.

## Binaries

| Binary | Needs MuJoCo? | What it does |
| --- | --- | --- |
| `publisher` | no | Headless: publishes one simulated `ball_joint` sample on a fixed, drift-free cadence |
| `subscriber` | yes (`--features mujoco`) | Applies received joint angles into MuJoCo and renders the C++ viewer |
| `publisher_joint_slider_gui_eframe` | yes (`--features mujoco`) | egui sliders + hand presets driving a ProHand MJCF model |

The `mujoco` cargo feature gates `mujoco-rs` and `eframe`. **Without it**, the
crate (library + `publisher` + tests) builds, lints and tests anywhere — no
native MuJoCo required. That is the CI-runnable slice.

## Data Structure

Each frame is the string `"{topic} {json}"`, built and parsed by
`encode` / `decode` in `src/lib.rs` — the single definition of the wire format.
The JSON payload is a `RobotState`:

- **robot_id**: Identifier for the robot
- **seq**: Monotonic publisher-side sequence number (NOT a wall-clock time)
- **joints**: Array of joint data including:
  - Joint name (e.g. `"ball_joint"` from `publisher`, or `"L/i1_MCP"` from the GUI publisher)
  - Angle in radians
  - Velocity in rad/s
  - Torque in N⋅m

## Setup

### MuJoCo Library with C++ Viewer Support

This project uses MuJoCo physics simulation library with **C++ viewer support**. The C++ viewer provides the full-featured MuJoCo Simulate UI with advanced capabilities.

**Important:** Unlike the auto-download feature, the C++ viewer requires building a modified MuJoCo library from source. This is a one-time setup process.

**Prerequisites:**
- CMake (3.10 or higher)
- C++ compiler (GCC or Clang)
- Git
- Build tools (make, ninja, etc.)

**Build Steps:**

1. **Run the build script:**
   ```bash
   cd project_robot_joint_pubsub
   ./build_mujoco_cpp.sh
   ```

   This script will:
   - Clone the mujoco-rs repository (if not already present) to `../mujoco-rs`
   - Initialize the modified MuJoCo submodule
   - Build MuJoCo statically with C++ viewer support (`libsimulate`)
   - Output the library directory path

2. **Set the environment variable:**
   ```bash
   # The script will output the library directory, set it like this:
   export MUJOCO_STATIC_LINK_DIR="/path/to/mujoco-rs/mujoco/build/lib"

   # Or add it to your shell profile (~/.bashrc, ~/.zshrc, etc.) for persistence:
   echo 'export MUJOCO_STATIC_LINK_DIR="/path/to/mujoco-rs/mujoco/build/lib"' >> ~/.bashrc
   source ~/.bashrc
   ```

3. **Build and run:**
   ```bash
   # Using justfile (checks for MUJOCO_STATIC_LINK_DIR)
   just run-robot-subscriber

   # Or manually:
   cargo run --features mujoco --bin subscriber
   ```

**Note:**
- The C++ viewer requires static linking, so `auto-download-mujoco` feature is not used
- The build script clones mujoco-rs to `../mujoco-rs` by default (can be changed via `MUJOCO_RS_REPO_DIR` env var)
- Building MuJoCo can take several minutes depending on your system
- The mujoco-rs repository and build artifacts are excluded from git (via `.gitignore`)

## Usage

### Build the project

```bash
# From inside `project_robot_joint_pubsub/`:
just build          # cargo build (dev profile)
just build-release  # cargo build --release
just clippy         # cargo clippy --all-targets -- -D warnings      (no MuJoCo needed)
just fmt-check      # cargo fmt --all -- --check
just test           # cargo test                                     (no MuJoCo needed)

# Same gates including the MuJoCo binaries (requires native MuJoCo on the host):
just clippy-mujoco
just test-mujoco

# Or run the binaries directly (MuJoCo env handled by the recipe):
just run-robot-publisher
just run-robot-subscriber
```

### Run the Publisher

In one terminal, start the publisher:

```bash
# Using justfile (recommended)
just run-robot-publisher

# Or with cargo directly (no MuJoCo needed)
cargo run --bin publisher
```

Or with custom options:

```bash
# Custom bind address and interval
cargo run --bin publisher -- --bind tcp://*:5556 --interval 50
```

### Run the Subscriber

In another terminal, start the subscriber:

```bash
# Using justfile (recommended)
just run-robot-subscriber

# Or with cargo directly (needs MUJOCO_STATIC_LINK_DIR exported, see Setup)
cargo run --features mujoco --bin subscriber
```

Or with custom options:

```bash
# Custom connect address and topic
cargo run --features mujoco --bin subscriber -- --connect tcp://localhost:5556 --topic robot_joints
```

## Logging

Both binaries use `tracing` with an env filter, so verbosity is a runtime knob:

```bash
RUST_LOG=info  cargo run --bin publisher   # per-sample publish lines
RUST_LOG=warn  cargo run --bin publisher   # failures only
RUST_LOG=trace cargo run --features mujoco --bin subscriber  # per-frame apply lines
```

The subscriber's render loop logs at `trace!` on purpose: logging at publish
rate measurably slows rendering.

## Architecture

- **ZMQ PUB/SUB**: Publisher sends frames to all subscribers; SUB filters by topic prefix
- **JSON**: Human-readable and easy to integrate with other systems
- **Timing**: `publisher` sleeps to an absolute deadline (`start + n * interval`)
  so its cadence does not drift with per-sample work
- **Latency**: `subscriber` sets ZMQ `conflate` and drains to the newest frame each
  render pass, so the displayed pose cannot lag behind the publisher

## Use Cases

- Real-time robot state monitoring
- Multi-client robot data distribution
- Testing and simulation of robot communication
- Learning ZMQ pub/sub patterns in Rust
- Integration with robot control systems

## Dependencies

- `zmq`: ZeroMQ bindings
- `serde` / `serde_json`: JSON serialization
- `clap`: Command-line argument parsing
- `anyhow`: Error handling
- `tracing` / `tracing-subscriber`: Structured, `RUST_LOG`-filterable logging
- `mujoco-rs` *(feature `mujoco`)*: MuJoCo physics simulation library
- `eframe` *(feature `mujoco`)*: egui GUI for the slider publisher

## Credits

This project uses **[mujoco-rs](https://github.com/davidhozic/mujoco-rs)** - an open-source Rust wrapper for the MuJoCo physics engine.

- **Repository**: [davidhozic/mujoco-rs](https://github.com/davidhozic/mujoco-rs)
- **Documentation**: [mujoco-rs.readthedocs.io](https://mujoco-rs.readthedocs.io/)
- **MuJoCo Version**: 3.3.7

MuJoCo-rs provides safe Rust bindings and high-level wrappers around MuJoCo's C API, including features like:
- Safe wrappers with automatic allocation and cleanup
- Lifetime guarantees
- Rust-native viewer
- Offscreen rendering capabilities
- Automatic MuJoCo library download (via `auto-download-mujoco` feature)

We thank the mujoco-rs maintainers and contributors for their excellent work!
