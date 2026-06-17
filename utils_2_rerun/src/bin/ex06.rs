//! ex06 — Moving URDF base + egocentric & dual-wrist camera dashboard → Rerun
//!
//! A single ProHand URDF whose base glides and reorients through space along a
//! deterministic point-to-point trajectory, streamed over a `"frame"` timeline so
//! the viewer can scrub or replay it. The base walks a handful of fixed Cartesian
//! waypoints (position + orientation) with smootherstep ease-in/ease-out between
//! consecutive waypoints and a brief dwell at each — a far more natural,
//! robot-arm-like motion than the old floaty sum-of-sines glide.
//!
//! Alongside the 3D scene we synthesize three distinct camera streams — an
//! "egocentric" head camera (warm diagonal bands that sweep with the frame) and
//! two "wrist" cameras (left = cool concentric rings; right = green/magenta
//! rotating-bar checkerboard) — and lay all of it out in a reference-style
//! three-column, six-panel dashboard. Each SIDE column stacks its wrist camera
//! over a live joint-angle time-series plot; the actuated joints are split in
//! half by URDF order, the first half feeding the LEFT plot and the second half
//! the RIGHT plot, so the two graphs trace distinct fingers as they grasp:
//!
//! ```text
//! Root = Horizontal, col_shares [1, 2, 1]:
//!  ├─ Left column   = Vertical, row_shares [1, 1]: [ LEFT WRIST 2D (top),  LEFT joint-angle plot (bottom) ]
//!  ├─ Center column = Vertical, row_shares [1, 1]: [ 3D (top),             EGO 2D (bottom) ]
//!  └─ Right column  = Vertical, row_shares [1, 1]: [ RIGHT WRIST 2D (top), RIGHT joint-angle plot (bottom) ]
//! ```
//!
//! Each 2D view sets its ORIGIN to the camera entity itself (so any Pinhole is
//! the view root, never an interior ancestor) which fixes rerun's "Can't
//! visualize 2D content with a pinhole ancestor that's embedded within the 2D
//! view" error. The 3D view's origin is `/` and it excludes the wrist cameras and
//! the duplicated collision geometry; the ego camera's Pinhole frustum and its
//! image plane DO render in 3D (reference behaviour — the image shows on the
//! moving frustum's image plane).
//!
//! Mesh shading is restored by porting ex05's smooth-normal cache pipeline: mesh
//! paths are patched (`../../meshes/`) and every normal-less OBJ is rewritten with
//! smooth per-vertex normals, cached under `utils_2_rerun/.cache/ex06_normals/`,
//! so the meshes render as properly shaded 3D geometry instead of flat white.
//!
//! The motion is fully deterministic (no `rand`, no clock reads), so a saved
//! `.rrd` replays identically. In ADDITION to the freely-moving base pose and the
//! three animating camera feeds, the fingers now articulate: every ACTUATED joint
//! (`Revolute`/`Prismatic`) runs a smooth open<->close grasp cycle (a raised-cosine
//! ping-pong over a fixed period measured in FRAMES, so it repeats independently of
//! `--frames`), with a per-joint phase offset derived from a hash of the joint name
//! so the fingers curl and extend out of lockstep rather than rigidly together.
//! Each actuated joint sweeps its OWN URDF limit range; NON-actuated joints (Fixed /
//! unsupported multi-DoF) stay at exactly `0.0`. The base trajectory is unchanged.
//!
//! Every frame each actuated joint's animated angle is ALSO logged as a `Scalars`
//! sample under `joint_angles/{left,right}/<joint_name>` (keyed off the same
//! `"frame"` timeline), so the two bottom-row `TimeSeriesView`s draw one
//! oscillating line per joint that visibly traces the open<->close grasp cycle.
//!
//! Run with `just run_ex06` (spawns the viewer; needs the rerun CLI —
//! `just install-viewer`) or `just run_ex06_save` (writes an `.rrd`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use rerun::archetypes::{Image, Pinhole, Scalars, Transform3D};
use rerun::blueprint::{
    Blueprint, Horizontal, Spatial2DView, Spatial3DView, TimeSeriesView, Vertical,
};
use rerun::external::re_importer::UrdfTree;
use rerun::external::urdf_rs::{self, JointType};
use rerun::{RecordingStream, RecordingStreamBuilder};

/// Default URDF shipped via the `pro-models` submodule (ProHand, LEFT hand),
/// relative to the `utils_2_rerun/` crate root (the `just`/`cargo run` cwd).
const DEFAULT_URDF_PATH: &str =
    "../third-party/pro-models/assets/urdf/gen_1_A_L/ASY_ProHand_1AL_SIM_optimized.urdf";

/// The view's target frame: the implicit coordinate frame of the root entity
/// path. The moving-base bridge edge parents the URDF root link to this so the
/// base transform actually takes effect (same `tf#/` technique ex05 uses).
const VIEW_TARGET_FRAME: &str = "tf#/";

/// Entity carrying the URDF's complete transform chain (base bridge + every
/// joint), kept distinct from the importer's `tf_static` so it is self-contained.
const TRANSFORM_ENTITY: &str = "hand_transforms";

/// Egocentric (head) camera entity; its 2D image lives under `…/image`.
const EGO_CAMERA: &str = "head/ego_camera";
/// Left wrist camera image entity (2D only — no 3D frustum).
const WRIST_LEFT_IMAGE: &str = "wrist_camera/left/image";
/// Right wrist camera image entity (2D only — no 3D frustum).
const WRIST_RIGHT_IMAGE: &str = "wrist_camera/right/image";

/// Root entity path under which the LEFT joint-angle time-series lines are logged
/// (one child entity per joint: `joint_angles/left/<joint_name>`).
const JOINT_ANGLES_LEFT: &str = "joint_angles/left";
/// Root entity path under which the RIGHT joint-angle time-series lines are
/// logged (one child entity per joint: `joint_angles/right/<joint_name>`).
const JOINT_ANGLES_RIGHT: &str = "joint_angles/right";

/// Synthetic camera resolution (matches the reference project's 256x192).
const CAM_W: u32 = 256;
const CAM_H: u32 = 192;

/// Default frame count, chosen so the looping trajectory reads clearly.
const DEFAULT_FRAMES: u64 = 600;

#[derive(Parser, Debug)]
#[command(name = "ex06")]
#[command(about = "Moving URDF base + egocentric & dual-wrist camera dashboard -> Rerun")]
struct Cli {
    /// Number of timeline frames to stream.
    #[arg(long, default_value_t = DEFAULT_FRAMES)]
    frames: u64,

    /// When set, save an `.rrd` to this path instead of spawning the viewer.
    #[arg(long)]
    output: Option<PathBuf>,

    /// Path to the URDF (defaults to the bundled ProHand left hand).
    #[arg(long, default_value = DEFAULT_URDF_PATH)]
    urdf: PathBuf,
}

/// Rewrite pro-models mesh paths so rerun's URDF importer resolves them from the
/// `.urdf` directory (`assets/urdf/<model>/` -> `../../meshes/<path>`). Copied
/// from ex05; this patch is mandatory for the meshes to load at all.
fn patch_pro_models_mesh_paths(urdf_xml: &str) -> String {
    const FILENAME_ATTR: &str = "filename=\"";

    let mut out = String::with_capacity(urdf_xml.len());
    let mut rest = urdf_xml;

    while let Some(start) = rest.find(FILENAME_ATTR) {
        out.push_str(&rest[..start + FILENAME_ATTR.len()]);
        rest = &rest[start + FILENAME_ATTR.len()..];

        let Some(end) = rest.find('"') else {
            out.push_str(rest);
            return out;
        };

        let path = &rest[..end];
        if mesh_path_needs_patch(path) {
            out.push_str(path);
        } else {
            out.push_str("../../meshes/");
            out.push_str(path);
        }

        out.push('"');
        rest = &rest[end + 1..];
    }

    out.push_str(rest);
    out
}

fn mesh_path_needs_patch(path: &str) -> bool {
    path.starts_with("../")
        || path.starts_with("package://")
        || path.starts_with("file://")
        || Path::new(path).is_absolute()
}

/// Rewrite every `<mesh filename="...">` so it points at a cached OBJ that is
/// guaranteed to carry vertex normals, as an absolute `file://` path.
///
/// `patched_xml` is expected to already have run through
/// [`patch_pro_models_mesh_paths`], so relative mesh paths resolve against
/// `urdf_dir`. Meshes we cannot resolve or that are not `.obj` are left
/// untouched (the importer's own resolution still applies).
fn rewrite_meshes_to_cached_normals(
    patched_xml: &str,
    urdf_dir: &Path,
    cache_dir: &Path,
) -> Result<String> {
    const FILENAME_ATTR: &str = "filename=\"";

    let mut out = String::with_capacity(patched_xml.len());
    let mut rest = patched_xml;

    while let Some(start) = rest.find(FILENAME_ATTR) {
        out.push_str(&rest[..start + FILENAME_ATTR.len()]);
        rest = &rest[start + FILENAME_ATTR.len()..];

        let Some(end) = rest.find('"') else {
            out.push_str(rest);
            return Ok(out);
        };

        let raw = &rest[..end];
        match resolve_mesh_to_cached(raw, urdf_dir, cache_dir) {
            Ok(replacement) => out.push_str(&replacement),
            Err(err) => {
                eprintln!("ex06: keeping original mesh path '{raw}' ({err:#})");
                out.push_str(raw);
            }
        }

        out.push('"');
        rest = &rest[end + 1..];
    }

    out.push_str(rest);
    Ok(out)
}

/// Resolve a single URDF mesh `filename` to an absolute `file://` path whose OBJ
/// has vertex normals (caching a normal-augmented copy when needed).
fn resolve_mesh_to_cached(raw: &str, urdf_dir: &Path, cache_dir: &Path) -> Result<String> {
    // We only know how to resolve plain/relative and `file://` paths. Leave
    // `package://` (and anything else) to the importer's own resolver.
    if raw.starts_with("package://") {
        return Ok(raw.to_owned());
    }
    let raw_path = raw.strip_prefix("file://").unwrap_or(raw);

    let candidate = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        urdf_dir.join(raw_path)
    };
    let source = std::fs::canonicalize(&candidate)
        .with_context(|| format!("resolving mesh path '{}'", candidate.display()))?;

    // Only OBJ files participate in the normal cache.
    let is_obj = source
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"));
    let resolved = if is_obj {
        ensure_obj_with_normals(&source, cache_dir)?
    } else {
        source
    };

    Ok(format!("file://{}", resolved.display()))
}

/// Return a path to an OBJ that is guaranteed to have vertex normals.
///
/// If `source` already declares `vn`, it is returned unchanged. Otherwise a
/// normal-augmented copy is written into `cache_dir` (reusing an existing cache
/// entry when the source is unchanged) and that path is returned.
fn ensure_obj_with_normals(source: &Path, cache_dir: &Path) -> Result<PathBuf> {
    let text = std::fs::read_to_string(source)
        .with_context(|| format!("reading OBJ '{}'", source.display()))?;

    if obj_has_normals(&text) {
        return Ok(source.to_path_buf());
    }

    let key = obj_cache_key(source)?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("mesh");
    let cached = cache_dir.join(format!("{stem}_{key}.obj"));

    if cached.exists() {
        return Ok(cached);
    }

    let augmented = obj_with_smooth_normals(&text);
    std::fs::write(&cached, augmented)
        .with_context(|| format!("writing cached OBJ '{}'", cached.display()))?;
    Ok(cached)
}

/// Does this OBJ already declare any vertex normals (`vn` lines)?
fn obj_has_normals(obj_text: &str) -> bool {
    obj_text
        .lines()
        .any(|line| line.trim_start().starts_with("vn "))
}

/// Stable cache key for an OBJ: hashes its absolute path, byte length, and
/// modified time so edits to the source invalidate the cached copy.
fn obj_cache_key(source: &Path) -> Result<String> {
    let meta =
        std::fs::metadata(source).with_context(|| format!("stat OBJ '{}'", source.display()))?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let seed = format!("{}|{}|{mtime_nanos}", source.display(), meta.len());
    Ok(format!("{:016x}", fnv1a_64(seed.as_bytes())))
}

/// 64-bit FNV-1a hash — small, dependency-free, and deterministic across runs,
/// which is all the cache key needs.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Build a copy of an OBJ that keeps the original `v` lines, adds one smooth
/// `vn` per vertex, and rewrites faces as `f i//i j//j k//k`.
///
/// Smooth normals come from accumulating each triangle's (area-weighted) face
/// normal onto its vertices and normalizing. Polygon faces are fan-triangulated.
fn obj_with_smooth_normals(obj_text: &str) -> String {
    let mut vertex_lines: Vec<&str> = Vec::new();
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut faces: Vec<Vec<usize>> = Vec::new();

    for line in obj_text.lines() {
        let trimmed = line.trim_start();
        if let Some(coords) = trimmed.strip_prefix("v ") {
            vertex_lines.push(line.trim_end());
            vertices.push(parse_vertex(coords));
        } else if let Some(face) = trimmed.strip_prefix("f ") {
            let indices = parse_face_indices(face, vertices.len());
            if indices.len() >= 3 {
                faces.push(indices);
            }
        }
    }

    let mut normals = vec![[0.0_f64; 3]; vertices.len()];
    let mut triangles: Vec<[usize; 3]> = Vec::new();

    for face in &faces {
        // Fan-triangulate: (v0, vi, vi+1).
        for i in 1..face.len() - 1 {
            let (a, b, c) = (face[0], face[i], face[i + 1]);
            if a >= vertices.len() || b >= vertices.len() || c >= vertices.len() {
                continue;
            }
            triangles.push([a, b, c]);
            let face_normal = cross(sub(vertices[b], vertices[a]), sub(vertices[c], vertices[a]));
            for &v in &[a, b, c] {
                normals[v] = add(normals[v], face_normal);
            }
        }
    }

    let mut out = String::with_capacity(obj_text.len() * 2);
    out.push_str("# ex06: smooth vertex normals generated for shaded URDF rendering\n");
    for line in &vertex_lines {
        out.push_str(line);
        out.push('\n');
    }
    for normal in &normals {
        let [x, y, z] = normalize_or_up(*normal);
        out.push_str(&format!("vn {x:.6} {y:.6} {z:.6}\n"));
    }
    for [a, b, c] in &triangles {
        // OBJ indices are 1-based; the vn index equals the v index by construction.
        let (a, b, c) = (a + 1, b + 1, c + 1);
        out.push_str(&format!("f {a}//{a} {b}//{b} {c}//{c}\n"));
    }
    out
}

/// Parse the three coordinates from the remainder of a `v` line.
fn parse_vertex(coords: &str) -> [f64; 3] {
    let mut it = coords
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok());
    [
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
    ]
}

/// Parse the 0-based vertex indices from the remainder of an `f` line.
///
/// Handles `i`, `i/j`, `i/j/k`, and `i//k` tokens plus negative (relative)
/// indices, taking only the leading vertex component.
fn parse_face_indices(face: &str, vertex_count: usize) -> Vec<usize> {
    face.split_whitespace()
        .filter_map(|token| token.split('/').next())
        .filter_map(|index| index.parse::<i64>().ok())
        .filter_map(|index| match index {
            i if i > 0 => Some((i - 1) as usize),
            i if i < 0 => usize::try_from(vertex_count as i64 + i).ok(),
            _ => None,
        })
        .collect()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Normalize a vector, falling back to +Z for degenerate (zero-length) inputs.
fn normalize_or_up(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// Assemble the import-ready URDF bytes: patch mesh paths and swap in cached
/// normal-augmented meshes. Meshes keep rerun's default white albedo; their
/// shading comes entirely from the vertex normals baked in above.
fn prepare_urdf(urdf_xml: &str, urdf_dir: &Path, cache_dir: &Path) -> Result<String> {
    let patched = patch_pro_models_mesh_paths(urdf_xml);
    rewrite_meshes_to_cached_normals(&patched, urdf_dir, cache_dir)
}

/// Extract the robot name from a URDF's `<robot name="...">` element, used to
/// build the blueprint's collision-geometry exclusion path.
fn extract_robot_name(urdf_xml: &str) -> Option<String> {
    let robot = urdf_xml.find("<robot")?;
    let rest = &urdf_xml[robot..];
    let needle = "name=\"";
    let start = rest.find(needle)? + needle.len();
    let tail = &rest[start..];
    let end = tail.find('"')?;
    Some(tail[..end].to_owned())
}

/// Strip a single accidental `urdf=`/`path=` prefix (e.g. from `just` passing a
/// `key=value` argument verbatim into argv).
fn normalize_cli_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let stripped = s
        .strip_prefix("urdf=")
        .or_else(|| s.strip_prefix("path="))
        .unwrap_or(&s);
    PathBuf::from(stripped)
}

/// Resolve a URDF path to an absolute, existing file, with a clear error.
fn resolve_urdf_path(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).with_context(|| {
        format!(
            "could not find URDF at '{}'. Run `just run_ex06` for the default model, \
             or pass `--urdf <PATH>`. Initialize the `third-party/pro-models` submodule \
             if the default model is missing.",
            path.display()
        )
    })
}

/// Build a column-major 3x3 rotation matrix (rerun's `with_mat3x3` layout) from
/// yaw/pitch/roll angles (radians), composed as `Rz(yaw) * Ry(pitch) * Rx(roll)`.
fn rotation_zyx(yaw: f32, pitch: f32, roll: f32) -> [f32; 9] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();

    let r00 = cy * cp;
    let r01 = cy * sp * sr - sy * cr;
    let r02 = cy * sp * cr + sy * sr;
    let r10 = sy * cp;
    let r11 = sy * sp * sr + cy * cr;
    let r12 = sy * sp * cr - cy * sr;
    let r20 = -sp;
    let r21 = cp * sr;
    let r22 = cp * cr;

    // Column-major: [col0, col1, col2].
    [r00, r10, r20, r01, r11, r21, r02, r12, r22]
}

/// A keyframe the base interpolates through: a Cartesian position (meters) and an
/// orientation as Euler angles `[roll, pitch, yaw]` (radians).
#[derive(Clone, Copy)]
struct Waypoint {
    pos: [f32; 3],
    rpy: [f32; 3],
}

/// Fixed, hand-authored waypoints describing a sensible robot-arm-like sweep
/// inside a small workspace box (x/y within ±0.25 m, z in ~0.1..0.35 m). The
/// trajectory loops back to the first waypoint, so consecutive segments wrap.
const WAYPOINTS: [Waypoint; 5] = [
    Waypoint {
        pos: [0.18, 0.12, 0.12],
        rpy: [0.0, 0.10, 0.35],
    },
    Waypoint {
        pos: [-0.20, 0.16, 0.20],
        rpy: [0.15, -0.20, 1.10],
    },
    Waypoint {
        pos: [-0.22, -0.18, 0.30],
        rpy: [-0.10, 0.25, 2.20],
    },
    Waypoint {
        pos: [0.20, -0.20, 0.34],
        rpy: [0.20, 0.05, -1.60],
    },
    Waypoint {
        pos: [0.22, 0.04, 0.16],
        rpy: [-0.15, -0.10, -0.40],
    },
];

/// Fraction of each segment spent dwelling at the segment's START waypoint before
/// the move begins; the remainder is the eased move to the next waypoint.
const DWELL_FRACTION: f32 = 0.25;

/// Smootherstep ease (`6t^5 - 15t^4 + 10t^3`): zero first AND second derivative
/// at both ends, giving a smooth accelerate/decelerate with no jerk at endpoints.
fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Linear interpolation of two 3-vectors.
fn lerp3(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * s,
        a[1] + (b[1] - a[1]) * s,
        a[2] + (b[2] - a[2]) * s,
    ]
}

/// Map a frame index to `(segment_index, eased_s)` over the looping waypoint
/// trajectory. `eased_s` is the smootherstep-eased progress within the segment's
/// MOVE phase (0.0 throughout the dwell, then 0→1 over the move). Well-defined
/// for any `total_frames >= 1`.
fn segment_progress(frame: u64, total_frames: u64) -> (usize, f32) {
    let n = WAYPOINTS.len();
    let total = total_frames.max(1);
    // Normalized progress in [0, 1) across the whole looping trajectory.
    let progress = (frame % total) as f32 / total as f32;
    // Which segment we are in, and the local phase [0, 1) within it.
    let scaled = progress * n as f32;
    let seg = (scaled as usize).min(n - 1);
    let local = scaled - seg as f32;

    // Dwell at the start, then an eased move over the remainder.
    let eased = if local <= DWELL_FRACTION {
        0.0
    } else {
        smootherstep((local - DWELL_FRACTION) / (1.0 - DWELL_FRACTION))
    };
    (seg, eased)
}

/// Deterministic robot-arm-like base pose for `frame` of `total_frames`: smooth
/// point-to-point motion through [`WAYPOINTS`] with smootherstep easing and a
/// dwell at each waypoint. Returns `(translation, column-major 3x3 rotation)`.
fn base_pose(frame: u64, total_frames: u64) -> ([f32; 3], [f32; 9]) {
    let n = WAYPOINTS.len();
    let (seg, s) = segment_progress(frame, total_frames);
    let from = WAYPOINTS[seg];
    let to = WAYPOINTS[(seg + 1) % n];

    let translation = lerp3(from.pos, to.pos, s);
    let rpy = lerp3(from.rpy, to.rpy, s);
    // rotation_zyx takes (yaw, pitch, roll).
    let rotation = rotation_zyx(rpy[2], rpy[1], rpy[0]);
    (translation, rotation)
}

/// Egocentric camera pose, derived from the same waypoint progress so the frustum
/// sweeps coherently with the scene. It orbits a small distance OUTWARD from the
/// base position and looks roughly back toward the workspace center, staying
/// deterministic and visibly moving.
fn ego_camera_pose(frame: u64, total_frames: u64) -> ([f32; 3], [f32; 9]) {
    let (base_t, _) = base_pose(frame, total_frames);
    let total = total_frames.max(1);
    let phase = (frame % total) as f32 / total as f32 * std::f32::consts::TAU;

    // Sit a little above and to the side of the moving base, sweeping slowly.
    let translation = [
        base_t[0] + 0.12 * phase.cos(),
        base_t[1] + 0.12 * phase.sin(),
        base_t[2] + 0.18,
    ];
    // Yaw tracks the sweep so the frustum keeps panning; pitch tilts gently down.
    let rotation = rotation_zyx(phase + std::f32::consts::PI, -0.3, 0.0);
    (translation, rotation)
}

/// Byte length of one synthetic RGB camera frame (`CAM_W * CAM_H * 3`).
const CAM_BYTES: usize = (CAM_W * CAM_H * 3) as usize;

/// Allocate a zeroed scratch buffer sized for one synthetic camera frame. Called
/// ONCE per camera before the frame loop; the synth fns then refill it in place
/// every frame (no per-frame allocation).
fn new_cam_buffer() -> Vec<u8> {
    vec![0u8; CAM_BYTES]
}

/// Synthesize the egocentric image into `buf`: warm palette, diagonal bands that
/// sweep with the frame parameter. Every pixel is overwritten, so the buffer can
/// be reused across frames. `buf` must be exactly [`CAM_BYTES`] long.
fn ego_image(buf: &mut [u8], t: f32) {
    for y in 0..CAM_H {
        for x in 0..CAM_W {
            let u = x as f32 / CAM_W as f32;
            let v = y as f32 / CAM_H as f32;
            let band = ((u + v) * 6.0 + t * 1.5).sin() * 0.5 + 0.5;
            let i = ((y * CAM_W + x) * 3) as usize;
            buf[i] = (200.0 * band + 55.0) as u8; // red dominant
            buf[i + 1] = (120.0 * (1.0 - band) + 40.0) as u8;
            buf[i + 2] = (40.0 * band) as u8;
        }
    }
}

/// Synthesize the LEFT wrist image into `buf`: cool palette, concentric rings
/// expanding from the center with the frame parameter — visibly different from the
/// ego feed. Refills every pixel; `buf` must be exactly [`CAM_BYTES`] long.
fn wrist_left_image(buf: &mut [u8], t: f32) {
    let cx = CAM_W as f32 / 2.0;
    let cy = CAM_H as f32 / 2.0;
    for y in 0..CAM_H {
        for x in 0..CAM_W {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt() / cx;
            let ring = (r * 12.0 - t * 2.0).sin() * 0.5 + 0.5;
            let i = ((y * CAM_W + x) * 3) as usize;
            buf[i] = (30.0 * ring) as u8;
            buf[i + 1] = (120.0 * ring + 40.0) as u8;
            buf[i + 2] = (200.0 * (1.0 - ring) + 55.0) as u8; // blue dominant
        }
    }
}

/// Synthesize the RIGHT wrist image into `buf`: green/magenta rotating-bar
/// checkerboard — visibly distinct from both the ego bands and the left wrist's
/// blue rings. Refills every pixel; `buf` must be exactly [`CAM_BYTES`] long.
fn wrist_right_image(buf: &mut [u8], t: f32) {
    let cx = CAM_W as f32 / 2.0;
    let cy = CAM_H as f32 / 2.0;
    // Rotate the sampling axes so the bars sweep around as the frame advances.
    let (s, c) = (t * 0.8).sin_cos();
    for y in 0..CAM_H {
        for x in 0..CAM_W {
            let dx = (x as f32 - cx) / cx;
            let dy = (y as f32 - cy) / cy;
            // Rotated coordinates -> a moving checkerboard of bars.
            let ru = dx * c - dy * s;
            let rv = dx * s + dy * c;
            let bar_u = (ru * 7.0 + t).sin() > 0.0;
            let bar_v = (rv * 7.0).sin() > 0.0;
            let on = bar_u ^ bar_v; // checkerboard
            let i = ((y * CAM_W + x) * 3) as usize;
            if on {
                // Magenta cells.
                buf[i] = 210;
                buf[i + 1] = 40;
                buf[i + 2] = 200;
            } else {
                // Green cells.
                buf[i] = 30;
                buf[i + 1] = 190;
                buf[i + 2] = 70;
            }
        }
    }
}

/// Dashboard blueprint: the reference-style three-column, six-panel layout.
///
/// ```text
/// Root = Horizontal, col_shares [1, 2, 1]:
///  ├─ Left column   = Vertical, row_shares [1, 1]: [ LEFT WRIST 2D (top),  LEFT joint plot (bottom) ]
///  ├─ Center column = Vertical, row_shares [1, 1]: [ 3D (top),             EGO 2D (bottom) ]
///  └─ Right column  = Vertical, row_shares [1, 1]: [ RIGHT WRIST 2D (top), RIGHT joint plot (bottom) ]
/// ```
///
/// Each 2D view's ORIGIN is the camera entity itself so any Pinhole ancestor is
/// the view ROOT (fixing the "pinhole embedded within the 2D view" error). The 3D
/// view's origin is `/`; it excludes the wrist cameras, the duplicated collision
/// geometry, AND the joint-angle scalars (which belong in the plots, not the 3D
/// scene) but KEEPS the ego camera frustum + its image plane visible. Each
/// `TimeSeriesView` roots at its `joint_angles/{left,right}` subtree and pulls in
/// every line beneath it via `$origin/**`.
fn build_blueprint(robot_name: &str) -> Blueprint {
    let scene_3d = Spatial3DView::new("Moving URDF")
        .with_origin("/")
        .with_contents([
            "/**".to_owned(),
            "- /wrist_camera/**".to_owned(),
            "- /joint_angles/**".to_owned(),
            format!("- /{robot_name}/collision_geometries/**"),
        ]);

    let ego_view = Spatial2DView::new("Ego camera")
        .with_origin(format!("/{EGO_CAMERA}"))
        .with_contents(["$origin/image".to_owned()]);
    let left_wrist_view = Spatial2DView::new("Left wrist")
        .with_origin("/wrist_camera/left")
        .with_contents(["$origin/image".to_owned()]);
    let right_wrist_view = Spatial2DView::new("Right wrist")
        .with_origin("/wrist_camera/right")
        .with_contents(["$origin/image".to_owned()]);

    let left_plot = TimeSeriesView::new("Left joint angles")
        .with_origin(format!("/{JOINT_ANGLES_LEFT}"))
        .with_contents(["$origin/**".to_owned()]);
    let right_plot = TimeSeriesView::new("Right joint angles")
        .with_origin(format!("/{JOINT_ANGLES_RIGHT}"))
        .with_contents(["$origin/**".to_owned()]);

    let left_column = Vertical::new([left_wrist_view.into(), left_plot.into()])
        .with_row_shares([1.0_f32, 1.0_f32]);
    let center_column =
        Vertical::new([scene_3d.into(), ego_view.into()]).with_row_shares([1.0_f32, 1.0_f32]);
    let right_column = Vertical::new([right_wrist_view.into(), right_plot.into()])
        .with_row_shares([1.0_f32, 1.0_f32]);

    let root = Horizontal::new([
        left_column.into(),
        center_column.into(),
        right_column.into(),
    ])
    .with_column_shares([1.0_f32, 2.0_f32, 1.0_f32]);
    Blueprint::new(root)
}

/// Fallback joint range (radians) for actuated joints that declare no usable URDF
/// limit (`lower >= upper`), mirroring ex05's `slider_range` rule.
const FALLBACK_RANGE: (f64, f64) = (-1.5, 1.5);

/// Length of one full open->close->open grasp cycle, measured in FRAMES (not
/// seconds). Chosen at 60 frames so the fingers complete a clearly visible curl
/// and extend in a few seconds at typical playback rates, and — because the period
/// is frame-based — the animation looks identical regardless of `--frames`.
const GRASP_PERIOD_FRAMES: f64 = 60.0;

/// Pick `(lower, upper)` for an actuated joint, reusing ex05's `slider_range`
/// rule: use the URDF `<limit>` when `lower < upper`, else fall back to ±1.5.
/// (Copied, not imported — separate bins cannot share private fns.)
fn joint_range(joint: &urdf_rs::Joint) -> (f64, f64) {
    if joint.limit.lower < joint.limit.upper {
        (joint.limit.lower, joint.limit.upper)
    } else {
        FALLBACK_RANGE
    }
}

/// Pure grasp-cycle math for one actuated joint at `frame`, mapped onto its
/// `[lower, upper]` range and clamped into it.
///
/// The normalized phase is a raised cosine
/// `a = 0.5 - 0.5 * cos(2π * (frame + offset_cycles*period) / period)`, a smooth
/// ping-pong in `[0, 1]` (open at `a = 0`, closed at `a = 1`) that repeats every
/// [`GRASP_PERIOD_FRAMES`] frames. `offset_cycles` shifts the phase per joint so
/// fingers move out of lockstep. The result `lower + a*(upper - lower)` is clamped
/// into `[lower, upper]` so prismatic joints (e.g. `0.0..=0.05`) never overshoot.
///
/// Factored out as a pure fn (no `Joint`) so it is directly unit-testable.
fn actuated_value(lower: f64, upper: f64, frame: u64, offset_cycles: f64) -> f64 {
    let phase = (frame as f64 + offset_cycles * GRASP_PERIOD_FRAMES) / GRASP_PERIOD_FRAMES;
    let a = 0.5 - 0.5 * (std::f64::consts::TAU * phase).cos();
    let value = lower + a * (upper - lower);
    value.clamp(lower, upper)
}

/// Deterministic joint value for `frame`: `0.0` for non-actuated joints (Fixed /
/// unsupported multi-DoF), and the clamped grasp-cycle value (see
/// [`actuated_value`]) for actuated (`Revolute`/`Prismatic`) joints.
///
/// The per-joint phase offset is derived from a hash of the joint name, mapped to
/// `[0, 0.25]` cycles, so each finger leads or trails the others slightly instead
/// of all curling in perfect lockstep.
fn animated_joint_value(joint: &urdf_rs::Joint, frame: u64) -> f64 {
    if !matches!(joint.joint_type, JointType::Revolute | JointType::Prismatic) {
        return 0.0;
    }
    let (lower, upper) = joint_range(joint);
    let offset_cycles = (fnv1a_64(joint.name.as_bytes()) % 1000) as f64 / 1000.0 * 0.25;
    actuated_value(lower, upper, frame, offset_cycles)
}

/// Sanitize a joint name into a single safe rerun entity-path segment by
/// replacing any character that is not alphanumeric, `_`, `-`, or `.` (notably
/// `/`, which would otherwise introduce an extra path level) with `_`. Empty
/// names degrade to `joint`. ProHand joint names are plain identifiers, so this
/// is a guard rather than a transformation for the default URDF.
fn sanitize_path_segment(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "joint".to_owned()
    } else {
        out
    }
}

/// Collect the names of the ACTUATED joints (`Revolute`/`Prismatic`) in URDF
/// order, then split them into two contiguous halves: the first `n.div_ceil(2)`
/// names go LEFT, the remainder go RIGHT. Computed once before the frame loop so
/// each joint maps to a stable plot side for the whole stream.
///
/// Returns `(left_names, right_names)`. With an odd count the LEFT half gets the
/// extra joint. For the default ProHand URDF both halves are non-empty.
fn split_actuated_joints(urdf: &UrdfTree) -> (Vec<String>, Vec<String>) {
    let actuated: Vec<String> = urdf
        .joints()
        .filter(|j| matches!(j.joint_type, JointType::Revolute | JointType::Prismatic))
        .map(|j| j.name.clone())
        .collect();
    split_in_half(actuated)
}

/// Pure half-split: the first `n.div_ceil(2)` items go LEFT, the rest RIGHT (so
/// an odd count gives the LEFT half the extra item). Factored out of
/// [`split_actuated_joints`] so the partition invariant is unit-testable without
/// loading a URDF.
fn split_in_half(mut items: Vec<String>) -> (Vec<String>, Vec<String>) {
    // `div_ceil` is `<= len`, so `split_off` cannot panic.
    let mid = items.len().div_ceil(2);
    let right = items.split_off(mid);
    (items, right)
}

/// Per-frame animated angle for one URDF joint, looked up from the precomputed
/// [`JointValues`] map: actuated joints carry their grasp-cycle value, everything
/// else is the constant `0.0` baked into [`JointValues::value_of`].
type JointValues<'a> = std::collections::HashMap<&'a str, f64>;

/// Compute every ACTUATED joint's animated angle for `frame` exactly ONCE, keyed
/// by joint name. Both the transform logging and the `Scalars` logging read back
/// from this map, so each joint's [`animated_joint_value`] is evaluated a single
/// time per frame (it used to be computed twice). Non-actuated joints are absent
/// from the map and resolve to `0.0` via [`value_of`].
fn compute_joint_values(urdf: &UrdfTree, frame: u64) -> JointValues<'_> {
    urdf.joints()
        .filter(|j| matches!(j.joint_type, JointType::Revolute | JointType::Prismatic))
        .map(|j| (j.name.as_str(), animated_joint_value(j, frame)))
        .collect()
}

/// Look up a joint's animated angle, defaulting to `0.0` for any joint not in the
/// map (i.e. non-actuated joints, which always stay at `0.0`).
fn value_of(values: &JointValues<'_>, joint: &urdf_rs::Joint) -> f64 {
    values.get(joint.name.as_str()).copied().unwrap_or(0.0)
}

/// Log the URDF's full transform chain to its own entity at the current time:
/// the moving-base bridge (root link -> `tf#/`) plus every joint, so the whole
/// kinematic chain rides the moving base. Actuated joints are driven by the grasp
/// animation (precomputed in `values`); all others stay at `0.0`.
fn log_base_and_joints(
    rec: &RecordingStream,
    urdf: &UrdfTree,
    root_frame: &str,
    translation: [f32; 3],
    rotation: [f32; 9],
    values: &JointValues<'_>,
) -> Result<()> {
    let bridge = Transform3D::update_fields()
        .with_translation(translation)
        .with_mat3x3(rotation)
        .with_parent_frame(VIEW_TARGET_FRAME)
        .with_child_frame(root_frame);
    rec.log(TRANSFORM_ENTITY, &bridge)
        .context("logging moving-base bridge transform")?;

    for joint in urdf.joints() {
        let value = value_of(values, joint);
        let transform = urdf
            .compute_joint_transform(joint, value, true)
            .with_context(|| format!("computing transform for joint '{}'", joint.name))?;
        rec.log(TRANSFORM_ENTITY, &transform)
            .with_context(|| format!("logging transform for joint '{}'", joint.name))?;
    }
    Ok(())
}

/// Log each actuated joint's current animated angle as a `Scalars` sample so it
/// becomes one line in a `TimeSeriesView`. The joint's plot SIDE is decided by
/// `left_names` membership (the first-half set from [`split_actuated_joints`]):
/// members go under [`JOINT_ANGLES_LEFT`], the rest under [`JOINT_ANGLES_RIGHT`].
/// Joint names are sanitized into a single path segment. Non-actuated joints are
/// skipped (they are constant `0.0` and would only flat-line the plots).
///
/// Reuses the per-frame `values` map (same value fed to the transform logging),
/// so each actuated joint's angle is computed once. Logged at the caller's current
/// `"frame"` time index, matching the transforms.
fn log_joint_angle_scalars(
    rec: &RecordingStream,
    urdf: &UrdfTree,
    left_names: &std::collections::HashSet<&str>,
    values: &JointValues<'_>,
) -> Result<()> {
    for joint in urdf.joints() {
        if !matches!(joint.joint_type, JointType::Revolute | JointType::Prismatic) {
            continue;
        }
        let value = value_of(values, joint);
        let prefix = if left_names.contains(joint.name.as_str()) {
            JOINT_ANGLES_LEFT
        } else {
            JOINT_ANGLES_RIGHT
        };
        let path = format!("{prefix}/{}", sanitize_path_segment(&joint.name));
        rec.log(path, &Scalars::new([value]))
            .with_context(|| format!("logging joint-angle scalar for '{}'", joint.name))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let urdf_path = resolve_urdf_path(&normalize_cli_path(&cli.urdf))?;

    // Cache lives next to the crate so it is found regardless of the cwd, and
    // `.cache/` is already git-ignored.
    let cache_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".cache/ex06_normals");
    std::fs::create_dir_all(&cache_dir)
        .with_context(|| format!("creating normal cache dir '{}'", cache_dir.display()))?;

    let urdf_xml = std::fs::read_to_string(&urdf_path)
        .with_context(|| format!("reading URDF '{}'", urdf_path.display()))?;
    let robot_name = extract_robot_name(&urdf_xml).unwrap_or_else(|| "robot".to_owned());

    let urdf_dir = urdf_path
        .parent()
        .map(Path::to_path_buf)
        .with_context(|| format!("URDF '{}' has no parent directory", urdf_path.display()))?;
    let prepared = prepare_urdf(&urdf_xml, &urdf_dir, &cache_dir)
        .with_context(|| format!("preparing URDF '{}' for import", urdf_path.display()))?;

    // Spawn the viewer, or save an .rrd when --output is set. Both apply the same
    // dashboard blueprint.
    let builder = RecordingStreamBuilder::new("moving_urdf_cameras")
        .with_blueprint(build_blueprint(&robot_name));
    let rec = match &cli.output {
        Some(path) => builder
            .save(path)
            .with_context(|| format!("opening .rrd '{}' for writing", path.display()))?,
        None => builder.spawn().context("spawning the rerun viewer")?,
    };

    // Geometry + default transforms, logged once via the built-in URDF importer
    // (no entity-path prefix, so the robot lands under `/{robot_name}/...`). Mesh
    // paths resolve to the cached normal-augmented copies prepared above.
    rec.log_file_from_contents(&urdf_path, prepared.into_bytes().into(), None, true)
        .with_context(|| format!("importing URDF '{}'", urdf_path.display()))?;

    // Parse the same file for joint metadata + `compute_joint_transform`.
    let urdf = UrdfTree::from_file_path(&urdf_path, None)
        .with_context(|| format!("parsing URDF '{}'", urdf_path.display()))?;
    let root_frame = urdf.root().name.clone();

    // Split the actuated joints once: first half -> LEFT plot, second half ->
    // RIGHT plot. `left_names` is the membership set the per-frame scalar logger
    // uses to route each joint to its plot side.
    let (left_joints, right_joints) = split_actuated_joints(&urdf);
    let left_names: std::collections::HashSet<&str> =
        left_joints.iter().map(String::as_str).collect();
    println!(
        "Joint-angle plots: {} actuated joints split {} left / {} right.",
        left_joints.len() + right_joints.len(),
        left_joints.len(),
        right_joints.len()
    );

    // Static ego camera intrinsics: its per-frame pose moves the frustum in 3D.
    rec.log_static(
        EGO_CAMERA,
        &Pinhole::from_focal_length_and_resolution(
            [CAM_W as f32, CAM_W as f32],
            [CAM_W as f32, CAM_H as f32],
        )
        .with_image_plane_distance(0.0075),
    )
    .context("logging ego camera intrinsics")?;

    if let Err(err) = rec.flush_blocking() {
        eprintln!("ex06: flush after URDF import failed: {err:#}");
    }

    println!(
        "Streaming {} frames: moving '{}' base + ego/dual-wrist camera dashboard.",
        cli.frames, robot_name
    );

    // Scratch buffers for the three synthetic camera feeds, allocated ONCE and
    // refilled in place each frame (the synth fns overwrite every pixel).
    let mut ego_buf = new_cam_buffer();
    let mut wrist_left_buf = new_cam_buffer();
    let mut wrist_right_buf = new_cam_buffer();

    for frame in 0..cli.frames {
        rec.set_time_sequence("frame", frame as i64);
        let t = frame as f32 * 0.05;

        // Compute each actuated joint's animated angle ONCE for this frame, then
        // feed the same values to both the transform chain and the scalar plots.
        let joint_values = compute_joint_values(&urdf, frame);

        // Moving URDF base (waypoint trajectory) + animated grasp on the fingers.
        let (base_t, base_r) = base_pose(frame, cli.frames);
        log_base_and_joints(&rec, &urdf, &root_frame, base_t, base_r, &joint_values)?;

        // Mirror each actuated joint's animated angle into its time-series line.
        log_joint_angle_scalars(&rec, &urdf, &left_names, &joint_values)?;

        // Egocentric camera: move the 3D frustum, then log its animating image.
        let (ego_t, ego_r) = ego_camera_pose(frame, cli.frames);
        rec.log(
            EGO_CAMERA,
            &Transform3D::from_translation(ego_t).with_mat3x3(ego_r),
        )
        .context("logging ego camera pose")?;
        ego_image(&mut ego_buf, t);
        rec.log(
            format!("{EGO_CAMERA}/image"),
            &Image::from_rgb24(&ego_buf[..], [CAM_W, CAM_H]),
        )
        .context("logging ego camera image")?;

        // Two wrist cameras: 2D images only (no 3D frustum).
        wrist_left_image(&mut wrist_left_buf, t);
        rec.log(
            WRIST_LEFT_IMAGE,
            &Image::from_rgb24(&wrist_left_buf[..], [CAM_W, CAM_H]),
        )
        .context("logging left wrist camera image")?;
        wrist_right_image(&mut wrist_right_buf, t);
        rec.log(
            WRIST_RIGHT_IMAGE,
            &Image::from_rgb24(&wrist_right_buf[..], [CAM_W, CAM_H]),
        )
        .context("logging right wrist camera image")?;
    }

    if let Err(err) = rec.flush_blocking() {
        eprintln!("ex06: final flush failed: {err:#}");
    }

    match &cli.output {
        Some(path) => println!(
            "Wrote {} frames to '{}'. Replay with `just replay_ex06`.",
            cli.frames,
            path.display()
        ),
        None => println!("Scrub the 'frame' timeline in the viewer to replay the dashboard."),
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_robot_name() {
        assert_eq!(
            extract_robot_name(r#"<robot name="ASY_ProHand_1AL_SIM">"#).as_deref(),
            Some("ASY_ProHand_1AL_SIM")
        );
        assert_eq!(extract_robot_name("<robot>"), None);
    }

    #[test]
    fn patches_relative_mesh_paths_only() {
        let xml = r#"<mesh filename="gen_1_A_L/optimized/foo.obj"/>"#;
        assert!(
            patch_pro_models_mesh_paths(xml).contains("../../meshes/gen_1_A_L/optimized/foo.obj")
        );
        // Already-relative / absolute / scheme paths are left untouched.
        let already = r#"<mesh filename="../../meshes/bar.obj"/>"#;
        assert_eq!(patch_pro_models_mesh_paths(already), already);
        let pkg = r#"<mesh filename="package://x/baz.obj"/>"#;
        assert_eq!(patch_pro_models_mesh_paths(pkg), pkg);
    }

    #[test]
    fn identity_rotation_is_column_major_identity() {
        assert_eq!(
            rotation_zyx(0.0, 0.0, 0.0),
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn camera_buffers_fill_expected_length() {
        // The scratch buffer is sized once; the synth fns write into all of it.
        assert_eq!(new_cam_buffer().len(), (CAM_W * CAM_H * 3) as usize);
        assert_eq!(new_cam_buffer().len(), CAM_BYTES);

        let mut buf = new_cam_buffer();
        ego_image(&mut buf, 0.0);
        wrist_left_image(&mut buf, 1.0);
        wrist_right_image(&mut buf, 2.0);
        assert_eq!(buf.len(), CAM_BYTES);
    }

    #[test]
    fn base_pose_is_well_defined_for_tiny_frame_counts() {
        // Must not panic or divide by zero for small frame counts (smoke test
        // uses --frames 8) or the degenerate single-frame case.
        for total in [1_u64, 2, 8] {
            for frame in 0..total {
                let (t, r) = base_pose(frame, total);
                assert!(t.iter().all(|c| c.is_finite()));
                assert!(r.iter().all(|c| c.is_finite()));
            }
        }
    }

    #[test]
    fn segment_progress_holds_during_dwell_and_eases_to_one() {
        // At the very start of a segment we are dwelling, so eased progress is 0.
        let (seg0, s0) = segment_progress(0, 100);
        assert_eq!(seg0, 0);
        assert_eq!(s0, 0.0);
        // Eased progress is always within [0, 1].
        for frame in 0..100 {
            let (_, s) = segment_progress(frame, 100);
            assert!((0.0..=1.0).contains(&s));
        }
    }

    #[test]
    fn parses_face_vertex_indices() {
        // Plain, slashed, normal-only, and negative (relative) tokens.
        assert_eq!(parse_face_indices("2 1 3", 0), [1, 0, 2]);
        assert_eq!(parse_face_indices("1/2/3 4//5 6", 0), [0, 3, 5]);
        assert_eq!(parse_face_indices("-1 -2 -3", 3), [2, 1, 0]);
    }

    #[test]
    fn detects_existing_normals() {
        assert!(!obj_has_normals("v 0 0 0\nf 1 1 1\n"));
        assert!(obj_has_normals("v 0 0 0\nvn 0 0 1\n"));
    }

    #[test]
    fn smooth_normals_for_flat_triangle_point_up() {
        // A single CCW triangle in the XY plane should yield +Z normals.
        let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let out = obj_with_smooth_normals(obj);
        let vn: Vec<&str> = out.lines().filter(|l| l.starts_with("vn ")).collect();
        assert_eq!(vn.len(), 3);
        for line in vn {
            assert_eq!(line, "vn 0.000000 0.000000 1.000000");
        }
        assert!(out.contains("f 1//1 2//2 3//3"));
        // Original vertex lines are preserved.
        assert!(out.contains("v 0 0 0"));
    }

    #[test]
    fn polygon_faces_are_triangulated() {
        let obj = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
        let out = obj_with_smooth_normals(obj);
        let faces: Vec<&str> = out.lines().filter(|l| l.starts_with("f ")).collect();
        assert_eq!(faces, ["f 1//1 2//2 3//3", "f 1//1 3//3 4//4"]);
    }

    #[test]
    fn actuated_value_stays_within_range_and_varies() {
        // Revolute-like and prismatic-like ranges, across several phase offsets.
        for &(lower, upper) in &[(-1.5_f64, 1.5_f64), (0.0, 0.05), (-0.3, 0.8)] {
            for &offset in &[0.0_f64, 0.1, 0.25] {
                let mut min = f64::INFINITY;
                let mut max = f64::NEG_INFINITY;
                // Sample a couple of full cycles so we see both extremes.
                for frame in 0..(GRASP_PERIOD_FRAMES as u64 * 2 + 1) {
                    let v = actuated_value(lower, upper, frame, offset);
                    assert!(
                        (lower..=upper).contains(&v),
                        "value {v} out of range [{lower}, {upper}] at frame {frame}, offset {offset}"
                    );
                    min = min.min(v);
                    max = max.max(v);
                }
                // The grasp must actually move, not sit constant.
                assert!(
                    max - min > (upper - lower) * 0.5,
                    "range [{lower}, {upper}] offset {offset} barely moved (span {})",
                    max - min
                );
            }
        }
    }

    #[test]
    fn split_in_half_partitions_without_overlap() {
        let names = |n: usize| (0..n).map(|i| format!("j{i}")).collect::<Vec<_>>();

        // Even: equal halves.
        let (l, r) = split_in_half(names(4));
        assert_eq!(l, ["j0", "j1"]);
        assert_eq!(r, ["j2", "j3"]);

        // Odd: the extra joint lands on the LEFT (div_ceil).
        let (l, r) = split_in_half(names(5));
        assert_eq!(l, ["j0", "j1", "j2"]);
        assert_eq!(r, ["j3", "j4"]);

        // The two halves always partition the input: union == input, no overlap.
        for n in 0..10 {
            let all = names(n);
            let (l, r) = split_in_half(all.clone());
            let mut joined = l.clone();
            joined.extend(r.iter().cloned());
            assert_eq!(joined, all, "split must preserve order and lose nothing");
            for left in &l {
                assert!(!r.contains(left), "joint {left} appeared in both halves");
            }
        }
    }

    #[test]
    fn sanitize_path_segment_guards_invalid_chars() {
        // Plain identifiers (the ProHand case) pass through untouched.
        assert_eq!(sanitize_path_segment("thumb_joint_1"), "thumb_joint_1");
        assert_eq!(sanitize_path_segment("link-2.A"), "link-2.A");
        // `/` and other path-breaking chars collapse to `_`.
        assert_eq!(sanitize_path_segment("a/b c"), "a_b_c");
        // Empty degrades to a stable placeholder rather than an empty segment.
        assert_eq!(sanitize_path_segment(""), "joint");
    }
}
