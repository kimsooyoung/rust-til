//! ex05 — Dual-hand URDF import + egui joint sliders → Rerun (shaded, animated_urdf style)
//!
//! The previous chapters logged hand-authored geometry. This one loads *two real*
//! robot descriptions (URDF) using rerun's built-in importer and then drives their
//! joints interactively, while matching the polished look of rerun's
//! `animated_urdf` Python example. It spawns BOTH ProHand hands — the left and the
//! right — side by side in a single viewer, and exposes a single egui window with
//! two slider columns (left hand on the left, right hand on the right). Several
//! pieces work together:
//!
//!   * **Shading via vertex normals (the big one):** pro-models OBJ meshes ship
//!     with `v`/`f` lines but *no* `vn` normals, so rerun renders them flat and
//!     unshaded. Before import we pre-process every mesh: meshes that already
//!     declare `vn` are used as-is; meshes without normals get smooth per-vertex
//!     normals (area-weighted accumulation of face normals, then normalized).
//!     The rewritten OBJ is cached under `utils_2_rerun/.cache/ex05_normals/`
//!     (keyed by absolute source path + size + mtime) and the URDF `filename` is
//!     rewritten to an absolute `file://` path pointing at the cached copy.
//!   * **No material injection — meshes stay white:** pro-models visuals carry
//!     no `<material>`, so rerun renders every mesh with its default white
//!     albedo. We leave it that way: all of the model's shape comes through via
//!     the smooth vertex normals above, so the white meshes still read as a
//!     properly shaded 3D hand rather than a flat silhouette.
//!   * **Two hands, one stream, one viewer:** both URDFs are imported into the
//!     SAME `RecordingStream` (one `spawn()`, one blueprint). The left hand is
//!     `ASY_ProHand_1AL_SIM` (all frames prefixed `L_`) and the right hand is
//!     `ASY_ProHand_1AR_SIM` (all frames prefixed `R_`). Both are imported with
//!     NO entity-path prefix, so each robot lands under `/{robot_name}/...`; the
//!     joint frame names (`L_*` / `R_*`) are already unique across the two hands,
//!     so the per-frame joint stream never collides.
//!   * **Positioning — and the REAL dual-hand bug — via a per-hand transform
//!     entity (the big lesson):** rerun keeps TWO graphs. `Transform3D
//!     { parent_frame, child_frame }` edges form a *named-frame* graph;
//!     `CoordinateFrame(F)` merely associates an entity with named frame `F` — it
//!     does NOT splice `F` into the entity-path (`tf#`) hierarchy. The URDF
//!     importer logs each robot's joint-default transforms (and its root
//!     `CoordinateFrame`) to ONE hard-coded entity, `tf_static`, that is NOT
//!     affected by an entity-path prefix. So the root link (`L_forearmbaselink1`
//!     / `R_forearmbaselink1`) has no parent edge toward `tf#/`.
//!
//!     The non-obvious failure: a *static* transform chunk logged to an entity
//!     REPLACES (does not merge with) the previous static chunk on that same
//!     entity. With TWO `log_file_from_contents` calls, the second hand's
//!     `tf_static` chunk REPLACES the first hand's — so the FIRST-imported hand
//!     (Left) loses every joint edge and each of its links reports "No transform
//!     path … to tf#/", while the second hand (Right) still renders. (We verified
//!     this deterministically against rerun 0.32's real `re_tf::TransformForest`
//!     resolver: two robots → one shared entity ⇒ first robot fails; two robots →
//!     two DISTINCT entities, each carrying the full chain ⇒ both connect.) The
//!     same replacement bites any *other* shared override entity too — an earlier
//!     design logged both hands' bridge + joint overrides to one shared
//!     `"transforms"` entity and collided exactly the same way.
//!
//!     The fix: give EACH hand its OWN distinct transform entity
//!     (`"left_transforms"` / `"right_transforms"`) carrying that hand's COMPLETE
//!     transform chain, so neither hand can replace the other and each entity is
//!     self-contained (it does not rely on the importer's overwritten
//!     `tf_static`). Per hand we log, to its own entity, every frame:
//!     (1) a bridge `Transform3D` with `parent_frame = "tf#/"` (the view target),
//!     `child_frame = <root link frame>`, and the Y offset baked into the
//!     translation; and (2) EVERY joint's transform — not just the actuated
//!     sliders — via `compute_joint_transform(joint, value, true)`, where `value`
//!     is the slider value for actuated joints and `0.0` for FIXED / non-actuated
//!     joints. This carries the whole kinematic chain (`link_n → … → root_link →
//!     tf#/`) on the hand's own entity. The left hand is offset to `+gap/2` and
//!     the right to `-gap/2` (in rerun's RUF world, +Y is to the viewer's left, so
//!     the LEFT hand takes the +Y slot).
//!
//!     Earlier failed attempts, for the record: (a) `parent_frame("world")` — a
//!     free named frame anchored to no entity/path — left each robot disconnected
//!     from `tf#/`; the bridge must parent to an *entity-derived* frame (`"tf#/"`,
//!     the view target itself). (b) Logging the bridge STATICALLY to a SHARED
//!     `"transforms"` entity — the cross-hand replacement above wiped one hand.
//!     Per-hand entities make static-vs-temporal moot: we re-log temporally every
//!     egui frame and, because each hand owns its entity, nothing collides.
//!   * **Blueprint, animated_urdf style:** we spawn with a single
//!     `Spatial3DView` ("ProHand URDF") and use a view-contents filter to hide
//!     BOTH robots' `{robot_name}/collision_geometries` subtrees (the Rust SDK
//!     wrapper exposes content filters rather than the Python
//!     `EntityBehavior(visible=False)` override; the visual result is the same).
//!     The 3D view's default dark-gradient background matches the example.
//!   * **Mesh path patch:** pro-models URDFs declare mesh paths like
//!     `gen_1_A_L/optimized/foo.obj` relative to `assets/meshes/`, but rerun
//!     resolves them from the `.urdf` directory (`assets/urdf/gen_1_A_L/`). We
//!     prepend `../../meshes/` so the files resolve, then the normal-cache step
//!     turns each into an absolute `file://` path. The same pipeline runs for
//!     both hands.
//!   * **Joints, every frame:** `UrdfTree::from_file_path(urdf, None)` parses each
//!     file for joint metadata. Every frame, for EACH hand, we re-log the bridge
//!     plus `urdf.compute_joint_transform(joint, value, true)` for *every* joint
//!     (actuated joints at their egui slider value, all others at `0.0`) to that
//!     hand's own transform entity. rerun resolves the parent/child frame names
//!     baked into each transform, so moving a slider re-poses that link (and
//!     everything below it) live in the viewer. The egui UI still shows sliders
//!     only for actuated joints; the all-joints sweep exists purely to carry the
//!     complete chain on each hand's self-contained entity.
//!
//! Only `Revolute` and `Prismatic` joints get a slider (the joint types that
//! actually move); `Fixed` and the unsupported multi-DoF types are skipped.
//! Slider ranges come from each joint's URDF `<limit lower="" upper="">`, falling
//! back to ±1.5 rad when a joint declares no usable limit.
//!
//! Run with `just run_ex05` (or `cargo run --release --bin ex05 -- [--left P]
//! [--right P] [--gap M]`). It spawns the rerun viewer like ex01–ex03, so the
//! viewer CLI must be installed: `just install-viewer` or
//! `cargo install rerun-cli --locked`.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use eframe::egui;
use rerun::RecordingStream;
use rerun::RecordingStreamBuilder;
use rerun::blueprint::{Blueprint, ContainerLike, Grid, Spatial3DView};
use rerun::external::re_importer::UrdfTree;
use rerun::external::urdf_rs::{self, JointType};

/// Default left-hand URDF shipped via the `pro-models` submodule (ProHand, left).
/// Relative to the `utils_2_rerun/` crate root, which is the working directory
/// `cargo run` / `just run_ex05` use.
const DEFAULT_LEFT_URDF_PATH: &str =
    "../third-party/pro-models/assets/urdf/gen_1_A_L/ASY_ProHand_1AL_SIM_optimized.urdf";

/// Default right-hand URDF shipped via the `pro-models` submodule (ProHand, right).
const DEFAULT_RIGHT_URDF_PATH: &str =
    "../third-party/pro-models/assets/urdf/gen_1_A_R/ASY_ProHand_1AR_SIM_optimized.urdf";

/// Default gap (meters) between the two hands' root links along the Y axis.
const DEFAULT_GAP_M: f64 = 0.3;

/// Fallback slider range (radians) for joints that declare no usable URDF limit.
const FALLBACK_RANGE_RAD: RangeInclusive<f64> = -1.5..=1.5;

/// The view's target frame: the implicit coordinate frame of the root entity
/// path (`format!("tf#{path}")`, where the root `EntityPath` displays as `/`).
/// Each hand's bridge edge parents its root-link frame to this so both hands
/// reach the target the viewer falls back to once two disconnected robot trees
/// exist.
const VIEW_TARGET_FRAME: &str = "tf#/";

#[derive(Parser, Debug)]
#[command(name = "ex05")]
#[command(about = "Dual-hand URDF import + egui joint sliders -> Rerun viewer")]
#[command(
    long_about = "Imports BOTH ProHand hands (left + right) into a single rerun viewer, \
                  offset along the Y axis by --gap meters, and exposes a single egui window \
                  with one slider column per hand."
)]
struct Cli {
    /// Path to the LEFT hand `.urdf` (defaults to the bundled ProHand left hand).
    #[arg(long, default_value = DEFAULT_LEFT_URDF_PATH)]
    left: PathBuf,

    /// Path to the RIGHT hand `.urdf` (defaults to the bundled ProHand right hand).
    #[arg(long, default_value = DEFAULT_RIGHT_URDF_PATH)]
    right: PathBuf,

    /// Distance in meters between the two hands' root links along the Y axis.
    #[arg(long, default_value_t = DEFAULT_GAP_M)]
    gap: f64,
}

/// One actuated joint exposed as a slider.
///
/// We key on the joint `name`: the per-frame log iterates `urdf.joints()` and
/// looks each name up here for its current slider `value_rad`, so the slider no
/// longer needs to own a `Joint` clone.
struct JointSlider {
    name: String,
    value_rad: f64,
    range: RangeInclusive<f64>,
}

/// Where a hand sits in the viewer: the Y offset baked into the bridge edge that
/// connects this robot's root-link frame to the view target `tf#/`.
struct Placement {
    /// Y translation (meters) for this hand's root-link bridge edge.
    offset_y: f64,
}

/// One imported hand: everything needed to drive it from the UI and stream its
/// poses every frame. Both hands share a single recording stream and viewer, but
/// each hand owns a DISTINCT transform entity (see [`log_hand_transforms`]).
struct Hand {
    /// Human-facing label for the slider column header (e.g. `"Left"`).
    label: String,
    /// `<robot name="...">` from the URDF (e.g. `ASY_ProHand_1AL_SIM`).
    robot_name: String,
    /// Root-link frame name (`urdf.root().name`, e.g. `L_forearmbaselink1`).
    /// Used as the `child_frame` of the bridge edge to the view target.
    root_frame: String,
    /// This hand's OWN transform entity (e.g. `"left_transforms"`), distinct from
    /// every other hand's. The complete transform chain (bridge + every joint) is
    /// logged here so two hands can never replace each other's static `tf_static`
    /// chunk (see the module doc).
    transform_entity: String,
    /// Y translation (meters) for this hand's root-link bridge edge to the view
    /// target. Kept so the bridge can be re-emitted on every frame's log.
    offset_y: f64,
    /// Parsed tree, owned so the egui app does not borrow it; used for
    /// `compute_joint_transform`.
    urdf: UrdfTree,
    /// One slider per actuated (Revolute/Prismatic) joint.
    sliders: Vec<JointSlider>,
}

struct UrdfApp {
    rec: RecordingStream,
    hands: Vec<Hand>,
    /// Set once if logging fails, so we surface the error without spamming stderr.
    log_error: Option<String>,
}

impl UrdfApp {
    /// Stream every hand's complete transform chain (bridge + all joints) to its
    /// own per-hand transform entity.
    fn log_all_joint_transforms(&self) -> Result<()> {
        for hand in &self.hands {
            log_hand_transforms(&self.rec, hand)?;
        }
        Ok(())
    }
}

impl eframe::App for UrdfApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Robots:");
                for (i, hand) in self.hands.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    ui.label(format!(
                        "{} ({}, {} joints)",
                        hand.label,
                        hand.robot_name,
                        hand.sliders.len()
                    ));
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Joint sliders");
            ui.label("Move sliders to re-pose URDF links in the rerun viewer (radians/meters).");
            ui.separator();

            // One column per hand, side by side, in a single window.
            ui.columns(self.hands.len(), |cols| {
                for (hand, col) in self.hands.iter_mut().zip(cols.iter_mut()) {
                    col.heading(format!("{} — {}", hand.label, hand.robot_name));
                    col.label(format!("Actuated joints: {}", hand.sliders.len()));

                    if col.button("Zero all joints").clicked() {
                        for slider in &mut hand.sliders {
                            // Keep zero inside the joint's range (e.g. a prismatic
                            // 0.0..0.05 joint).
                            slider.value_rad =
                                0.0_f64.clamp(*slider.range.start(), *slider.range.end());
                        }
                    }

                    col.separator();

                    egui::ScrollArea::vertical()
                        .id_salt(&hand.robot_name)
                        .auto_shrink([false; 2])
                        .show(col, |col| {
                            for slider in &mut hand.sliders {
                                col.add(
                                    egui::Slider::new(&mut slider.value_rad, slider.range.clone())
                                        .text(&slider.name),
                                );
                            }
                        });
                }
            });
        });

        // After the UI has applied this frame's slider edits, push the new poses
        // for both hands.
        if self.log_error.is_none()
            && let Err(err) = self.log_all_joint_transforms()
        {
            self.log_error = Some(format!("{err:#}"));
            eprintln!("ex05: failed to log joint transforms: {err:#}");
        }

        // Interactive control surface: keep repainting so edits stream out live.
        ctx.request_repaint();
    }
}

/// Re-log a hand's COMPLETE transform chain to its OWN transform entity.
///
/// This is the heart of the dual-hand fix. The URDF importer logs every robot's
/// joint-default transforms to a single hard-coded entity (`tf_static`), and a
/// static transform chunk REPLACES — does not merge with — the prior chunk on the
/// same entity. With two robots, the second import's `tf_static` chunk wipes the
/// first robot's transforms, disconnecting the first-imported hand from the view
/// target (`tf#/`). The same replacement bites any *other* shared override
/// entity. So each hand must own a DISTINCT entity (`hand.transform_entity`) that
/// carries its WHOLE chain, independent of the overwritten `tf_static`.
///
/// We therefore log, to `hand.transform_entity`:
///   1. the bridge `Transform3D` (`parent_frame = "tf#/"`, the view target;
///      `child_frame = hand.root_frame`) with `hand.offset_y` baked into the Y
///      translation, giving the root link a real parent edge to `tf#/`; and
///   2. EVERY joint's transform — not just the actuated sliders — so the entity
///      carries the full kinematic chain. Actuated joints use their current
///      slider value; all other joints (FIXED, unsupported multi-DoF) use `0.0`.
///
/// Logged temporally (plain `log`) every egui frame. Because each hand owns its
/// entity, there is no cross-hand replacement, so static-vs-temporal no longer
/// matters for connectivity: each entity is self-contained at the current time.
fn log_hand_transforms(rec: &RecordingStream, hand: &Hand) -> Result<()> {
    // Bridge: root link frame -> view target, with the Y offset.
    let bridge = rerun::archetypes::Transform3D::update_fields()
        .with_translation([0.0, hand.offset_y as f32, 0.0])
        .with_parent_frame(VIEW_TARGET_FRAME)
        .with_child_frame(hand.root_frame.as_str());
    rec.log(hand.transform_entity.as_str(), &bridge)
        .with_context(|| format!("logging bridge for hand '{}'", hand.label))?;

    // Map actuated joint name -> current slider value; every other joint is 0.0.
    let slider_values: HashMap<&str, f64> = hand
        .sliders
        .iter()
        .map(|slider| (slider.name.as_str(), slider.value_rad))
        .collect();

    // Full chain: one transform per joint (actuated at slider value, else 0.0).
    for joint in hand.urdf.joints() {
        let value = slider_values
            .get(joint.name.as_str())
            .copied()
            .unwrap_or(0.0);
        let transform = hand
            .urdf
            .compute_joint_transform(joint, value, true)
            .with_context(|| format!("computing transform for joint '{}'", joint.name))?;
        rec.log(hand.transform_entity.as_str(), &transform)
            .with_context(|| format!("logging transform for joint '{}'", joint.name))?;
    }
    Ok(())
}

/// Rewrite pro-models mesh paths so rerun's URDF importer resolves them from
/// the `.urdf` directory (`assets/urdf/<model>/` → `../../meshes/<path>`).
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
                eprintln!("ex05: keeping original mesh path '{raw}' ({err:#})");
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
    out.push_str("# ex05: smooth vertex normals generated for shaded URDF rendering\n");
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

/// Extract a quoted attribute value (`name="..."`) from an opening tag.
fn extract_attr(open_tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = open_tag.find(&needle)? + needle.len();
    let rest = &open_tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

/// Extract the robot name from a URDF's `<robot name="...">` element.
fn extract_robot_name(urdf_xml: &str) -> Option<String> {
    let robot = urdf_xml.find("<robot")?;
    extract_attr(&urdf_xml[robot..], "name")
}

/// Strip a single accidental `urdf=`, `left=`, `right=`, or `path=` prefix
/// (e.g. from `just` passing `left=...` verbatim into argv).
fn normalize_cli_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let stripped = s
        .strip_prefix("urdf=")
        .or_else(|| s.strip_prefix("left="))
        .or_else(|| s.strip_prefix("right="))
        .or_else(|| s.strip_prefix("path="))
        .unwrap_or(&s);
    PathBuf::from(stripped)
}

/// Resolve a URDF path to an absolute, existing file, with a clear error if missing.
fn resolve_urdf_path(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).with_context(|| {
        format!(
            "could not find URDF at '{}'. Run `just run_ex05` for the default models, \
             or pass `--left <PATH>` / `--right <PATH>`. Initialize the \
             `third-party/pro-models` submodule if the default models are missing.",
            path.display()
        )
    })
}

/// Pick a slider range from a joint's URDF `<limit>`, falling back to ±1.5 when
/// the joint declares no usable limit (e.g. a `Continuous` joint, or a default
/// `lower == upper == 0` limit element).
fn slider_range(joint: &urdf_rs::Joint) -> RangeInclusive<f64> {
    if joint.limit.lower < joint.limit.upper {
        joint.limit.lower..=joint.limit.upper
    } else {
        FALLBACK_RANGE_RAD
    }
}

/// Build one slider per actuated joint (`Revolute` / `Prismatic` only).
fn build_sliders(urdf: &UrdfTree) -> Vec<JointSlider> {
    urdf.joints()
        .filter(|joint| matches!(joint.joint_type, JointType::Revolute | JointType::Prismatic))
        .map(|joint| {
            let range = slider_range(joint);
            JointSlider {
                name: joint.name.clone(),
                value_rad: 0.0_f64.clamp(*range.start(), *range.end()),
                range,
            }
        })
        .collect()
}

/// Assemble the import-ready URDF bytes: patch mesh paths and swap in cached
/// normal-augmented meshes. Meshes keep rerun's default white albedo; their
/// shading comes entirely from the vertex normals baked in above.
fn prepare_urdf(urdf_xml: &str, urdf_dir: &Path, cache_dir: &Path) -> Result<String> {
    let patched = patch_pro_models_mesh_paths(urdf_xml);
    rewrite_meshes_to_cached_normals(&patched, urdf_dir, cache_dir)
}

/// Build the `animated_urdf`-style blueprint: a single 3D view that hides the
/// duplicated collision-geometry subtree of EVERY robot via a content filter.
///
/// `robot_roots` are the root entity paths the importer logs each hand under
/// (`{robot_name}`, since both hands import with no entity-path prefix), so the
/// exclusion lines match the actual entity tree.
fn build_blueprint(robot_roots: &[&str]) -> Blueprint {
    let mut contents = vec!["/**".to_owned()];
    for root in robot_roots {
        contents.push(format!("- /{root}/collision_geometries/**"));
    }
    let view = Spatial3DView::new("ProHand URDF").with_contents(contents);
    let container: ContainerLike = view.into();
    Blueprint::new(Grid::new([container]))
}

/// Import a single URDF into the shared recording stream and build its `Hand`.
///
/// Runs the full mesh-patch + normal-cache pipeline, imports the geometry with
/// NO entity-path prefix (so the robot lands under `/{robot_name}/...`) via the
/// built-in URDF importer, and parses the tree for joint metadata. It assigns the
/// hand a DISTINCT transform entity (`"{label}_transforms"`) and stores the Y
/// offset; the actual transform chain (bridge + every joint) is streamed later by
/// [`log_hand_transforms`], not here, so this no longer logs any bridge itself.
///
/// `urdf_xml` and `robot_name` are passed in by the caller, which already read
/// the file once (to build the blueprint before spawning the viewer), so this
/// avoids re-reading the same `.urdf` from disk.
fn import_hand(
    rec: &RecordingStream,
    label: &str,
    urdf_path: &Path,
    urdf_xml: &str,
    robot_name: String,
    cache_dir: &Path,
    placement: Placement,
) -> Result<Hand> {
    let Placement { offset_y } = placement;
    let urdf_dir = urdf_path
        .parent()
        .map(Path::to_path_buf)
        .with_context(|| format!("URDF '{}' has no parent directory", urdf_path.display()))?;

    let prepared = prepare_urdf(urdf_xml, &urdf_dir, cache_dir)
        .with_context(|| format!("preparing URDF '{}' for import", urdf_path.display()))?;

    // Geometry + default transforms, logged once via the built-in URDF importer,
    // with no entity-path prefix (robot lands under `/{robot_name}/...`).
    rec.log_file_from_contents(urdf_path, prepared.into_bytes().into(), None, true)
        .with_context(|| format!("importing URDF '{}'", urdf_path.display()))?;

    // Parse the same file for joint metadata + `compute_joint_transform`.
    let urdf = UrdfTree::from_file_path(urdf_path, None)
        .with_context(|| format!("parsing URDF '{}'", urdf_path.display()))?;

    let root_frame = urdf.root().name.clone();
    let sliders = build_sliders(&urdf);

    // This hand's OWN transform entity, DISTINCT from every other hand's, so the
    // two hands' transform chunks never replace each other (see the module doc).
    let transform_entity = format!("{}_transforms", label.to_lowercase());

    Ok(Hand {
        label: label.to_owned(),
        robot_name,
        root_frame,
        transform_entity,
        offset_y,
        urdf,
        sliders,
    })
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let left_path = resolve_urdf_path(&normalize_cli_path(&cli.left))?;
    let right_path = resolve_urdf_path(&normalize_cli_path(&cli.right))?;

    // Cache lives next to the crate so it is found regardless of the cwd, and
    // `.cache/` is already git-ignored.
    let cache_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".cache/ex05_normals");
    std::fs::create_dir_all(&cache_dir)
        .with_context(|| format!("creating normal cache dir '{}'", cache_dir.display()))?;

    // Read both robot names up front so the blueprint can hide both collision
    // subtrees before we spawn the viewer.
    let left_xml = std::fs::read_to_string(&left_path)
        .with_context(|| format!("reading URDF '{}'", left_path.display()))?;
    let right_xml = std::fs::read_to_string(&right_path)
        .with_context(|| format!("reading URDF '{}'", right_path.display()))?;
    let left_name = extract_robot_name(&left_xml).unwrap_or_else(|| "robot_left".to_owned());
    let right_name = extract_robot_name(&right_xml).unwrap_or_else(|| "robot_right".to_owned());

    // Both hands import with no entity-path prefix, so each robot lands under
    // `/{robot_name}/...`; the blueprint's collision-geometry exclusions use
    // those (non-prefixed) root paths.
    let left_root = left_name.clone();
    let right_root = right_name.clone();

    // Spawn the rerun viewer (like ex01–ex03) with the blueprint applied.
    let rec = RecordingStreamBuilder::new("prohand_urdf")
        .with_blueprint(build_blueprint(&[left_root.as_str(), right_root.as_str()]))
        .spawn()?;

    // Symmetric Y-axis offset: in rerun's RUF world, +Y is to the viewer's left,
    // so the LEFT hand takes +gap/2 and the RIGHT hand takes -gap/2. This reads
    // as "left hand on the left" in the viewer.
    let half_gap = cli.gap / 2.0;
    let hands = vec![
        import_hand(
            &rec,
            "Left",
            &left_path,
            &left_xml,
            left_name,
            &cache_dir,
            Placement { offset_y: half_gap },
        )?,
        import_hand(
            &rec,
            "Right",
            &right_path,
            &right_xml,
            right_name,
            &cache_dir,
            Placement {
                offset_y: -half_gap,
            },
        )?,
    ];

    if let Err(err) = rec.flush_blocking() {
        eprintln!("ex05: flush after URDF import failed: {err:#}");
    }

    // Initial transform chain (bridge + all joints) for both hands, each to its
    // own entity, before egui starts.
    for hand in &hands {
        log_hand_transforms(&rec, hand)
            .context("logging initial joint transforms before egui starts")?;
    }

    // Teaching summary: a single-rooted kinematic tree has one more link than it
    // has joints (every non-root link is some joint's child).
    println!("Loaded {} hands into one rerun viewer:", hands.len());
    for hand in &hands {
        let link_count = hand.urdf.joints().count() + 1;
        println!(
            "  {} hand: {} — root frame '{}', {link_count} links, \
             {} actuated joints (Revolute/Prismatic)",
            hand.label,
            hand.robot_name,
            hand.root_frame,
            hand.sliders.len()
        );
    }
    println!("  gap            : {} m along Y (left +, right -)", cli.gap);
    println!("  normal cache   : {}", cache_dir.display());
    println!("Drag the sliders; transforms stream live to the rerun viewer.");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([860.0, 900.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ProHand Dual-Hand Joint Control (egui)",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(UrdfApp {
                rec,
                hands,
                log_error: None,
            }))
        }),
    )
    .map_err(|err| anyhow::anyhow!("failed to start egui app: {err}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn extracts_robot_name() {
        assert_eq!(
            extract_robot_name(r#"<robot name="ASY_ProHand_1AL_SIM">"#).as_deref(),
            Some("ASY_ProHand_1AL_SIM")
        );
        assert_eq!(extract_robot_name("<robot>"), None);
    }
}
