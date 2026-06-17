//! # ex05 — Stateful widgets: `ListState`, `TableState`, selection vs. activation
//!
//! Lesson four built the four *static* widgets and rendered a [`List`]
//! deliberately as **plain display** — no selection, no scrolling. It left a
//! promissory note: "interactive selection and scrolling are ex05." This is
//! that lesson. The subject is the **stateful widget**: a widget you render
//! with [`Frame::render_stateful_widget`] instead of [`Frame::render_widget`],
//! threading through a piece of state that *you own* and that *persists across
//! frames*.
//!
//! ## Static vs. stateful — what actually changes
//!
//! In ex04 a widget carried everything it needed to draw itself; you handed it
//! to [`Frame::render_widget`] and that was the whole story. A [`List`] drawn
//! that way has no notion of a "current" row.
//!
//! A **stateful** widget splits that into two halves:
//!
//! * The **widget value** ([`List`], [`Table`]) is still rebuilt from scratch
//!   every frame — it is cheap, immutable description, exactly like the static
//!   widgets. It does *not* remember anything between frames.
//! * The **state value** ([`ListState`], [`TableState`]) is a *separate*,
//!   long-lived struct that **you** own in your loop state and hand in by
//!   `&mut` on each render. It holds two things that must survive across
//!   frames: the **selected index** and the **scroll offset** (which row is at
//!   the top of the visible window).
//!
//! You render it with:
//!
//! ```ignore
//! frame.render_stateful_widget(list, area, &mut self.list_state);
//! ```
//!
//! The `&mut state` is the whole point. The widget reads the selected index to
//! decide which row to highlight, and — crucially — it *writes back* the scroll
//! offset it computed. So the next time you build a fresh `List`, the state you
//! pass in already knows where the window was, and the selection stays put.
//!
//! ## How selection drives auto-scrolling
//!
//! You never compute the scroll offset yourself. You only ever move the
//! *selected index*; the widget does the scrolling math at render time. When
//! the selection moves past the bottom (or above the top) of the currently
//! visible window, the widget bumps the stored offset just enough to bring the
//! selected row back into view, then persists that new offset in the state.
//!
//! That is why this lesson packs the table with **more rows than fit on screen
//! at once**: only when the list is taller than its pane can you *see* the
//! auto-scroll happen as the selection walks off the visible edge.
//!
//! ## The new idea: *selecting* a row vs. *activating* it
//!
//! This is the one genuinely new concept beyond ex04's plain list. A list
//! cursor actually carries **two distinct notions**, and conflating them is a
//! classic UI bug:
//!
//! * The **cursor / selected index** — what the [`ListState`] tracks. It moves
//!   with the arrow / vi keys and is purely "what row am I *hovering*." Moving
//!   the cursor has no side effects beyond the highlight scrolling into view.
//! * The **active (committed) index** — a *separate* index this lesson stores
//!   alongside the `ListState` ([`LoopState::active`]). It only changes when you
//!   press **`Enter`** while the LIST pane is focused, which copies the cursor
//!   into it: "load *this* subsystem." This is the value the rest of the UI
//!   (here, the right pane) actually reacts to.
//!
//! Keeping them apart means you can scroll the cursor up and down the list
//! *without* disturbing whatever is loaded on the right — exactly how a file
//! browser lets you arrow over names without opening every one. The list marks
//! the two differently: the cursor is the usual reverse-video highlight, while
//! the active row gets a `"● "` prefix and a colored name, so you can see both
//! at once even when they are different rows.
//!
//! ## Right pane — a *live* preview of the active subsystem
//!
//! The right [`Table`] shows the joints of the **active** subsystem, and its
//! numbers **animate every frame** so the pane visibly feels alive. The values
//! are a **time-driven dummy signal**, not real telemetry — but they are
//! *deterministic*: there is no RNG anywhere. Each frame we read
//! `t = start.elapsed().as_secs_f64()` (a plain [`std::time::Instant`] captured
//! at startup — ordinary app code, unlike the workflow scripts elsewhere in the
//! repo where wall-clock reads are discouraged) and compute, per joint:
//!
//! ```text
//! position = base + amp * sin(2π·freq·t + phase)
//! velocity = amp · 2π·freq · cos(2π·freq·t + phase)   // analytic d/dt of position
//! effort   = effort_base + effort_amp * |sin(2π·freq·t + phase)|
//! ```
//!
//! The per-joint `phase`, `freq`, `base`, and `amp` are derived *purely from the
//! joint's index* (e.g. `phase = index * 0.5`), so every joint moves on its own
//! schedule — they do not march in lockstep — yet the whole thing is fully
//! reproducible run to run. **Velocity is the analytic derivative of position**
//! on purpose: a real encoder's reported velocity is the rate of change of its
//! position, so deriving one from the other (rather than rolling an independent
//! signal) keeps the two columns physically consistent — when position is at a
//! peak, velocity crosses zero, just like the real thing.
//!
//! Crucially, animating the values must **not** disturb navigation: each frame
//! we rebuild only the *row values* from `t`; the [`TableState`] (selection +
//! scroll offset) stays owned in [`LoopState`] and persists untouched, so you
//! can park the table cursor on a row and watch *that* row's numbers move.
//!
//! ## Switching subsystems safely
//!
//! Subsystems have **different joint counts**. If the table cursor is on row 12
//! and you activate a subsystem with only 4 joints, row 12 no longer exists.
//! So on every activation we **clamp the table selection** into the new
//! subsystem's range (resetting to row 0 here), which also keeps the
//! auto-scroll offset honest. All the index math is panic-free:
//! [`usize::saturating_sub`], bounds-checked adds, and empty-collection guards
//! mean an index can never run past its data.
//!
//! ## Focus model
//!
//! Exactly **one** pane is focused at a time, and the arrow keys act on the
//! focused pane's state. `Tab` and `BackTab` switch focus between the List and
//! the Table. The focused pane is made obvious two ways: its [`Block`] gets a
//! brighter, bold border style, and its title carries a `[focused]` marker.
//! `Enter` is only meaningful when the **List** pane is focused (there is
//! nothing to "activate" from the table).
//!
//! ## Navigation — and the clamp-vs-wrap choice
//!
//! Up/`k` selects the previous row, Down/`j` the next; `Home`/`g` jumps to the
//! first row and `End`/`G` to the last. **This lesson clamps at the ends** (it
//! does *not* wrap from the last row back to the first). Clamping is the
//! clearer teaching choice here: pressing Down at the bottom simply does
//! nothing, so the learner can hold the key and *watch the window scroll to the
//! end and stop*, rather than having the selection teleport back to the top.
//!
//! ## Scoping — what this lesson still defers
//!
//! Like every lesson before ex08, state lives in a single **loop-local struct**
//! ([`LoopState`]), not the full App / state-vs-render architecture. And note
//! that the live right pane here is still a *preview*: the numbers are a
//! deterministic time function, **not** real data. Genuinely live telemetry —
//! over async tasks, IPC, or `sysinfo` — arrives in later lessons (ex09 / ex10).
//! This lesson is still fundamentally about StatefulWidget navigation; the
//! animation just makes the selection-vs-activation distinction tangible.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex04: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live. Anything written to stdout lands *on top of* the rendered
//! frame and corrupts it. Everything we want to observe — which pane is
//! focused, the cursor index, the active subsystem, the scrolling — is drawn
//! into the UI instead.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex05
//! cargo run -p ex05_stateful_list_table
//! ```
//!
//! Keys: `Tab` / `BackTab` switch the focused pane; `Up`/`k` and `Down`/`j`
//! move the cursor (clamped at the ends); `Home`/`g` and `End`/`G` jump to
//! first / last; `Enter` (List focused) loads the cursor's subsystem into the
//! live right pane. Press `q`, `Esc`, or `Ctrl-C` to quit.

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState,
};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. Unlike ex01–ex04 this lesson *animates* (the right pane is
/// recomputed from elapsed time every frame), so the timeout doubles as the
/// animation refresh rate: ~60 ms is fast enough to look smooth without
/// busy-spinning, and [`event::poll`] still gates [`event::read`] so we never
/// spin the CPU when nothing is happening.
const TICK: Duration = Duration::from_millis(60);

/// Which pane the arrow keys currently drive. A 2-variant enum (rather than a
/// bare bool) keeps the `match`es over it exhaustive and the intent named: add
/// a third pane later and the compiler points at every place that must handle
/// it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The left pane — the stateful [`List`] of subsystems.
    List,
    /// The right pane — the stateful [`Table`] of robot joints.
    Table,
}

impl Focus {
    /// Flip focus to the other pane. With only two panes, `Tab` and `BackTab`
    /// both just toggle.
    fn toggled(self) -> Self {
        match self {
            Focus::List => Focus::Table,
            Focus::Table => Focus::List,
        }
    }
}

/// The static *description* of one robot joint: a name plus the parameters used
/// to synthesize its animated signal. The live Position / Velocity / Effort
/// numbers are **not** stored here — they are recomputed from elapsed time each
/// frame (see [`JointSpec::sample`]). What lives here is only the per-joint
/// shape of that signal, all derived deterministically from the joint's index
/// in [`JointSpec::new`].
struct JointSpec {
    /// Joint name, e.g. `"shoulder_pan"`.
    name: &'static str,
    /// Centre of the position swing, in radians.
    base: f64,
    /// Half-amplitude of the position swing, in radians.
    amp: f64,
    /// Oscillation frequency, in hertz.
    freq: f64,
    /// Phase offset, in radians, so joints do not move in lockstep.
    phase: f64,
}

/// A single sampled joint reading at one instant: the values the table actually
/// renders. Produced fresh each frame by [`JointSpec::sample`]; never stored.
struct JointSample {
    /// Joint position in radians.
    position: f64,
    /// Joint velocity in radians per second.
    velocity: f64,
    /// Joint effort (torque) in newton-metres.
    effort: f64,
}

impl JointSpec {
    /// Build a joint's animation shape deterministically from `name` and its
    /// `index` within its subsystem. Deriving every parameter from `index`
    /// means no RNG is needed and the motion is reproducible run to run, while
    /// the spread of `phase`/`freq` still makes neighbouring joints visibly
    /// move out of step with each other.
    fn new(index: usize, name: &'static str) -> Self {
        let i = index as f64;
        Self {
            name,
            // A gentle per-joint bias so resting positions differ.
            base: 0.10 * (i % 5.0) - 0.20,
            // Amplitudes stay in a plausible joint range (~0.2–0.35 rad).
            amp: 0.20 + 0.05 * (i % 4.0),
            // Frequencies fan out (~0.15–0.5 Hz) so periods don't align.
            freq: 0.15 + 0.05 * (i % 3.0),
            // Per-joint phase offset: the key to breaking lockstep.
            phase: i * 0.5,
        }
    }

    /// Sample this joint's position / velocity / effort at elapsed time `t`
    /// (seconds). Velocity is the **analytic derivative** of position, so the
    /// two columns are physically consistent (velocity crosses zero exactly at
    /// the position peaks). Effort is a bounded `|sin|` envelope on a small
    /// baseline, kept in a plausible torque range.
    fn sample(&self, t: f64) -> JointSample {
        let omega = TAU * self.freq;
        let angle = omega * t + self.phase;
        let position = self.base + self.amp * angle.sin();
        // d/dt of `amp * sin(omega*t + phase)` is `amp * omega * cos(...)`.
        let velocity = self.amp * omega * angle.cos();
        // Bounded, always-positive-ish effort: baseline + |sin| envelope.
        let effort = 0.30 + 4.5 * angle.sin().abs();
        JointSample {
            position,
            velocity,
            effort,
        }
    }
}

/// One robot subsystem: a labelled group of joints. The left list shows the
/// names; activating one (Enter) makes its `joints` the right pane's live
/// table.
struct Subsystem {
    /// Display name shown in the left list, e.g. `"Left Arm"`.
    name: &'static str,
    /// The joints belonging to this subsystem. Counts deliberately vary between
    /// subsystems so different selections look different on the right.
    joints: Vec<JointSpec>,
}

impl Subsystem {
    /// Build a subsystem from its name and joint names, assigning each joint an
    /// index-derived animation shape via [`JointSpec::new`].
    fn new(name: &'static str, joint_names: &[&'static str]) -> Self {
        let joints = joint_names
            .iter()
            .enumerate()
            .map(|(index, joint_name)| JointSpec::new(index, joint_name))
            .collect();
        Self { name, joints }
    }
}

/// The loop-local state this lesson tracks.
///
/// Two things here are the genuinely new ideas. First, the two `*_state` fields
/// are the [`ListState`] / [`TableState`] the stateful widgets read and write
/// each frame, so the selection **and the scroll offset persist** between
/// renders. Second — and the new concept for *this* lesson — [`Self::active`]
/// is a **separate committed index**, distinct from the list cursor: the cursor
/// (in `list_state`) moves freely with the arrow keys, while `active` only
/// changes on `Enter`. The `start` instant drives the right pane's animation.
/// This is intentionally a single struct, *not* the App / render split that
/// ex08 introduces.
struct LoopState {
    /// Which pane the navigation keys currently act on.
    focus: Focus,

    /// The robot subsystems shown in the left list. Static for the program's
    /// life; each owns its own joint set.
    subsystems: Vec<Subsystem>,
    /// Persistent **cursor** (selection) + scroll offset for the left list.
    /// Moving this hovers a row; it does *not* change what is loaded on the
    /// right. Owned here and passed by `&mut` to
    /// [`Frame::render_stateful_widget`] every frame.
    list_state: ListState,
    /// The **active** (committed/loaded) subsystem index — the one the right
    /// pane is showing. Separate from the list cursor: set only by `Enter`.
    /// Always a valid index into `subsystems` (guarded at construction and on
    /// every activation).
    active: usize,

    /// Persistent selection + scroll offset for the right table. Survives
    /// subsystem switches except that it is clamped into range when the new
    /// active subsystem has fewer joints (see [`LoopState::activate`]).
    table_state: TableState,

    /// Captured once at startup; `start.elapsed()` is the animation clock for
    /// the right pane. Ordinary app code — see the module docs on why a
    /// wall-clock read is fine here.
    start: Instant,
}

impl LoopState {
    /// Seed the subsystems and start with the List focused, the cursor on row 0,
    /// and the **first subsystem already active** so the right pane is live from
    /// the very first frame (Enter then visibly switches which subsystem feeds
    /// it). Selecting row 0 up front also means the highlight and the readouts
    /// have something to show immediately.
    fn new() -> Self {
        // 8 subsystems with deliberately varied joint counts (3..=12) so that
        // activating different ones visibly changes the right pane's length —
        // and so switching from a long one to a short one exercises the
        // table-selection clamp.
        let subsystems = vec![
            Subsystem::new(
                "Left Arm",
                &[
                    "l_shoulder_pan",
                    "l_shoulder_lift",
                    "l_upper_arm_roll",
                    "l_elbow_flex",
                    "l_forearm_roll",
                    "l_wrist_flex",
                    "l_wrist_roll",
                ],
            ),
            Subsystem::new(
                "Right Arm",
                &[
                    "r_shoulder_pan",
                    "r_shoulder_lift",
                    "r_upper_arm_roll",
                    "r_elbow_flex",
                    "r_forearm_roll",
                    "r_wrist_flex",
                    "r_wrist_roll",
                ],
            ),
            Subsystem::new(
                "Left Hand",
                &[
                    "l_thumb_cmc",
                    "l_thumb_mcp",
                    "l_thumb_ip",
                    "l_index_mcp",
                    "l_index_pip",
                    "l_index_dip",
                    "l_middle_mcp",
                    "l_middle_pip",
                    "l_ring_mcp",
                    "l_ring_pip",
                    "l_pinky_mcp",
                    "l_pinky_pip",
                ],
            ),
            Subsystem::new(
                "Right Hand",
                &[
                    "r_thumb_cmc",
                    "r_thumb_mcp",
                    "r_thumb_ip",
                    "r_index_mcp",
                    "r_index_pip",
                    "r_index_dip",
                    "r_middle_mcp",
                    "r_middle_pip",
                    "r_ring_mcp",
                    "r_ring_pip",
                    "r_pinky_mcp",
                    "r_pinky_pip",
                ],
            ),
            Subsystem::new("Torso", &["torso_yaw", "torso_pitch", "torso_lift"]),
            Subsystem::new("Head", &["head_pan", "head_tilt", "head_roll", "neck_lift"]),
            Subsystem::new(
                "Mobile Base",
                &[
                    "front_left_wheel",
                    "front_right_wheel",
                    "rear_left_wheel",
                    "rear_right_wheel",
                    "caster_swivel",
                ],
            ),
            Subsystem::new(
                "Sensors",
                &[
                    "imu_gyro_x",
                    "imu_gyro_y",
                    "imu_gyro_z",
                    "lidar_spin",
                    "depth_tilt",
                    "ft_left",
                    "ft_right",
                ],
            ),
        ];

        // Start the cursor on row 0 so the highlight and readouts are populated
        // on the very first frame (guarding the — here impossible — empty case
        // keeps this honest).
        let mut list_state = ListState::default();
        if !subsystems.is_empty() {
            list_state.select(Some(0));
        }

        // Default-active the first subsystem so the right pane is alive on frame
        // one. Its table cursor starts on row 0.
        let mut table_state = TableState::default();
        let active = 0;
        if let Some(first) = subsystems.first()
            && !first.joints.is_empty()
        {
            table_state.select(Some(0));
        }

        Self {
            focus: Focus::List,
            subsystems,
            list_state,
            active,
            table_state,
            start: Instant::now(),
        }
    }

    /// The active subsystem, if any (there always is one unless the program was
    /// seeded with zero subsystems — guarded here so callers never index
    /// blindly).
    fn active_subsystem(&self) -> Option<&Subsystem> {
        self.subsystems.get(self.active)
    }

    /// How many joints the active subsystem has (0 if there are no subsystems).
    fn active_joint_len(&self) -> usize {
        self.active_subsystem().map_or(0, |s| s.joints.len())
    }

    /// How many rows the *focused* pane has. Used to clamp the cursor so it can
    /// never run off the end of the focused data. For the table that means the
    /// **active** subsystem's joint count, not some fixed list.
    fn focused_len(&self) -> usize {
        match self.focus {
            Focus::List => self.subsystems.len(),
            Focus::Table => self.active_joint_len(),
        }
    }

    /// The focused pane's currently selected (cursor) index, if any.
    fn focused_selected(&self) -> Option<usize> {
        match self.focus {
            Focus::List => self.list_state.selected(),
            Focus::Table => self.table_state.selected(),
        }
    }

    /// Write `index` as the focused pane's cursor. Writing to `*_state.select`
    /// is *all* navigation does — the widget turns that index into the scroll
    /// offset at render time.
    fn set_focused_selected(&mut self, index: Option<usize>) {
        match self.focus {
            Focus::List => self.list_state.select(index),
            Focus::Table => self.table_state.select(index),
        }
    }

    /// **Commit** the list cursor as the active subsystem (the `Enter` action).
    ///
    /// Only meaningful when the List pane is focused — there is nothing to
    /// activate from the table — so the caller gates on focus. Copies the list
    /// cursor into [`Self::active`], then **clamps the table cursor** into the
    /// newly active subsystem's joint range: if the previous table selection
    /// pointed past the shorter new list, it would dangle, so we reset it to
    /// row 0 (or clear it if the new subsystem has no joints). This is the
    /// panic-safety guarantee that switching to a smaller subsystem can never
    /// leave the table cursor out of range.
    fn activate(&mut self) {
        let Some(cursor) = self.list_state.selected() else {
            return;
        };
        if cursor >= self.subsystems.len() {
            return;
        }
        self.active = cursor;

        // Re-seat the table cursor for the new active subsystem. Anything from
        // the old, possibly-longer subsystem is invalid now, so reset to the
        // first row (or no row when empty). This also resets the scroll offset
        // cleanly because the widget recomputes it from a row-0 selection.
        if self.active_joint_len() == 0 {
            self.table_state.select(None);
        } else {
            self.table_state.select(Some(0));
        }
    }

    /// Move the focused cursor up by one, **clamping at the top** (row 0 stays
    /// put rather than wrapping to the last row). [`usize::saturating_sub`]
    /// keeps this panic-free at index 0; an empty pane is left with no cursor.
    fn select_previous(&mut self) {
        if self.focused_len() == 0 {
            return;
        }
        let next = match self.focused_selected() {
            Some(current) => current.saturating_sub(1),
            None => 0,
        };
        self.set_focused_selected(Some(next));
    }

    /// Move the focused cursor down by one, **clamping at the bottom** (the last
    /// row stays put rather than wrapping to row 0). The add is bounded by
    /// `len - 1`, so the index can never reach `len`; an empty pane is left
    /// with no cursor.
    fn select_next(&mut self) {
        let len = self.focused_len();
        if len == 0 {
            return;
        }
        let last = len - 1;
        let next = match self.focused_selected() {
            Some(current) => (current + 1).min(last),
            None => 0,
        };
        self.set_focused_selected(Some(next));
    }

    /// Jump the focused cursor to the first row (or clear it if the pane is
    /// empty).
    fn select_first(&mut self) {
        if self.focused_len() == 0 {
            self.set_focused_selected(None);
        } else {
            self.set_focused_selected(Some(0));
        }
    }

    /// Jump the focused cursor to the last row (or clear it if the pane is
    /// empty). `len - 1` is guarded by the emptiness check, so it never
    /// underflows.
    fn select_last(&mut self) {
        let len = self.focused_len();
        if len == 0 {
            self.set_focused_selected(None);
        } else {
            self.set_focused_selected(Some(len - 1));
        }
    }
}

fn main() -> Result<()> {
    // Keyboard-only lesson, so plain `init` (no mouse capture). The panic hook
    // installed inside `init` still restores the terminal on an unwind.
    let mut terminal = terminal::init()?;

    let mut state = LoopState::new();
    let run_result = run(&mut terminal, &mut state);

    // Restore on the *normal* path, before returning. The panic path is covered
    // separately by the hook in `init`. We capture the loop result first and
    // restore unconditionally, so a loop error never leaves the terminal wedged.
    terminal::restore()?;
    run_result
}

/// The draw/event loop, factored out so `main` can guarantee `restore()` runs
/// after it regardless of how the loop returns.
///
/// Each iteration redraws the whole frame from `state` (so the right pane's
/// time-driven values advance), then waits up to [`TICK`] for input.
/// `Tab`/`BackTab` switch the focused pane; the arrow / vi keys move the focused
/// cursor; `Enter` activates the cursor's subsystem; a poll timeout simply loops
/// and redraws — which is what keeps both the animation flowing and a resize
/// reflected promptly.
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, state: &mut LoopState) -> Result<()> {
    loop {
        terminal.draw(|frame| render(frame, state))?;

        // Block up to TICK for input. A `false` here is a timeout tick: nothing
        // arrived, but we loop and redraw anyway so the animation advances and a
        // resize is picked up. `poll` gating `read` is what keeps this from
        // busy-spinning.
        if !event::poll(TICK)? {
            continue;
        }

        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if is_quit(key) {
                return Ok(());
            }
            handle_key(state, key);
        }
    }
}

/// Apply a (already press-gated, non-quit) key to the state.
///
/// `Tab`/`BackTab` toggle which pane is focused. The navigation keys —
/// `Up`/`k`, `Down`/`j`, `Home`/`g`, `End`/`G` — all move the cursor of
/// whichever pane is currently focused, via the `LoopState` helpers (which own
/// the clamping and bounds checks). `Enter` **activates** the list cursor's
/// subsystem, but only while the List pane is focused (activating from the
/// table is meaningless). Unknown keys are ignored.
fn handle_key(state: &mut LoopState, key: KeyEvent) {
    match key.code {
        KeyCode::Tab | KeyCode::BackTab => state.focus = state.focus.toggled(),
        KeyCode::Up | KeyCode::Char('k') => state.select_previous(),
        KeyCode::Down | KeyCode::Char('j') => state.select_next(),
        KeyCode::Home | KeyCode::Char('g') => state.select_first(),
        KeyCode::End | KeyCode::Char('G') => state.select_last(),
        // Only the List pane can activate — there is nothing to load from the
        // table — so the focus check is a match guard on the `Enter` arm.
        KeyCode::Enter if state.focus == Focus::List => state.activate(),
        _ => {}
    }
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`.
///
/// The caller has already gated on [`KeyEventKind::Press`], so we only inspect
/// the code and modifiers here.
fn is_quit(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// Render one frame.
///
/// Reuses the canonical outer split from ex03/ex04: a header
/// ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body, and a
/// key-hint footer ([`Constraint::Length`]`(3)`). The body is then split
/// **horizontally** into the two stateful panes (see [`render_body`]).
///
/// Note this takes `state` by `&mut`: stateful widgets need `&mut` access to
/// their [`ListState`] / [`TableState`] so they can write back the scroll
/// offset they computed.
fn render(frame: &mut Frame, state: &mut LoopState) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    render_header(frame, header_area, state);
    render_body(frame, body_area, state);
    render_footer(frame, footer_area);
}

/// The top bar: which pane is focused, the focused pane's `cursor N / total`
/// readout, and — separately — the **active** subsystem name. Showing the
/// cursor position and the active subsystem side by side is the whole point of
/// this lesson: they are two different things, and you can watch them diverge
/// (arrow the cursor without pressing Enter) and re-converge (press Enter).
fn render_header(frame: &mut Frame, area: Rect, state: &LoopState) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui \u{00b7} ex05 stateful_list_table ");

    let (focus_label, total) = match state.focus {
        Focus::List => ("List", state.subsystems.len()),
        Focus::Table => ("Table", state.active_joint_len()),
    };
    // 1-based for humans; "-" when nothing is selected (the guarded empty case).
    let cursor_display = match state.focused_selected() {
        Some(index) => (index + 1).to_string(),
        None => "-".to_string(),
    };
    let active_name = state.active_subsystem().map_or("-", |s| s.name);

    let line = Line::from(vec![
        Span::styled("focus ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            focus_label,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   cursor ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            format!("{cursor_display} / {total}"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled("   active ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            active_name,
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    frame.render_widget(Paragraph::new(line).block(block), area);
}

/// Split the body **horizontally** into two panes and render the stateful List
/// on the left, the stateful (and animated) Table on the right.
fn render_body(frame: &mut Frame, area: Rect, state: &mut LoopState) {
    let [list_area, table_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(area);

    render_list(frame, list_area, state);
    render_table(frame, table_area, state);
}

/// Build the [`Block`] chrome for a pane, brightening the border and tagging
/// the title with `[focused]` when this pane has focus. Centralising this means
/// both panes show focus *identically*, so the only visual difference between
/// them is which one is lit.
fn pane_block(title: &str, focused: bool) -> Block<'_> {
    let border_style = if focused {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().add_modifier(Modifier::DIM)
    };
    let title = if focused {
        format!(" {title} [focused] ")
    } else {
        format!(" {title} ")
    };
    Block::default()
        .borders(Borders::ALL)
        .border_style(border_style)
        .title(title)
}

/// **Left pane — a stateful [`List`].**
///
/// The `List` widget is rebuilt from the subsystem names every frame, but the
/// **cursor** + scroll offset live in `state.list_state`, which we pass by
/// `&mut` to [`Frame::render_stateful_widget`]. `highlight_style` paints the
/// cursor row; `highlight_symbol` draws the `"> "` gutter marker in front of it.
///
/// On top of the cursor highlight this pane draws the **active** subsystem
/// distinctly — a green `"● "` prefix and green name — so the two concepts are
/// visible at once: the reverse-video highlight is *where the cursor is*, the
/// green dot is *what is loaded*. They can be the same row or different rows.
fn render_list(frame: &mut Frame, area: Rect, state: &mut LoopState) {
    let block = pane_block("subsystems", state.focus == Focus::List);

    let active = state.active;
    let items: Vec<ListItem> = state
        .subsystems
        .iter()
        .enumerate()
        .map(|(index, subsystem)| {
            if index == active {
                // The committed/active row: a filled dot and a green name make
                // it stand apart from the (reverse-video) cursor highlight.
                ListItem::new(Line::from(vec![
                    Span::styled(
                        "\u{25cf} ",
                        Style::default()
                            .fg(Color::Green)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        subsystem.name,
                        Style::default()
                            .fg(Color::Green)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]))
            } else {
                // Two leading spaces align names under the active row's dot.
                ListItem::new(Line::from(format!("  {}", subsystem.name)))
            }
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");

    // The `&mut state.list_state` is what makes this *stateful*: the widget
    // reads the cursor index and writes back the scroll offset. Note we do *not*
    // touch `state.active` here — moving the cursor never reloads the right pane.
    frame.render_stateful_widget(list, area, &mut state.list_state);
}

/// **Right pane — a stateful, *animated* [`Table`].**
///
/// The `Table` value is rebuilt each frame, and this is where the liveness comes
/// from: we read `t = state.start.elapsed()` and resample every joint of the
/// **active** subsystem via [`JointSpec::sample`], so Position / Velocity /
/// Effort visibly move. The selection + scroll offset still persist in
/// `state.table_state` — animating the *values* deliberately leaves the
/// `TableState` untouched, so the cursor stays parked on its row while that
/// row's numbers change. The title shows the active subsystem name plus a
/// `● LIVE` cue and the elapsed seconds, so it is obvious the data is updating.
fn render_table(frame: &mut Frame, area: Rect, state: &mut LoopState) {
    let t = state.start.elapsed().as_secs_f64();

    let title = match state.active_subsystem() {
        Some(subsystem) => format!("{} \u{00b7} \u{25cf} LIVE {t:6.1}s", subsystem.name),
        None => "no subsystem".to_string(),
    };
    let block = pane_block(&title, state.focus == Focus::Table);

    let header = Row::new([
        Cell::from("Joint"),
        Cell::from("Position (rad)"),
        Cell::from("Velocity (rad/s)"),
        Cell::from("Effort (Nm)"),
    ])
    .style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );

    // Rebuild only the row *values* from the current time. The active
    // subsystem's joint set is fixed; only the sampled numbers change.
    let rows: Vec<Row> = match state.active_subsystem() {
        Some(subsystem) => subsystem
            .joints
            .iter()
            .map(|joint| {
                let s = joint.sample(t);
                Row::new([
                    Cell::from(joint.name),
                    Cell::from(format!("{:>8.3}", s.position)),
                    Cell::from(format!("{:>8.3}", s.velocity)),
                    Cell::from(format!("{:>8.2}", s.effort)),
                ])
            })
            .collect(),
        None => Vec::new(),
    };

    // Column widths: a wider name column, three numeric columns. These are the
    // same `Constraint` kinds ex03 used for panes, applied to columns.
    let widths = [
        Constraint::Length(18),
        Constraint::Length(14),
        Constraint::Length(16),
        Constraint::Length(12),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .row_highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("\u{00bb} ");

    // The persistent `&mut state.table_state` carries selection + scroll across
    // frames; rebuilding the animated rows above does not disturb it.
    frame.render_stateful_widget(table, area, &mut state.table_state);
}

/// The bottom bar: key hints. Static content, but rendered every frame like
/// everything else — immediate mode has no "draw once" concept.
fn render_footer(frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::ALL);

    let line = Line::from(Span::styled(
        "Tab focus  \u{00b7}  \u{2191}/k up  \u{00b7}  \u{2193}/j down  \u{00b7}  Home/g first  \
         \u{00b7}  End/G last  \u{00b7}  Enter load subsystem  \u{00b7}  q/Esc/Ctrl-C quit",
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}
