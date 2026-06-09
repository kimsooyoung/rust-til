//! ex06 — Tactile glove demo: 2D heatmap + 3D Points3D on a ProHand URDF
//!
//! Where ex05 imported a URDF and drove its joints, this one keeps the URDF
//! *static* and instead overlays synthetic **tactile** data on top of it from
//! two complementary angles at once, so you can correlate a flat sensor sheet
//! with the 3D hand it lives on:
//!
//!   * **2D taxel heatmap** drawn over the real glove photo
//!     (`assets/glove/hand_front_left.png`). Each taxel's pixel position comes
//!     from `assets/glove/taxel_mapping_v0.yaml` (`left_hand`); we flatten the
//!     left-hand buffer into prohand-studio's `flattenTactileData` order
//!     (segments concatenated as t_DIP, t_MCP, t_PIP, i_DIP, …, lower_palm, and
//!     within each segment in YAML insertion order) — NOT ascending USB-index
//!     order — so flat index `i` refers to the *same physical taxel* here, in
//!     the `pressures[i]` array, and in the 3D `dataOffset` layout below. We
//!     then splat a small Gaussian dot per taxel, tinted by its pressure. Each frame the photo and the
//!     heatmap are composited into one opaque RGB image logged at
//!     `tactile/2d/display` (heat color alpha-blended over the photo, bare photo
//!     where there is no contact). The bare photo is also kept once at
//!     `tactile/2d/background` for reference; the 2D view shows the composite.
//!   * **3D tactile points** (`tactile/3d/points`) placed on the imported
//!     ProHand URDF with prohand-studio-style forward kinematics: one
//!     `Points3D` dot per taxel (100 total), at the *world-space* surface
//!     location of its sensor pad. The placement ports prohand-studio's
//!     `TactileOverlay` `SEGMENTS` table — per-segment local surface offsets plus
//!     a per-axis taxel grid spread — and anchors each segment to a URDF frame
//!     computed by FK at zero joint angles (a static hand): finger segments
//!     anchor to their joint's child link (`L_i1_MCP`, `L_t2_MCP`, …), palm rows
//!     to the `L_palm1` link. The 100 world positions are precomputed once at
//!     startup, indexed by the flat `dataOffset` taxel order. Each frame the same
//!     dummy `pressures[100]` array that drives the 2D heatmap recolors and
//!     resizes the dots (`heat_color()` + radius `0.002 + p * 0.006`); taxels
//!     below a small contact threshold are dimmed so real contacts stand out. The
//!     dots are associated with the robot's root link frame via a
//!     `CoordinateFrame`, so they share the URDF's view target and land on the
//!     hand surface in the 3D view.
//!
//! Playback is a dummy 120-frame loop: two pressure hotspots wander across the
//! hand by lerping between the taxel *centroids* of each segment (thumb → fingers
//! → palm rows), so they always sweep over real sensor positions; a slow palm
//! pulse rides underneath. Every frame is pinned to the "frame" timeline via
//! `set_time_sequence` so you can scrub it in the viewer. Per frame we log the
//! composited 2D `Image`, the 3D `Points3D`, and a `tactile/max_pressure`
//! `Scalars` time series. When spawning the viewer (no `--output`) we sleep
//! ~30ms per frame so the motion animates live; when saving an `.rrd` the loop
//! writes as fast as possible.
//!
//! The URDF preparation mirrors ex05's `animated_urdf`-style import pipeline so
//! the hand looks the same in both examples:
//!
//!   * **Shared vertex-normal cache:** pro-models OBJ meshes ship without `vn`
//!     normals, so before import each mesh is rewritten with smooth per-vertex
//!     normals and the URDF `filename` is pointed at a cached `file://` copy.
//!     The cache lives in `utils_2_rerun/.cache/ex05_normals/` — the *same*
//!     directory ex05 uses, so the two examples share cached meshes instead of
//!     regenerating them.
//!   * **Default white meshes:** like ex05, no material is injected — the
//!     meshes keep rerun's default white albedo and their shading comes entirely
//!     from the vertex normals baked in above, so the hand renders the same in
//!     both examples.
//!
//! The blueprint also matches ex05's polish:
//!
//!   * **Collision filter:** the 3D `Spatial3DView` uses a content filter to hide
//!     the robot's `{robot_name}/collision_geometries/**` subtree, plus the
//!     tactile entities that should not appear in 3D — the 2D heatmap subtree
//!     `/tactile/2d/**` and the `tactile/max_pressure` time series (a `Scalars`
//!     stream with no 3D transform path). The 3D dots at `tactile/3d/points` are
//!     deliberately *kept* visible: they carry a `CoordinateFrame` tying them to
//!     the robot's root link frame, so they have a transform path to the view's
//!     target and render on the hand instead of triggering the "No transform
//!     path …" error the old un-parented `/robot/tactile` dots did.
//!   * **Dark-gradient background:** the Rust SDK's `Spatial3DView` wrapper has no
//!     `with_background` (the Python API does), so the blueprint is built and
//!     logged manually with fixed view UUIDs, letting us log a `Background`
//!     archetype (`BackgroundKind::GradientDark`) to the 3D view's blueprint path.
//!     Only the 3D view gets the gradient; the 2D heatmap and plot views keep
//!     their defaults.
//!
//! Run with `just run_ex06` to spawn the viewer (needs the rerun CLI:
//! `just install-viewer`), or `just run_ex06_save` / `--output recording_ex06.rrd`
//! to write a self-contained `.rrd` like ex04 instead of launching anything.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;
use image::GenericImageView;
use indexmap::IndexMap;
use re_sdk_types::archetypes::CoordinateFrame;
use re_sdk_types::blueprint::archetypes::{
    Background, ContainerBlueprint, ViewBlueprint, ViewContents, ViewportBlueprint,
};
use re_sdk_types::blueprint::components::{
    BackgroundKind, ContainerKind, IncludedContent, QueryExpression, ViewClass,
};
use re_sdk_types::components::Name;
use re_sdk_types::datatypes::Uuid as BlueprintUuid;
use rerun::archetypes::{Image, Points3D, Scalars};
use rerun::components::Color;
use rerun::external::re_importer::UrdfTree;
use rerun::external::re_log_types::{self, BlueprintActivationCommand, LogMsg};
use rerun::{RecordingStream, RecordingStreamBuilder, RecordingStreamResult};
use serde::Deserialize;

/// Default URDF shipped via the `pro-models` submodule (ProHand, left hand) —
/// the same default ex05 uses. Relative to the crate root.
const DEFAULT_URDF_PATH: &str =
    "../third-party/pro-models/assets/urdf/gen_1_A_L/ASY_ProHand_1AL_SIM_optimized.urdf";

/// Glove background photo and taxel mapping, relative to the crate root.
const BACKGROUND_REL: &str = "assets/glove/hand_front_left.png";
const TAXEL_MAPPING_REL: &str = "assets/glove/taxel_mapping_v0.yaml";

/// Integer factor to shrink the 1200x1200 photo (and matching heatmap) by, so a
/// 120-frame stream stays a reasonable size. Background and heatmap share these
/// dimensions so they overlay pixel-for-pixel in the 2D view.
const DOWNSCALE: u32 = 2;

/// Visual radius (in downscaled pixels) of each taxel's Gaussian dot.
const TAXEL_SPLAT_SIGMA: f32 = 6.0;

/// Order the wandering hotspots tour the hand: thumb tip→base, then index→pinky
/// (tip-to-base), then palm rows top→bottom. The hotspots lerp between these
/// segments' taxel centroids, so they always pass over real sensor locations.
/// Segments missing from the loaded mapping are simply skipped.
const HOTSPOT_TOUR: &[&str] = &[
    "t_DIP",
    "t_PIP",
    "t_MCP",
    "i_MCP",
    "i_PIP",
    "i_DIP",
    "m_DIP",
    "m_PIP",
    "m_MCP",
    "r_MCP",
    "r_PIP",
    "r_DIP",
    "p_DIP",
    "p_PIP",
    "p_MCP",
    "upper_palm",
    "middle_palm",
    "lower_palm",
];

/// Palm-row segment names, averaged into the optional slow "palm pulse" hotspot.
const PALM_SEGMENTS: [&str; 3] = ["upper_palm", "middle_palm", "lower_palm"];

/// Fraction of image width used as the wandering hotspots' Gaussian sigma — wide
/// enough to cover a segment's taxel cluster as it passes over, yet still a
/// localized "touch" rather than a whole-hand wash.
const HOTSPOT_SIGMA_FRAC: f32 = 0.06;

/// Fraction of image width used as the slow palm-pulse hotspot's Gaussian sigma.
const PALM_PULSE_SIGMA_FRAC: f32 = 0.20;

/// Total number of left-hand taxels (sum of every [`SEGMENTS`] entry's `count`).
/// Must match both the prohand-studio flat buffer length and the taxel count
/// loaded from the glove YAML.
const TAXEL_COUNT: usize = 100;

/// Flat taxel buffer layout: `(segment YAML key, capacity)` in the exact order
/// prohand-studio's `flattenTactileData` concatenates segments
/// (`gloveTactileConverter.ts`). The capacities (and hence the running offsets)
/// match the 3D [`SEGMENTS`] table's `data_offset`/`count` columns, so flat
/// index `i` refers to the same physical taxel in the loaded buffer, the 2D
/// heatmap, the `pressures[i]` array, and the 3D point cloud. [`load_taxels`]
/// pads any short segment to its capacity so this alignment holds even if the
/// YAML omits some taxels. The `flat_taxel_order_matches_segment_data_offsets`
/// test cross-checks these capacities against the `SEGMENTS` `data_offset`s.
const FLAT_SEGMENTS: &[(&str, usize)] = &[
    ("t_DIP", 6),
    ("t_MCP", 10),
    ("t_PIP", 4),
    ("i_DIP", 4),
    ("i_MCP", 2),
    ("i_PIP", 2),
    ("m_DIP", 4),
    ("m_MCP", 2),
    ("m_PIP", 2),
    ("r_DIP", 4),
    ("r_MCP", 2),
    ("r_PIP", 2),
    ("p_DIP", 4),
    ("p_MCP", 2),
    ("p_PIP", 2),
    ("upper_palm", 16),
    ("middle_palm", 16),
    ("lower_palm", 16),
];

/// URDF link the palm taxel rows anchor to (left hand). Matches prohand-studio's
/// `${prefix}_palm1` anchor for `finger == -1` segments.
const PALM_LINK: &str = "L_palm1";

/// Left-hand URDF joint names, indexed `[finger][joint]` where finger is
/// 0=thumb 1=index 2=middle 3=ring 4=pinky and joint is 0=Abd 1=MCP 2=PIP 3=DIP.
/// Ported verbatim from prohand-studio's `LEFT_HAND_MAPPINGS`
/// (`utils/fingerJointMapping.ts`); the tactile segments only use joints 1..=3.
const LEFT_JOINTS: [[&str; 4]; 5] = [
    ["L_t0_TM_abd", "L_t1_TM", "L_t2_MCP", "L_t3_DIP"],
    ["L_i0_CMC_abd", "L_i1_MCP", "L_i2_PIP", "L_i3_DIP"],
    ["L_m0_CMC_abd", "L_m1_MCP", "L_m2_PIP", "L_m3_DIP"],
    ["L_r0_CMC_abd", "L_r1_MCP", "L_r2_PIP", "L_r3_DIP"],
    ["L_p0_CMC_abd", "L_p1_MCP", "L_p2_PIP", "L_p3_DIP"],
];

/// Base radius (meters) of every 3D taxel dot, before pressure scaling.
const THREE_D_RADIUS_BASE: f32 = 0.002;
/// Pressure-driven radius gain (meters per unit normalized pressure).
const THREE_D_RADIUS_SCALE: f32 = 0.006;
/// Shared "no contact" pressure cutoff for both views: 2D taxels below it are
/// not splatted into the heatmap, and 3D taxels below it keep the base radius
/// and a dimmed color so real contacts stand out. One constant keeps the 2D and
/// 3D visibility consistent (a normalized pressure in `0.0..=1.0`).
const PRESSURE_VISIBILITY_THRESHOLD: f32 = 0.02;
/// RGB multiplier applied to a sub-threshold (inactive) taxel's heat color.
const THREE_D_DIM_FACTOR: f32 = 0.35;

/// One tactile segment ported from prohand-studio's `TactileOverlay` `SEGMENTS`
/// table (`components/viewer3d/TactileOverlay.tsx`). A segment is a rectangular
/// grid of taxels anchored to one URDF frame, with a local surface offset and a
/// per-axis grid spread. The `dataOffset` decouples display order from the flat
/// hardware buffer order, exactly as in prohand-studio.
struct SegmentDef {
    /// Finger index for [`LEFT_JOINTS`]: 0=thumb 1=index 2=middle 3=ring
    /// 4=pinky, or `-1` for the palm (anchored to [`PALM_LINK`]).
    finger: i32,
    /// Joint index into [`LEFT_JOINTS`] (1=MCP 2=PIP 3=DIP). Ignored for the
    /// palm, whose rows all share the palm link anchor.
    joint: usize,
    /// Number of taxels in this segment.
    count: usize,
    /// Start index of this segment in the flat 100-taxel buffer.
    data_offset: usize,
    /// Surface offset from the anchor frame center, in the anchor's LOCAL frame
    /// (meters). URDF-native axes — FK carries it to world space.
    offset: [f32; 3],
    /// Two-letter plane code (`"ZY"`, `"YX"`, …): first letter = grid columns
    /// axis, second = grid rows axis; the third axis is the surface normal.
    plane: &'static str,
    /// Explicit grid shape `(cols, rows)`; `cols * rows >= count`.
    grid: (usize, usize),
    /// Per-axis taxel spacing `(spacing_cols, spacing_rows)` in meters.
    grid_spacing: (f32, f32),
    /// Grid fill order mapping hardware taxel indices to grid cells (see
    /// [`generate_cell_order`]).
    grid_order: &'static str,
}

/// The prohand-studio `SEGMENTS` table, left hand. Order here is display order;
/// `data_offset` controls which hardware taxels each segment reads, so the flat
/// buffer order is Thumb[0..20] Index[20..28] Middle[28..36] Ring[36..44]
/// Pinky[44..52] Palm[52..100]. Ported from `TactileOverlay.tsx` lines 177-375.
const SEGMENTS: &[SegmentDef] = &[
    // ── Thumb (rotated anatomy — different local frame from other fingers) ──
    SegmentDef {
        finger: 0,
        joint: 1,
        count: 10,
        data_offset: 6,
        offset: [0.008, 0.0, -0.018],
        plane: "YX",
        grid: (2, 5),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-bt",
    },
    SegmentDef {
        finger: 0,
        joint: 2,
        count: 4,
        data_offset: 16,
        offset: [-0.014, 0.025, 0.0],
        plane: "ZY",
        grid: (2, 2),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-bt",
    },
    SegmentDef {
        finger: 0,
        joint: 3,
        count: 6,
        data_offset: 0,
        offset: [-0.011, 0.02, 0.0],
        plane: "ZY",
        grid: (2, 3),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-bt",
    },
    // ── Index ──
    SegmentDef {
        finger: 1,
        joint: 1,
        count: 2,
        data_offset: 24,
        offset: [0.012, -0.022, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 1,
        joint: 2,
        count: 2,
        data_offset: 26,
        offset: [0.01, -0.013, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 1,
        joint: 3,
        count: 4,
        data_offset: 20,
        offset: [0.005, -0.018, 0.0],
        plane: "ZY",
        grid: (2, 2),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-major",
    },
    // ── Middle ──
    SegmentDef {
        finger: 2,
        joint: 1,
        count: 2,
        data_offset: 32,
        offset: [0.012, -0.022, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 2,
        joint: 2,
        count: 2,
        data_offset: 34,
        offset: [0.01, -0.013, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 2,
        joint: 3,
        count: 4,
        data_offset: 28,
        offset: [0.005, -0.018, 0.0],
        plane: "ZY",
        grid: (2, 2),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-major",
    },
    // ── Ring ──
    SegmentDef {
        finger: 3,
        joint: 1,
        count: 2,
        data_offset: 40,
        offset: [0.012, -0.022, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 3,
        joint: 2,
        count: 2,
        data_offset: 42,
        offset: [0.01, -0.013, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 3,
        joint: 3,
        count: 4,
        data_offset: 36,
        offset: [0.005, -0.018, 0.0],
        plane: "ZY",
        grid: (2, 2),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-major",
    },
    // ── Pinky ──
    SegmentDef {
        finger: 4,
        joint: 1,
        count: 2,
        data_offset: 48,
        offset: [0.012, -0.016, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 4,
        joint: 2,
        count: 2,
        data_offset: 50,
        offset: [0.01, -0.013, 0.0],
        plane: "ZY",
        grid: (2, 1),
        grid_spacing: (0.006, 0.006),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: 4,
        joint: 3,
        count: 4,
        data_offset: 44,
        offset: [0.005, -0.018, 0.0],
        plane: "ZY",
        grid: (2, 2),
        grid_spacing: (0.008, 0.008),
        grid_order: "row-major",
    },
    // ── Palm (anchored to the palm link) ──
    SegmentDef {
        finger: -1,
        joint: 0,
        count: 16,
        data_offset: 52,
        offset: [0.016, -0.08, 0.0],
        plane: "ZY",
        grid: (8, 2),
        grid_spacing: (0.01, 0.01),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: -1,
        joint: 1,
        count: 16,
        data_offset: 68,
        offset: [0.016, -0.055, 0.0],
        plane: "ZY",
        grid: (8, 2),
        grid_spacing: (0.01, 0.01),
        grid_order: "row-major",
    },
    SegmentDef {
        finger: -1,
        joint: 2,
        count: 16,
        data_offset: 84,
        offset: [0.016, -0.035, 0.01],
        plane: "ZY",
        grid: (8, 2),
        grid_spacing: (0.006, 0.008),
        grid_order: "row-major",
    },
];

#[derive(Parser, Debug)]
#[command(name = "ex06")]
#[command(about = "Tactile glove demo: 2D heatmap + 3D Points3D on a ProHand URDF")]
struct Cli {
    /// Number of dummy playback frames on the "frame" timeline.
    #[arg(long, default_value_t = 120)]
    frames: i64,

    /// Path to the `.urdf` to import (defaults to the bundled ProHand left hand).
    #[arg(long, default_value = DEFAULT_URDF_PATH)]
    urdf: PathBuf,

    /// If set, save a self-contained `.rrd` to this path (like ex04) instead of
    /// spawning the viewer.
    #[arg(long)]
    output: Option<PathBuf>,
}

/// One slot in the flat 100-taxel buffer: the segment it belongs to and its
/// pixel position in the (downscaled) heatmap image space. `present` is `false`
/// for a padding placeholder — a flat slot with no mapped sensor in the YAML,
/// kept only so flat indices stay aligned with the 3D `dataOffset` table. Such
/// placeholders carry no meaningful `px`/`py`, are skipped by 2D rendering and
/// centroids, and are never assigned pressure.
struct Taxel {
    segment: String,
    px: f32,
    py: f32,
    present: bool,
}

/// One pressure hotspot in heatmap pixel space.
struct Hotspot {
    cx: f32,
    cy: f32,
    sigma: f32,
    amp: f32,
}

/// `left_hand` mapping from the taxel YAML: segment name -> (USB index -> [x, y]).
/// `glove_version` and `right_hand` are ignored by serde (unknown fields).
///
/// Both levels use [`IndexMap`] so the YAML's *insertion* order is preserved:
/// prohand-studio's `flattenTactileData` concatenates each segment's taxels in
/// file order, so re-sorting (e.g. a `BTreeMap` keyed by USB index) would
/// scramble which physical taxel each flat index refers to.
#[derive(Debug, Deserialize)]
struct GloveMapping {
    left_hand: IndexMap<String, IndexMap<u32, [f64; 2]>>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));

    // --- URDF: resolve, prepare (mesh paths + smooth normals) like ex05 ---
    let urdf_path = resolve_urdf_path(manifest, &cli.urdf)?;
    let urdf_dir = urdf_path
        .parent()
        .map(Path::to_path_buf)
        .with_context(|| format!("URDF '{}' has no parent directory", urdf_path.display()))?;
    // Share ex05's normal cache so both examples reuse the same generated meshes.
    let cache_dir = manifest.join(".cache/ex05_normals");
    std::fs::create_dir_all(&cache_dir)
        .with_context(|| format!("creating normal cache dir '{}'", cache_dir.display()))?;
    let urdf_xml = std::fs::read_to_string(&urdf_path)
        .with_context(|| format!("reading URDF '{}'", urdf_path.display()))?;
    let robot_name = extract_robot_name(&urdf_xml).unwrap_or_else(|| "robot".to_owned());
    let prepared = prepare_urdf(&urdf_xml, &urdf_dir, &cache_dir)
        .with_context(|| format!("preparing URDF '{}' for import", urdf_path.display()))?;

    // --- Tactile mapping + background photo ---
    let taxels = load_taxels(&manifest.join(TAXEL_MAPPING_REL))?;
    let (bg_rgba, width, height) = load_background(&manifest.join(BACKGROUND_REL))?;
    // Centroid-driven hotspot path: the wandering touches lerp between segment
    // centroids, so they always sweep over real taxel positions on the hand.
    let centroids = segment_centroids(&taxels);
    let tour_path = hotspot_tour_path(&centroids);
    let palm = palm_centroid(&centroids);

    // --- Recording stream: save to .rrd or spawn the viewer ---
    let builder = RecordingStreamBuilder::new("prohand_tactile");
    let saving = cli.output.is_some();
    let rec = match &cli.output {
        Some(path) => builder
            .save(path)
            .with_context(|| format!("opening '{}' for writing", path.display()))?,
        None => builder
            .spawn()
            .context("spawning rerun viewer (install it with `just install-viewer`)")?,
    };

    // Build + send the blueprint manually (the SDK's `Spatial3DView` wrapper has
    // no `with_background`, so we log a GradientDark `Background` ourselves).
    send_prohand_blueprint(&rec, &robot_name)
        .context("sending the ex06 blueprint (layout + GradientDark background)")?;

    // --- Static scene: URDF geometry + the glove photo, logged once ---
    rec.log_file_from_contents(&urdf_path, prepared.into_bytes().into(), None, true)
        .with_context(|| format!("importing URDF '{}'", urdf_path.display()))?;
    // Static reference copy of the bare photo (handy to toggle in the viewer);
    // the 2D view itself shows the per-frame composite at `tactile/2d/display`.
    rec.log_static(
        "tactile/2d/background",
        &Image::from_rgba32(bg_rgba.clone(), [width as u32, height as u32]),
    )?;

    // --- 3D taxel layout: FK at zero joint angles (static hand) ---
    // Parse the URDF for joint metadata (geometry was already imported above),
    // then precompute one world-space position per taxel via prohand-studio's
    // SEGMENTS + FK. The dots are logged once with a CoordinateFrame tying them
    // to the robot's root link frame, so they share the URDF view target.
    let urdf = UrdfTree::from_file_path(&urdf_path, None)
        .with_context(|| format!("parsing URDF '{}' for FK", urdf_path.display()))?;
    let root_frame = urdf.root().name.clone();
    let taxel_positions = compute_world_taxel_positions(&urdf, taxels.len())
        .context("precomputing world-space taxel positions via FK")?;
    rec.log_static(
        "tactile/3d/points",
        &CoordinateFrame::new(root_frame.as_str()),
    )
    .context("anchoring tactile/3d/points to the robot root frame")?;

    // --- Per-frame dummy playback ---
    let mut intensity = vec![0.0_f32; width * height];
    let mut display = vec![0u8; width * height * 3];
    let mut pressures = vec![0.0_f32; taxels.len()];

    for frame in 0..cli.frames {
        rec.set_time_sequence("frame", frame);

        let hotspots = frame_hotspots(frame, cli.frames, &tour_path, palm, width as f32);
        let mut max_pressure = 0.0_f32;
        for (taxel, slot) in taxels.iter().zip(pressures.iter_mut()) {
            // Padding placeholders have no physical sensor, so they never read
            // pressure (keeps unmapped flat slots dark in both views).
            let p = if taxel.present {
                pressure_at(taxel.px, taxel.py, &hotspots)
            } else {
                0.0
            };
            *slot = p;
            max_pressure = max_pressure.max(p);
        }

        render_display(
            &mut display,
            &mut intensity,
            &bg_rgba,
            width,
            height,
            &taxels,
            &pressures,
        );
        rec.log(
            "tactile/2d/display",
            &Image::from_rgb24(display.clone(), [width as u32, height as u32]),
        )?;

        log_tactile_points_3d(&rec, &taxel_positions, &pressures)?;
        rec.log(
            "tactile/max_pressure",
            &Scalars::new([f64::from(max_pressure)]),
        )?;

        // When spawning the live viewer, pace the stream (~30ms/frame, like ex03)
        // so the hotspots animate as they are logged. When saving an .rrd, skip
        // the sleep so the whole recording is written as fast as possible.
        if !saving {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }

    rec.flush_blocking()?;

    if saving {
        let path = cli.output.expect("output is Some when saving");
        println!(
            "Wrote {} frames to {}. Replay with `just replay_ex06` (or `rerun {}`).",
            cli.frames,
            path.display(),
            path.display()
        );
    } else {
        println!(
            "Streamed {} frames to the rerun viewer. Scrub the 'frame' timeline to \
             watch the hotspots move across the 2D heatmap and the 3D tactile points.",
            cli.frames
        );
        // Keep the process alive a while so the spawned viewer stays connected
        // after the live playback finishes (mirrors ex03's trailing sleep).
        std::thread::sleep(std::time::Duration::from_secs(8));
    }

    Ok(())
}

/// Parse the `left_hand` taxel map and flatten it into a single [`TAXEL_COUNT`]
/// buffer in prohand-studio's `flattenTactileData` order: segments concatenated
/// in [`FLAT_SEGMENTS`] order, and within each segment in YAML *insertion* order
/// (preserved by the [`IndexMap`]). Each segment is padded to its capacity with
/// placeholder slots (`present == false`, no pixel position) so the flat length
/// is always [`TAXEL_COUNT`] and flat index `i` lines up with the 3D
/// `dataOffset` table — the same index the `pressures[i]` array and the 3D point
/// cloud use. Pixel coordinates are pre-divided by [`DOWNSCALE`] to match the
/// heatmap.
fn load_taxels(path: &Path) -> Result<Vec<Taxel>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading '{}'", path.display()))?;
    let mapping: GloveMapping = serde_yaml::from_str(&text)
        .with_context(|| format!("parsing taxel YAML '{}'", path.display()))?;

    let scale = DOWNSCALE as f32;
    let mut taxels: Vec<Taxel> = Vec::with_capacity(TAXEL_COUNT);
    for &(segment, capacity) in FLAT_SEGMENTS {
        let mut filled = 0;
        if let Some(sensors) = mapping.left_hand.get(segment) {
            for (_usb_index, &[x, y]) in sensors.iter().take(capacity) {
                taxels.push(Taxel {
                    segment: segment.to_owned(),
                    px: x as f32 / scale,
                    py: y as f32 / scale,
                    present: true,
                });
                filled += 1;
            }
        }
        // Pad the segment up to its capacity so flat indices stay aligned with
        // the 3D `dataOffset` table even when the YAML omits some taxels.
        for _ in filled..capacity {
            taxels.push(Taxel {
                segment: segment.to_owned(),
                px: 0.0,
                py: 0.0,
                present: false,
            });
        }
    }

    anyhow::ensure!(
        taxels.len() == TAXEL_COUNT,
        "flat taxel buffer has {} entries, expected {TAXEL_COUNT}",
        taxels.len()
    );
    let present = taxels.iter().filter(|taxel| taxel.present).count();
    if present == 0 {
        anyhow::bail!("no left_hand taxels found in '{}'", path.display());
    }
    println!("Loaded {present}/{TAXEL_COUNT} left-hand taxels (flattenTactileData flat order).");
    Ok(taxels)
}

/// Load the glove photo, downscale it by [`DOWNSCALE`], and return packed RGBA
/// bytes plus the downscaled `(width, height)`.
fn load_background(path: &Path) -> Result<(Vec<u8>, usize, usize)> {
    let img =
        image::open(path).with_context(|| format!("opening background '{}'", path.display()))?;
    let (ow, oh) = img.dimensions();
    let (tw, th) = (ow / DOWNSCALE, oh / DOWNSCALE);
    let resized = img.resize_exact(tw, th, image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8().into_raw();
    Ok((rgba, tw as usize, th as usize))
}

/// Average pixel position of every taxel in each segment, keyed by segment name.
/// These centroids anchor the wandering hotspots to real sensor locations so the
/// heatmap always lights up where taxels actually are.
fn segment_centroids(taxels: &[Taxel]) -> BTreeMap<String, (f32, f32)> {
    let mut sums: BTreeMap<String, (f32, f32, u32)> = BTreeMap::new();
    for taxel in taxels {
        if !taxel.present {
            continue;
        }
        let entry = sums.entry(taxel.segment.clone()).or_insert((0.0, 0.0, 0));
        entry.0 += taxel.px;
        entry.1 += taxel.py;
        entry.2 += 1;
    }
    sums.into_iter()
        .map(|(seg, (sx, sy, n))| (seg, (sx / n as f32, sy / n as f32)))
        .collect()
}

/// Ordered polyline of segment centroids the hotspots travel along, following
/// [`HOTSPOT_TOUR`] but keeping only segments that actually have taxels.
fn hotspot_tour_path(centroids: &BTreeMap<String, (f32, f32)>) -> Vec<(f32, f32)> {
    HOTSPOT_TOUR
        .iter()
        .filter_map(|name| centroids.get(*name).copied())
        .collect()
}

/// Centroid of the palm (mean of whichever [`PALM_SEGMENTS`] centroids exist),
/// the location of the optional slow pulse. `None` if the mapping has no palm
/// taxels.
fn palm_centroid(centroids: &BTreeMap<String, (f32, f32)>) -> Option<(f32, f32)> {
    let palms: Vec<(f32, f32)> = PALM_SEGMENTS
        .iter()
        .filter_map(|name| centroids.get(*name).copied())
        .collect();
    if palms.is_empty() {
        return None;
    }
    let n = palms.len() as f32;
    let (sx, sy) = palms
        .iter()
        .fold((0.0, 0.0), |(ax, ay), (x, y)| (ax + x, ay + y));
    Some((sx / n, sy / n))
}

/// Position along a polyline at normalized parameter `t` in `[0, 1]`, where 0 is
/// the first waypoint and 1 the last (linear interpolation between waypoints).
/// Empty paths return the origin.
fn path_position(path: &[(f32, f32)], t: f32) -> (f32, f32) {
    match path.len() {
        0 => (0.0, 0.0),
        1 => path[0],
        n => {
            let span = (n - 1) as f32;
            let s = t.clamp(0.0, 1.0) * span;
            let i = (s.floor() as usize).min(n - 2);
            let f = s - i as f32;
            let (x0, y0) = path[i];
            let (x1, y1) = path[i + 1];
            (x0 + (x1 - x0) * f, y0 + (y1 - y0) * f)
        }
    }
}

/// The wandering pressure hotspots for a given frame, in heatmap pixel space.
/// One hotspot walks the full [`hotspot_tour_path`] once over the playback; a
/// second trails half a loop behind so two segments glow at once. When the
/// mapping has palm taxels, a wide, slow palm pulse is added on a 3x cosine
/// cycle. Because every waypoint is a taxel centroid, the hotspots are
/// guaranteed to sweep over real sensor positions on the hand outline.
fn frame_hotspots(
    frame: i64,
    frames: i64,
    path: &[(f32, f32)],
    palm: Option<(f32, f32)>,
    width: f32,
) -> Vec<Hotspot> {
    if path.is_empty() {
        return Vec::new();
    }
    let t = frame as f32 / frames.max(1) as f32;
    let sigma = width * HOTSPOT_SIGMA_FRAC;

    let (cx0, cy0) = path_position(path, t);
    let (cx1, cy1) = path_position(path, (t + 0.5).fract());
    let mut hotspots = vec![
        Hotspot {
            cx: cx0,
            cy: cy0,
            sigma,
            amp: 1.0,
        },
        Hotspot {
            cx: cx1,
            cy: cy1,
            sigma,
            amp: 0.7,
        },
    ];

    if let Some((px, py)) = palm {
        let pulse = 0.5 * (1.0 - (t * std::f32::consts::TAU * 3.0).cos());
        hotspots.push(Hotspot {
            cx: px,
            cy: py,
            sigma: width * PALM_PULSE_SIGMA_FRAC,
            amp: 0.45 * pulse,
        });
    }
    hotspots
}

/// Sum the Gaussian contribution of every hotspot at a pixel, clamped to [0, 1].
fn pressure_at(px: f32, py: f32, hotspots: &[Hotspot]) -> f32 {
    hotspots
        .iter()
        .map(|h| {
            let (dx, dy) = (px - h.cx, py - h.cy);
            h.amp * (-(dx * dx + dy * dy) / (2.0 * h.sigma * h.sigma)).exp()
        })
        .sum::<f32>()
        .clamp(0.0, 1.0)
}

/// Composite the glove photo with the per-taxel pressure heatmap into a single
/// opaque RGB image (`display`, length `w * h * 3`), reusing `intensity` as
/// scratch. Each taxel splats a small Gaussian weighted by its pressure; the
/// accumulated intensity picks a heat color that is alpha-blended over the
/// background photo — fully opaque at peak pressure, leaving the bare photo where
/// there is no contact. Logging one self-contained RGB image per frame (instead
/// of an RGBA overlay riding on a separate static background) sidesteps the 2D
/// view's image draw-order ambiguity, so the heatmap is always visible.
fn render_display(
    display: &mut [u8],
    intensity: &mut [f32],
    background_rgba: &[u8],
    w: usize,
    h: usize,
    taxels: &[Taxel],
    pressures: &[f32],
) {
    intensity.iter_mut().for_each(|v| *v = 0.0);

    let sigma = TAXEL_SPLAT_SIGMA;
    let radius = (3.0 * sigma).ceil() as i32;
    let two_sigma_sq = 2.0 * sigma * sigma;

    for (taxel, &p) in taxels.iter().zip(pressures) {
        if !taxel.present || p < PRESSURE_VISIBILITY_THRESHOLD {
            continue;
        }
        let cx = taxel.px.round() as i32;
        let cy = taxel.py.round() as i32;
        for dy in -radius..=radius {
            let y = cy + dy;
            if y < 0 || y >= h as i32 {
                continue;
            }
            for dx in -radius..=radius {
                let x = cx + dx;
                if x < 0 || x >= w as i32 {
                    continue;
                }
                let d2 = (dx * dx + dy * dy) as f32;
                let g = p * (-d2 / two_sigma_sq).exp();
                intensity[y as usize * w + x as usize] += g;
            }
        }
    }

    for (i, &iv) in intensity.iter().enumerate() {
        let v = iv.min(1.0);
        let src = i * 4;
        let dst = i * 3;
        let (br, bg, bb) = (
            background_rgba[src],
            background_rgba[src + 1],
            background_rgba[src + 2],
        );
        if v < 0.02 {
            display[dst] = br;
            display[dst + 1] = bg;
            display[dst + 2] = bb;
        } else {
            let [r, g, b] = heat_color(v);
            let a = v.powf(0.8);
            display[dst] = blend(br, r, a);
            display[dst + 1] = blend(bg, g, a);
            display[dst + 2] = blend(bb, b, a);
        }
    }
}

/// Alpha-blend foreground `fg` over background `bg` with factor `a` in `[0, 1]`.
fn blend(bg: u8, fg: u8, a: f32) -> u8 {
    (f32::from(bg) * (1.0 - a) + f32::from(fg) * a).round() as u8
}

/// Map a normalized intensity to an RGB color via a blue→cyan→green→yellow→red ramp.
fn heat_color(t: f32) -> [u8; 3] {
    const STOPS: [(f32, [f32; 3]); 5] = [
        (0.00, [0.0, 0.0, 0.5]),
        (0.25, [0.0, 0.5, 1.0]),
        (0.50, [0.0, 1.0, 0.5]),
        (0.75, [1.0, 1.0, 0.0]),
        (1.00, [1.0, 0.0, 0.0]),
    ];
    let t = t.clamp(0.0, 1.0);

    let mut i = 0;
    while i + 1 < STOPS.len() && t > STOPS[i + 1].0 {
        i += 1;
    }
    let (t0, c0) = STOPS[i];
    let (t1, c1) = STOPS[i + 1];
    let f = (t - t0) / (t1 - t0).max(1e-6);

    let lerp = |a: f32, b: f32| ((a + (b - a) * f) * 255.0) as u8;
    [lerp(c0[0], c1[0]), lerp(c0[1], c1[1]), lerp(c0[2], c1[2])]
}

/// Log the per-frame `Points3D` cloud at `tactile/3d/points`: one dot per taxel
/// at its precomputed world position, recolored/resized by `pressures[i]`.
/// Position order matches the flat `dataOffset` taxel order; `pressures` is the
/// same buffer the 2D heatmap uses, so dot `i` shares pressure `i`.
fn log_tactile_points_3d(
    rec: &rerun::RecordingStream,
    positions: &[[f32; 3]],
    pressures: &[f32],
) -> RecordingStreamResult<()> {
    let mut colors = Vec::with_capacity(positions.len());
    let mut radii = Vec::with_capacity(positions.len());

    // `positions` and `pressures` are both in flat `dataOffset` order, so zip
    // keeps dot `i` paired with pressure `i`.
    for (_position, &pressure) in positions.iter().zip(pressures) {
        let (radius, color) = tactile_point_style(pressure);
        colors.push(color);
        radii.push(radius);
    }

    rec.log(
        "tactile/3d/points",
        &Points3D::new(positions.iter().copied())
            .with_colors(colors)
            .with_radii(radii),
    )
}

/// Map a taxel pressure to a 3D dot `(radius, color)`. Active taxels use the
/// shared heat ramp and grow with pressure; sub-threshold (no-contact) taxels
/// keep the base radius and a dimmed color so real contacts stand out.
fn tactile_point_style(pressure: f32) -> (f32, Color) {
    let p = pressure.clamp(0.0, 1.0);
    let radius = THREE_D_RADIUS_BASE + p * THREE_D_RADIUS_SCALE;
    let [r, g, b] = heat_color(p);
    if p < PRESSURE_VISIBILITY_THRESHOLD {
        let dim = |c: u8| (f32::from(c) * THREE_D_DIM_FACTOR) as u8;
        (radius, Color::from_rgb(dim(r), dim(g), dim(b)))
    } else {
        (radius, Color::from_rgb(r, g, b))
    }
}

// ---------------------------------------------------------------------------
// Forward kinematics: world-space taxel layout (ported from prohand-studio's
// `TactileOverlay`). At zero joint angles every joint contributes only its
// `<origin>` transform, so a link's world pose is the product of the origin
// transforms along the chain from the URDF root down to that link. Each taxel's
// world position is then `anchor_pose * (segment.offset + grid_spread)`.
// ---------------------------------------------------------------------------

/// A row-major 4×4 affine transform (`f32`). Only the rotation 3×3 and the
/// translation column are ever populated; the bottom row stays `[0, 0, 0, 1]`.
#[derive(Clone, Copy)]
struct Mat4([f32; 16]);

impl Mat4 {
    const IDENTITY: Mat4 = Mat4([
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ]);

    /// Build a transform from a URDF `<origin>` (`rpy` then `xyz`). The rotation
    /// is `Rz(yaw) * Ry(pitch) * Rx(roll)` — the URDF convention, matching
    /// re_importer's `quat_from_rpy` (`EulerRot::ZYX`).
    fn from_rpy_xyz(rpy: [f64; 3], xyz: [f64; 3]) -> Mat4 {
        let (roll, pitch, yaw) = (rpy[0] as f32, rpy[1] as f32, rpy[2] as f32);
        let (cr, sr) = (roll.cos(), roll.sin());
        let (cp, sp) = (pitch.cos(), pitch.sin());
        let (cy, sy) = (yaw.cos(), yaw.sin());

        let (tx, ty, tz) = (xyz[0] as f32, xyz[1] as f32, xyz[2] as f32);

        Mat4([
            cy * cp,
            cy * sp * sr - sy * cr,
            cy * sp * cr + sy * sr,
            tx,
            sy * cp,
            sy * sp * sr + cy * cr,
            sy * sp * cr - cy * sr,
            ty,
            -sp,
            cp * sr,
            cp * cr,
            tz,
            0.0,
            0.0,
            0.0,
            1.0,
        ])
    }

    /// Matrix product `self * rhs`.
    fn mul(&self, rhs: &Mat4) -> Mat4 {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0_f32; 16];
        for row in 0..4 {
            for col in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += a[row * 4 + k] * b[k * 4 + col];
                }
                out[row * 4 + col] = sum;
            }
        }
        Mat4(out)
    }

    /// Transform a point (implicit `w = 1`), dropping the homogeneous component.
    fn transform_point(&self, p: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
            m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
            m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
        ]
    }
}

/// One joint's `<origin>` plus its parent link, the only metadata FK needs at
/// zero joint angles.
struct JointOrigin {
    parent: String,
    xyz: [f64; 3],
    rpy: [f64; 3],
}

/// Minimal kinematic model extracted from a [`UrdfTree`]: enough to resolve any
/// link's world pose by walking parent joints up to the root.
struct FkModel {
    /// child link name → its parent joint's origin.
    child_to_joint: BTreeMap<String, JointOrigin>,
    /// joint name → that joint's child link name.
    joint_child: BTreeMap<String, String>,
}

impl FkModel {
    /// Extract the joint origin / parent-child wiring from a parsed URDF.
    fn from_urdf(urdf: &UrdfTree) -> Self {
        let mut child_to_joint = BTreeMap::new();
        let mut joint_child = BTreeMap::new();
        for joint in urdf.joints() {
            let xyz = [
                joint.origin.xyz[0],
                joint.origin.xyz[1],
                joint.origin.xyz[2],
            ];
            let rpy = [
                joint.origin.rpy[0],
                joint.origin.rpy[1],
                joint.origin.rpy[2],
            ];
            child_to_joint.insert(
                joint.child.link.clone(),
                JointOrigin {
                    parent: joint.parent.link.clone(),
                    xyz,
                    rpy,
                },
            );
            joint_child.insert(joint.name.clone(), joint.child.link.clone());
        }
        Self {
            child_to_joint,
            joint_child,
        }
    }

    /// World pose of a link at zero joint angles: the product of origin
    /// transforms from the root down to `link`. A link with no parent joint
    /// (the root) yields the identity.
    fn link_world_pose(&self, link: &str) -> Mat4 {
        // Walk leaf → root collecting the origin transforms.
        let mut chain: Vec<&JointOrigin> = Vec::new();
        let mut cursor = link;
        while let Some(origin) = self.child_to_joint.get(cursor) {
            chain.push(origin);
            cursor = &origin.parent;
        }
        // Compose root → leaf.
        let mut pose = Mat4::IDENTITY;
        for origin in chain.iter().rev() {
            pose = pose.mul(&Mat4::from_rpy_xyz(origin.rpy, origin.xyz));
        }
        pose
    }

    /// World pose of a joint's frame (== its child link's frame), by joint name.
    fn joint_anchor_pose(&self, joint_name: &str) -> Option<Mat4> {
        let child = self.joint_child.get(joint_name)?;
        Some(self.link_world_pose(child))
    }
}

/// Resolve the `(col_axis, row_axis)` local-frame axis indices for a two-letter
/// plane code (`0=X 1=Y 2=Z`), mirroring prohand-studio's `PLANE_TO_AXES`.
/// Unknown codes fall back to the segment default `"ZY"` → `(2, 1)`.
fn plane_to_axes(plane: &str) -> (usize, usize) {
    match plane {
        "XY" => (0, 1),
        "XZ" => (0, 2),
        "YX" => (1, 0),
        "YZ" => (1, 2),
        "ZX" => (2, 0),
        "ZY" => (2, 1),
        _ => (2, 1),
    }
}

/// Ordered `(col, row)` cells for a grid fill order, ported from prohand-studio's
/// `generateCellOrder`. The full `cols * rows` traversal is generated and then
/// truncated to `count`, which yields the same prefix the early-stopping TS loop
/// produces.
fn generate_cell_order(cols: usize, rows: usize, count: usize, order: &str) -> Vec<(usize, usize)> {
    let mut cells: Vec<(usize, usize)> = Vec::with_capacity(cols * rows);
    match order {
        "row-rev" => {
            for r in 0..rows {
                for c in (0..cols).rev() {
                    cells.push((c, r));
                }
            }
        }
        "row-bt" => {
            for r in (0..rows).rev() {
                for c in 0..cols {
                    cells.push((c, r));
                }
            }
        }
        "row-bt-rev" => {
            for r in (0..rows).rev() {
                for c in (0..cols).rev() {
                    cells.push((c, r));
                }
            }
        }
        "col-major" => {
            for c in 0..cols {
                for r in 0..rows {
                    cells.push((c, r));
                }
            }
        }
        "col-rev" => {
            for c in 0..cols {
                for r in (0..rows).rev() {
                    cells.push((c, r));
                }
            }
        }
        "snake" => {
            for r in 0..rows {
                if r.is_multiple_of(2) {
                    for c in 0..cols {
                        cells.push((c, r));
                    }
                } else {
                    for c in (0..cols).rev() {
                        cells.push((c, r));
                    }
                }
            }
        }
        "snake-bt" => {
            for r in (0..rows).rev() {
                let row_from_bottom = rows - 1 - r;
                if row_from_bottom.is_multiple_of(2) {
                    for c in 0..cols {
                        cells.push((c, r));
                    }
                } else {
                    for c in (0..cols).rev() {
                        cells.push((c, r));
                    }
                }
            }
        }
        "cw" => cells = spiral_cells(cols, rows, true),
        "ccw" => cells = spiral_cells(cols, rows, false),
        // "row-major" and anything unrecognized.
        _ => {
            for r in 0..rows {
                for c in 0..cols {
                    cells.push((c, r));
                }
            }
        }
    }
    cells.truncate(count);
    cells
}

/// Outside-in spiral cell order over a `cols × rows` grid. `clockwise` selects
/// the `cw` traversal (top row L→R first); otherwise the `ccw` traversal (left
/// column top→bottom first). Mirrors prohand-studio's spiral branches.
fn spiral_cells(cols: usize, rows: usize, clockwise: bool) -> Vec<(usize, usize)> {
    let mut cells: Vec<(usize, usize)> = Vec::with_capacity(cols * rows);
    if cols == 0 || rows == 0 {
        return cells;
    }
    let (mut top, mut left) = (0_isize, 0_isize);
    let (mut bottom, mut right) = (rows as isize - 1, cols as isize - 1);
    while top <= bottom && left <= right {
        if clockwise {
            for c in left..=right {
                cells.push((c as usize, top as usize));
            }
            top += 1;
            for r in top..=bottom {
                cells.push((right as usize, r as usize));
            }
            right -= 1;
            if top <= bottom {
                for c in (left..=right).rev() {
                    cells.push((c as usize, bottom as usize));
                }
                bottom -= 1;
            }
            if left <= right {
                for r in (top..=bottom).rev() {
                    cells.push((left as usize, r as usize));
                }
                left += 1;
            }
        } else {
            for r in top..=bottom {
                cells.push((left as usize, r as usize));
            }
            left += 1;
            for c in left..=right {
                cells.push((c as usize, bottom as usize));
            }
            bottom -= 1;
            if left <= right {
                for r in (top..=bottom).rev() {
                    cells.push((right as usize, r as usize));
                }
                right -= 1;
            }
            if top <= bottom {
                for c in (left..=right).rev() {
                    cells.push((c as usize, top as usize));
                }
                top += 1;
            }
        }
    }
    cells
}

/// Per-taxel `(spread_cols, spread_rows)` offsets (meters) for a segment grid,
/// centered on the origin. Ports prohand-studio's `computeSpread` +
/// `getSpreadForSegment` (grid shape/spacing/order come straight from the
/// [`SegmentDef`], which always declares an explicit grid).
fn get_spread_for_segment(seg: &SegmentDef) -> Vec<(f32, f32)> {
    let (cols, rows) = seg.grid;
    let (sp_a, sp_b) = seg.grid_spacing;
    let cells = generate_cell_order(cols, rows, seg.count, seg.grid_order);
    cells
        .into_iter()
        .map(|(c, r)| {
            let a = (c as f32 - (cols as f32 - 1.0) / 2.0) * sp_a;
            let b = (r as f32 - (rows as f32 - 1.0) / 2.0) * sp_b;
            (a, b)
        })
        .collect()
}

/// Precompute one world-space position per taxel (length [`TAXEL_COUNT`]),
/// indexed by the flat `dataOffset` order. Each segment is anchored to a URDF
/// frame via FK at zero joint angles; every taxel is `anchor * (offset +
/// grid_spread)` with the spread applied on the plane's two local axes (left
/// hand, so no per-hand mirroring). Validates that the segments cover exactly
/// 100 taxels and that this matches the loaded YAML taxel count.
fn compute_world_taxel_positions(urdf: &UrdfTree, yaml_taxels: usize) -> Result<Vec<[f32; 3]>> {
    let total: usize = SEGMENTS.iter().map(|seg| seg.count).sum();
    anyhow::ensure!(
        total == TAXEL_COUNT,
        "SEGMENTS describe {total} taxels, expected {TAXEL_COUNT}"
    );
    anyhow::ensure!(
        total == yaml_taxels,
        "SEGMENTS describe {total} taxels but the glove YAML has {yaml_taxels}"
    );

    taxel_positions_from_fk(&FkModel::from_urdf(urdf))
}

/// Lay out all [`SEGMENTS`] taxels in world space given a resolved kinematic
/// model. Returns exactly [`TAXEL_COUNT`] positions in flat `dataOffset` order,
/// erroring if any slot is missing, written twice, or anchored to a missing
/// frame. Split out from [`compute_world_taxel_positions`] so the layout can be
/// tested against a synthetic [`FkModel`] without a real URDF on disk.
fn taxel_positions_from_fk(fk: &FkModel) -> Result<Vec<[f32; 3]>> {
    let mut positions: Vec<Option<[f32; 3]>> = vec![None; TAXEL_COUNT];

    for seg in SEGMENTS {
        let anchor = if seg.finger < 0 {
            fk.link_world_pose(PALM_LINK)
        } else {
            let joint_name = LEFT_JOINTS[seg.finger as usize][seg.joint];
            fk.joint_anchor_pose(joint_name).with_context(|| {
                format!("URDF joint '{joint_name}' not found for tactile segment")
            })?
        };

        let (axis_a, axis_b) = plane_to_axes(seg.plane);
        let spread = get_spread_for_segment(seg);
        for (t, (spread_a, spread_b)) in spread.into_iter().enumerate() {
            let mut offset = seg.offset;
            offset[axis_a] += spread_a;
            offset[axis_b] += spread_b;
            let idx = seg.data_offset + t;
            anyhow::ensure!(
                idx < TAXEL_COUNT && positions[idx].is_none(),
                "taxel index {idx} out of range or written twice (overlapping dataOffset)"
            );
            positions[idx] = Some(anchor.transform_point(offset));
        }
    }

    positions
        .into_iter()
        .enumerate()
        .map(|(i, p)| p.with_context(|| format!("taxel slot {i} was never filled by any segment")))
        .collect()
}

/// Build and send the blueprint: a 3D view (URDF + tactile points, collision
/// geometry hidden, GradientDark background), a 2D view for the heatmap overlay,
/// and a time-series view for max pressure, laid out in a grid.
///
/// The SDK's `Spatial3DView` wrapper exposes no `with_background`, and it hides
/// the random view UUID it generates, so we cannot log a `Background` archetype
/// to its `view/{uuid}/Background` path. Instead we build the whole blueprint by
/// hand (mirroring `re_sdk::blueprint`'s `View`/`Container`/`Viewport`
/// `log_to_stream` plumbing) with fixed UUIDs we control, log the `Background`
/// archetype to the 3D view's blueprint path, and ship the messages via
/// [`RecordingStream::send_blueprint`].
fn send_prohand_blueprint(rec: &RecordingStream, robot_name: &str) -> Result<()> {
    let application_id = rec
        .store_info()
        .map(|info| info.application_id().to_string())
        .unwrap_or_else(|| "prohand_tactile".to_owned());

    // A separate in-memory recording carrying only the blueprint store.
    let (bp, storage) = RecordingStreamBuilder::new(application_id)
        .recording_id(re_log_types::RecordingId::random())
        .blueprint()
        .memory()
        .context("creating in-memory blueprint stream")?;
    bp.set_time_sequence("blueprint", 0);

    // Stable UUIDs so the 3D view's Background path is known up front and the
    // viewport's root container resolves to the grid we log.
    let view_3d = blueprint_uuid(0x01);
    let view_2d = blueprint_uuid(0x02);
    let view_plot = blueprint_uuid(0x03);
    let grid = blueprint_uuid(0x10);

    // 3D view: show the URDF and the world-space tactile dots at
    // `tactile/3d/points` (anchored to the robot root frame via a
    // CoordinateFrame, so they have a transform path to the view target). Hide
    // the collision subtree, the 2D heatmap (`/tactile/2d/**`), and the
    // `tactile/max_pressure` Scalars stream (which has no 3D transform path),
    // then give the view the dark-gradient background.
    log_view_blueprint(
        &bp,
        &view_3d,
        "3D",
        "ProHand + Tactile (3D)",
        "/",
        &[
            "/**".to_owned(),
            "- /tactile/2d/**".to_owned(),
            "- /tactile/max_pressure".to_owned(),
            format!("- /{robot_name}/collision_geometries/**"),
        ],
    )?;
    bp.log(
        format!("view/{}/Background", view_3d.path),
        &Background::new(BackgroundKind::GradientDark),
    )
    .context("logging GradientDark background to the 3D view")?;

    // 2D view: show the per-frame composited photo+heatmap stream at
    // `tactile/2d/display`. We point contents at that single opaque entity
    // (rather than `$origin/**`) so the static `tactile/2d/background` image
    // never stacks on top of / under the composite and hides the heatmap.
    log_view_blueprint(
        &bp,
        &view_2d,
        "2D",
        "Tactile Heatmap (2D)",
        "/tactile/2d",
        &["$origin/display".to_owned()],
    )?;
    log_view_blueprint(
        &bp,
        &view_plot,
        "TimeSeries",
        "Max Pressure",
        "/tactile/max_pressure",
        &["$origin/**".to_owned()],
    )?;

    // Grid container holding the three views, set as the viewport root.
    let children: Vec<IncludedContent> = [&view_3d, &view_2d, &view_plot]
        .into_iter()
        .map(|v| IncludedContent::from(format!("view/{}", v.path).as_str()))
        .collect();
    bp.log(
        format!("container/{}", grid.path),
        &ContainerBlueprint::new(ContainerKind::Grid).with_contents(children),
    )
    .context("logging the grid container")?;
    bp.log(
        "viewport",
        &ViewportBlueprint::new().with_root_container(BlueprintUuid::from(grid.bytes)),
    )
    .context("logging the viewport blueprint")?;

    // Hand the collected messages to the recording, activating immediately.
    let msgs = storage.take();
    let blueprint_id = msgs
        .iter()
        .find_map(|msg| match msg {
            LogMsg::SetStoreInfo(info) => Some(info.info.store_id.clone()),
            _ => None,
        })
        .context("blueprint stream produced no SetStoreInfo message")?;
    rec.send_blueprint(
        msgs,
        BlueprintActivationCommand {
            blueprint_id,
            make_active: true,
            make_default: true,
        },
    );
    Ok(())
}

/// A blueprint UUID we control: the raw 16 bytes (for `RootContainer`) plus the
/// matching canonical hyphenated string (for the `view/`/`container/` path).
struct BlueprintId {
    bytes: [u8; 16],
    path: String,
}

/// Mint a deterministic, valid-looking v4 UUID distinguished only by `tag`.
/// The bytes and the formatted string are kept in sync so the viewer can match
/// a `RootContainer`'s bytes against the container's path string.
fn blueprint_uuid(tag: u8) -> BlueprintId {
    // Fixed namespace bytes for ex06's blueprint; `tag` makes each id unique.
    // Byte 6's high nibble (0x4_) marks version 4 and byte 8 (0x80) the variant,
    // so the result parses as a normal UUID.
    let bytes: [u8; 16] = [
        0xe0, 0x06, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        tag,
    ];
    let path = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    );
    BlueprintId { bytes, path }
}

/// Log one view's `ViewContents` + `ViewBlueprint` to the blueprint stream,
/// matching what `re_sdk::blueprint::View::log_to_stream` emits.
fn log_view_blueprint(
    bp: &RecordingStream,
    id: &BlueprintId,
    class_identifier: &str,
    display_name: &str,
    origin: &str,
    contents: &[String],
) -> Result<()> {
    bp.log(
        format!("view/{}/ViewContents", id.path),
        &ViewContents::new(contents.iter().map(|q| QueryExpression(q.as_str().into()))),
    )
    .with_context(|| format!("logging contents for view '{display_name}'"))?;

    bp.log(
        format!("view/{}", id.path),
        &ViewBlueprint::new(ViewClass(class_identifier.into()))
            .with_display_name(Name(display_name.into()))
            .with_space_origin(origin.to_owned()),
    )
    .with_context(|| format!("logging blueprint for view '{display_name}'"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// URDF preparation helpers (copied inline from ex05): patch pro-models mesh
// paths and rewrite each mesh to a cached, normal-augmented OBJ so the imported
// hand renders shaded rather than flat. See ex05 for the full rationale.
// ---------------------------------------------------------------------------

/// Resolve the URDF path to an absolute, existing file (joining the crate root
/// for relative paths so the default works regardless of cwd).
fn resolve_urdf_path(manifest: &Path, path: &Path) -> Result<PathBuf> {
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        manifest.join(path)
    };
    std::fs::canonicalize(&candidate).with_context(|| {
        format!(
            "could not find URDF at '{}'. Pass `--urdf <path>` or initialize the \
             `third-party/pro-models` submodule if the default model is missing.",
            candidate.display()
        )
    })
}

/// Assemble the import-ready URDF bytes: patch mesh paths and swap in cached
/// normal-augmented meshes. Like ex05, no material is injected — the meshes keep
/// rerun's default white albedo and their shading comes entirely from the vertex
/// normals baked in above.
fn prepare_urdf(urdf_xml: &str, urdf_dir: &Path, cache_dir: &Path) -> Result<String> {
    let patched = patch_pro_models_mesh_paths(urdf_xml);
    rewrite_meshes_to_cached_normals(&patched, urdf_dir, cache_dir)
}

/// Rewrite pro-models mesh paths so rerun's URDF importer resolves them from the
/// `.urdf` directory (`assets/urdf/<model>/` → `../../meshes/<path>`).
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

/// Return a path to an OBJ guaranteed to have vertex normals, caching a
/// normal-augmented copy keyed by source path + size + mtime when needed.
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

/// 64-bit FNV-1a hash — small, dependency-free, and deterministic across runs.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Map a 3D [`SegmentDef`] back to its glove-YAML segment key, so the
    /// `data_offset`/`count` table can be turned into the expected flat
    /// segment-per-index ownership the loader must reproduce.
    fn segment_yaml_name(seg: &SegmentDef) -> &'static str {
        if seg.finger < 0 {
            return match seg.joint {
                0 => "upper_palm",
                1 => "middle_palm",
                _ => "lower_palm",
            };
        }
        match (seg.finger, seg.joint) {
            (0, 1) => "t_MCP",
            (0, 2) => "t_PIP",
            (0, 3) => "t_DIP",
            (1, 1) => "i_MCP",
            (1, 2) => "i_PIP",
            (1, 3) => "i_DIP",
            (2, 1) => "m_MCP",
            (2, 2) => "m_PIP",
            (2, 3) => "m_DIP",
            (3, 1) => "r_MCP",
            (3, 2) => "r_PIP",
            (3, 3) => "r_DIP",
            (4, 1) => "p_MCP",
            (4, 2) => "p_PIP",
            (4, 3) => "p_DIP",
            other => panic!("unmapped finger/joint {other:?}"),
        }
    }

    /// Regression test for the 2D/3D taxel-ordering blocker: the flat buffer the
    /// loader produces must place each taxel at the index the 3D `SEGMENTS`
    /// `data_offset` table assigns to that segment. Built from the real embedded
    /// glove mapping. This FAILS on the old USB-sorted loader (flat index 0 was
    /// the lowest USB index, `t_MCP` 6, not `t_DIP`) and PASSES once the loader
    /// emits `flattenTactileData` order.
    #[test]
    fn flat_taxel_order_matches_segment_data_offsets() {
        // Expected segment owner per flat index, straight from the 3D table.
        let mut expected: Vec<&str> = vec![""; TAXEL_COUNT];
        for seg in SEGMENTS {
            let name = segment_yaml_name(seg);
            for t in 0..seg.count {
                let idx = seg.data_offset + t;
                assert!(expected[idx].is_empty(), "flat index {idx} owned twice");
                expected[idx] = name;
            }
        }
        assert!(
            expected.iter().all(|name| !name.is_empty()),
            "SEGMENTS leave a flat slot unowned"
        );

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(TAXEL_MAPPING_REL);
        let taxels = load_taxels(&path).expect("loading the embedded glove mapping");
        assert_eq!(taxels.len(), TAXEL_COUNT);

        for (i, taxel) in taxels.iter().enumerate() {
            assert_eq!(
                taxel.segment, expected[i],
                "flat index {i}: loader segment '{}' != dataOffset owner '{}'",
                taxel.segment, expected[i]
            );
        }
        // The v0 mapping is fully populated, so every flat slot is a real sensor.
        assert!(
            taxels.iter().all(|taxel| taxel.present),
            "embedded v0 mapping should fill all 100 taxels"
        );
    }

    #[test]
    fn pressure_peaks_at_hotspot_center() {
        let hotspots = [Hotspot {
            cx: 100.0,
            cy: 100.0,
            sigma: 20.0,
            amp: 1.0,
        }];
        let center = pressure_at(100.0, 100.0, &hotspots);
        let far = pressure_at(300.0, 300.0, &hotspots);
        assert!((center - 1.0).abs() < 1e-6);
        assert!(far < 0.01);
    }

    fn taxel(segment: &str, px: f32, py: f32) -> Taxel {
        Taxel {
            segment: segment.to_owned(),
            px,
            py,
            present: true,
        }
    }

    #[test]
    fn segment_centroids_average_taxel_positions() {
        let taxels = vec![
            taxel("i_MCP", 10.0, 20.0),
            taxel("i_MCP", 30.0, 40.0),
            taxel("t_DIP", 100.0, 200.0),
        ];
        let centroids = segment_centroids(&taxels);
        assert_eq!(centroids["i_MCP"], (20.0, 30.0));
        assert_eq!(centroids["t_DIP"], (100.0, 200.0));
    }

    #[test]
    fn tour_path_follows_order_and_skips_missing() {
        // Only three segments present, deliberately out of tour order.
        let taxels = vec![
            taxel("i_MCP", 10.0, 10.0),
            taxel("t_DIP", 1.0, 1.0),
            taxel("upper_palm", 50.0, 60.0),
        ];
        let centroids = segment_centroids(&taxels);
        let path = hotspot_tour_path(&centroids);
        // HOTSPOT_TOUR orders t_DIP before i_MCP before upper_palm.
        assert_eq!(path, vec![(1.0, 1.0), (10.0, 10.0), (50.0, 60.0)]);
    }

    #[test]
    fn palm_centroid_averages_present_palm_rows() {
        let taxels = vec![
            taxel("upper_palm", 0.0, 0.0),
            taxel("lower_palm", 100.0, 200.0),
            taxel("i_MCP", 999.0, 999.0),
        ];
        let centroids = segment_centroids(&taxels);
        assert_eq!(palm_centroid(&centroids), Some((50.0, 100.0)));

        let no_palm = segment_centroids(&[taxel("i_MCP", 1.0, 1.0)]);
        assert_eq!(palm_centroid(&no_palm), None);
    }

    #[test]
    fn path_position_interpolates_between_waypoints() {
        let path = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(path_position(&path, 0.0), (0.0, 0.0));
        assert_eq!(path_position(&path, 1.0), (10.0, 10.0));
        // t = 0.25 -> quarter along a 2-segment path -> halfway through seg 0.
        assert_eq!(path_position(&path, 0.25), (5.0, 0.0));
        // Degenerate cases.
        assert_eq!(path_position(&[], 0.5), (0.0, 0.0));
        assert_eq!(path_position(&[(7.0, 9.0)], 0.5), (7.0, 9.0));
    }

    #[test]
    fn hotspots_sweep_over_real_taxel_locations() {
        // A few segments along the hand; the primary hotspot should produce
        // strong pressure on at least one segment's taxels on some frame.
        let taxels = vec![
            taxel("t_DIP", 50.0, 350.0),
            taxel("i_MCP", 250.0, 220.0),
            taxel("upper_palm", 300.0, 320.0),
        ];
        let centroids = segment_centroids(&taxels);
        let path = hotspot_tour_path(&centroids);
        let palm = palm_centroid(&centroids);
        let width = 600.0;
        let frames = 60;

        // For each taxel, the peak pressure across the loop must be high — the
        // hotspot path passes directly over every centroid.
        for t in &taxels {
            let peak = (0..frames)
                .map(|f| {
                    let hs = frame_hotspots(f, frames, &path, palm, width);
                    pressure_at(t.px, t.py, &hs)
                })
                .fold(0.0_f32, f32::max);
            assert!(
                peak > 0.5,
                "taxel in {} never got pressed (peak {peak})",
                t.segment
            );
        }
    }

    #[test]
    fn frame_hotspots_empty_path_yields_none() {
        assert!(frame_hotspots(0, 10, &[], None, 600.0).is_empty());
    }

    #[test]
    fn heat_color_ramp_endpoints() {
        assert_eq!(heat_color(0.0), [0, 0, 127]);
        assert_eq!(heat_color(1.0), [255, 0, 0]);
    }

    #[test]
    fn parses_face_vertex_indices() {
        assert_eq!(parse_face_indices("2 1 3", 0), [1, 0, 2]);
        assert_eq!(parse_face_indices("1/2/3 4//5 6", 0), [0, 3, 5]);
        assert_eq!(parse_face_indices("-1 -2 -3", 3), [2, 1, 0]);
    }

    #[test]
    fn extracts_robot_name() {
        assert_eq!(
            extract_robot_name(r#"<robot name="ASY_ProHand_1AL_SIM">"#).as_deref(),
            Some("ASY_ProHand_1AL_SIM")
        );
        assert_eq!(extract_robot_name("<robot>"), None);
    }

    #[test]
    fn segments_cover_exactly_100_taxels_without_overlap() {
        let total: usize = SEGMENTS.iter().map(|seg| seg.count).sum();
        assert_eq!(total, TAXEL_COUNT);

        // Every flat slot 0..100 is claimed by exactly one segment.
        let mut claimed = [false; TAXEL_COUNT];
        for seg in SEGMENTS {
            for t in 0..seg.count {
                let idx = seg.data_offset + t;
                assert!(idx < TAXEL_COUNT, "data_offset out of range");
                assert!(!claimed[idx], "taxel {idx} claimed twice");
                claimed[idx] = true;
            }
        }
        assert!(claimed.iter().all(|&c| c), "some taxel slot unclaimed");
    }

    #[test]
    fn mat4_identity_and_yaw_rotation() {
        let p = [1.0, 2.0, 3.0];
        assert_eq!(Mat4::IDENTITY.transform_point(p), p);

        // +90° yaw about Z maps +X → +Y, plus a translation.
        let m = Mat4::from_rpy_xyz([0.0, 0.0, std::f64::consts::FRAC_PI_2], [10.0, 0.0, 0.0]);
        let out = m.transform_point([1.0, 0.0, 0.0]);
        assert!((out[0] - 10.0).abs() < 1e-5, "x = {}", out[0]);
        assert!((out[1] - 1.0).abs() < 1e-5, "y = {}", out[1]);
        assert!(out[2].abs() < 1e-5, "z = {}", out[2]);
    }

    #[test]
    fn mat4_mul_composes_translations() {
        let a = Mat4::from_rpy_xyz([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = Mat4::from_rpy_xyz([0.0, 0.0, 0.0], [0.0, 2.0, 0.0]);
        // (a * b) applied to origin = a's translation + b's translation.
        let out = a.mul(&b).transform_point([0.0, 0.0, 0.0]);
        assert!((out[0] - 1.0).abs() < 1e-6);
        assert!((out[1] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn plane_axes_match_prohand_studio() {
        assert_eq!(plane_to_axes("ZY"), (2, 1));
        assert_eq!(plane_to_axes("YX"), (1, 0));
        assert_eq!(plane_to_axes("XY"), (0, 1));
        // Unknown falls back to the default plane.
        assert_eq!(plane_to_axes("??"), (2, 1));
    }

    #[test]
    fn cell_order_row_major_and_row_bt() {
        // 2 cols × 2 rows, row-major: top row L→R then bottom row.
        assert_eq!(
            generate_cell_order(2, 2, 4, "row-major"),
            vec![(0, 0), (1, 0), (0, 1), (1, 1)]
        );
        // row-bt: bottom row first, L→R.
        assert_eq!(
            generate_cell_order(2, 2, 4, "row-bt"),
            vec![(0, 1), (1, 1), (0, 0), (1, 0)]
        );
        // Truncated to `count`.
        assert_eq!(
            generate_cell_order(2, 2, 2, "row-major"),
            vec![(0, 0), (1, 0)]
        );
    }

    #[test]
    fn spread_is_centered_and_nonzero_for_a_grid() {
        // Thumb MCP: 2×5 grid, 8mm spacing, 10 taxels.
        let seg = &SEGMENTS[0];
        let spread = get_spread_for_segment(seg);
        assert_eq!(spread.len(), seg.count);

        // A multi-cell grid must produce some non-zero offsets.
        assert!(
            spread
                .iter()
                .any(|&(a, b)| a.abs() > 1e-6 || b.abs() > 1e-6),
            "spread is all zeros"
        );

        // Symmetric grid → offsets sum to ~0 on each axis.
        let (sum_a, sum_b) = spread
            .iter()
            .fold((0.0_f32, 0.0_f32), |(sa, sb), &(a, b)| (sa + a, sb + b));
        assert!(sum_a.abs() < 1e-4, "col offsets not centered: {sum_a}");
        assert!(sum_b.abs() < 1e-4, "row offsets not centered: {sum_b}");
    }

    /// Synthetic kinematic model exposing every URDF frame the [`SEGMENTS`] table
    /// anchors to, so the layout can be exercised without a URDF on disk. Each
    /// anchor gets a distinct origin so finger taxels land away from the palm.
    fn synthetic_fk() -> FkModel {
        let mut child_to_joint = BTreeMap::new();
        let mut joint_child = BTreeMap::new();

        child_to_joint.insert(
            PALM_LINK.to_owned(),
            JointOrigin {
                parent: "root".to_owned(),
                xyz: [0.0, 0.0, 0.0],
                rpy: [0.0, 0.0, 0.0],
            },
        );

        for (i, seg) in SEGMENTS.iter().enumerate() {
            if seg.finger < 0 {
                continue;
            }
            let name = LEFT_JOINTS[seg.finger as usize][seg.joint];
            let child = format!("{name}_child");
            child_to_joint.insert(
                child.clone(),
                JointOrigin {
                    parent: "root".to_owned(),
                    xyz: [0.01 * i as f64, 0.02, 0.0],
                    rpy: [0.0, 0.0, 0.0],
                },
            );
            joint_child.insert(name.to_owned(), child);
        }

        FkModel {
            child_to_joint,
            joint_child,
        }
    }

    #[test]
    fn fk_layout_produces_exactly_100_positions() {
        let positions = taxel_positions_from_fk(&synthetic_fk()).expect("layout should succeed");
        assert_eq!(positions.len(), TAXEL_COUNT);
        assert!(
            positions.iter().all(|p| p.iter().all(|c| c.is_finite())),
            "all positions must be finite"
        );
    }

    #[test]
    fn fk_layout_spreads_a_segment_across_distinct_points() {
        let positions = taxel_positions_from_fk(&synthetic_fk()).expect("layout should succeed");
        // Thumb MCP fills flat slots 6..16 — its taxels must not collapse to a
        // single point (the grid spread separates them).
        let seg = &SEGMENTS[0];
        let first = positions[seg.data_offset];
        let distinct = (1..seg.count).any(|t| positions[seg.data_offset + t] != first);
        assert!(distinct, "segment taxels collapsed to one point");
    }

    #[test]
    fn fk_link_world_pose_composes_chain() {
        // child ← mid ← root, each a +X translation; world pose stacks them.
        let mut child_to_joint = BTreeMap::new();
        child_to_joint.insert(
            "mid".to_owned(),
            JointOrigin {
                parent: "root".to_owned(),
                xyz: [1.0, 0.0, 0.0],
                rpy: [0.0, 0.0, 0.0],
            },
        );
        child_to_joint.insert(
            "leaf".to_owned(),
            JointOrigin {
                parent: "mid".to_owned(),
                xyz: [0.0, 1.0, 0.0],
                rpy: [0.0, 0.0, 0.0],
            },
        );
        let fk = FkModel {
            child_to_joint,
            joint_child: BTreeMap::new(),
        };
        let out = fk.link_world_pose("leaf").transform_point([0.0, 0.0, 0.0]);
        assert!((out[0] - 1.0).abs() < 1e-6, "x = {}", out[0]);
        assert!((out[1] - 1.0).abs() < 1e-6, "y = {}", out[1]);
    }
}
