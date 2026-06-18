//! The capstone application state and the Elm-architecture plumbing around it.
//!
//! This is ex08's architecture, unchanged in shape: an [`App`] owns **all** state
//! (including [`App::should_quit`]), [`App::update`] is the **sole** mutation site
//! (one match arm per [`Action`] variant), and [`event_to_action`] is a **pure**
//! `&App` → `Option<Action>` mapping gated on [`KeyEventKind::Press`]. The
//! [`Tab`] enum is the fixed-order source of truth for the tab bar and the
//! next/prev cycling, exactly like ex08's.
//!
//! What is capstone-specific is the *content* of the state: the latest
//! [`SystemSnapshot`] plus three **bounded** history buffers that the System-tab
//! widgets read — a network sparkline ring buffer and two sliding-window trend
//! series. Every push is bounded on the way in, so no buffer can grow without
//! limit over a long session.

use std::collections::VecDeque;
use std::time::Instant;

// crossterm via ratatui's re-export: byte-identical to what `EventStream` yields.
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};

use crate::action::Action;
use crate::robot::RobotSnapshot;
use crate::system::SystemSnapshot;
use crate::theme::Theme;

/// Number of network-rate samples kept for the sparkline. The ring buffer is
/// capped here; once full, each push pops the oldest sample.
const NET_HISTORY: usize = 120;

/// The sliding time window, in seconds, the trend chart shows. The x-axis bounds
/// track `[t - CHART_WINDOW, t]` and points older than the window are pruned.
const CHART_WINDOW: f64 = 60.0;

/// Cap on the number of `(t, percent)` points kept per trend series. A generous
/// safety bound so the buffers can never grow without limit even if the cadence
/// changes — pruning by the time window is the primary bound; this is the backstop.
const CHART_HISTORY: usize = 256;

/// The dashboard's tabs, in fixed display order.
///
/// As in ex08, an explicit enum (not an integer) makes the set fixed and every
/// `match` over it exhaustive: add a tab and the compiler points at every place
/// that must handle it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    /// Live host metrics: CPU / per-core / memory / network / GPU.
    System,
    /// Robot joint/sensor telemetry (a placeholder seam until pass 2b).
    Robot,
}

impl Tab {
    /// All tabs in display order. The single ordered source of truth: the tab-bar
    /// titles and the next/prev cycling both derive from it, so they can never
    /// disagree.
    pub const ALL: [Tab; 2] = [Tab::System, Tab::Robot];

    /// The label shown in the tab bar.
    pub fn label(self) -> &'static str {
        match self {
            Tab::System => "System",
            Tab::Robot => "Robot",
        }
    }

    /// This tab's index into [`Tab::ALL`], which is what
    /// [`Tabs::select`](ratatui::widgets::Tabs::select) wants. Falls back to `0` if
    /// somehow not found, keeping this panic-free.
    pub fn index(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    /// The next tab, wrapping around the end back to the start.
    pub fn next(self) -> Self {
        let len = Tab::ALL.len();
        Tab::ALL[(self.index() + 1) % len]
    }

    /// The previous tab, wrapping around the start back to the end. `+ len - 1`
    /// avoids underflow when stepping back from index 0.
    pub fn prev(self) -> Self {
        let len = Tab::ALL.len();
        Tab::ALL[(self.index() + len - 1) % len]
    }
}

/// **The entire application state, in one place** (ex08's rule). The loop owns
/// only this `App`, the terminal, and the stream/channel; the current tab, the
/// latest metrics, every history buffer, the uptime clock, the quit flag, and the
/// theme are all fields here. Because all state lives in one struct and
/// [`App::update`] is the only mutator, the app is driven by actions in tests with
/// no terminal and no tokio runtime.
pub struct App {
    /// The currently selected tab.
    pub tab: Tab,
    /// The latest host-metrics snapshot, or `None` before the first one arrives.
    pub system: Option<SystemSnapshot>,
    /// Bounded ring buffer of recent network rates (bytes/sec) for the sparkline,
    /// capped at [`NET_HISTORY`].
    pub net_history: VecDeque<u64>,
    /// Bounded sliding-window `(t_seconds, cpu%)` points for the trend chart.
    pub cpu_history: VecDeque<(f64, f64)>,
    /// Bounded sliding-window `(t_seconds, mem%)` points for the trend chart.
    pub mem_history: VecDeque<(f64, f64)>,
    /// The latest robot joint-telemetry snapshot, or `None` before the first one
    /// arrives. Unlike the system metrics it keeps no history — the Robot tab shows
    /// the live joint values, not a trend.
    pub robot: Option<RobotSnapshot>,
    /// Persistent **cursor** + scroll offset for the Robot tab's subsystem list.
    /// Moving this hovers a row; it does *not* change which subsystem is loaded.
    /// Owned here and lent by `&mut` to the stateful list each frame.
    pub robot_list_state: ListState,
    /// The **active** (committed/loaded) subsystem index — the one the joint table
    /// shows. Distinct from the list cursor (the ex05 selection-vs-activation
    /// distinction): set only by [`Action::RobotActivate`]. Kept a valid index into
    /// the latest snapshot's subsystems by clamping on every snapshot/activation.
    pub robot_active: usize,
    /// Persistent selection + scroll offset for the joint table. Re-seated to row 0
    /// whenever the active subsystem changes or a snapshot's joint count shrinks, so
    /// it can never dangle past a shorter subsystem.
    pub robot_table_state: TableState,
    /// Captured once at startup; `start.elapsed()` is the uptime in the header and
    /// the time origin for the trend chart's x-axis.
    pub start: Instant,
    /// `true` once the user (or end-of-stream) asks to quit. The loop runs until
    /// this is set, so the quit *condition* is state like everything else.
    pub should_quit: bool,
    /// The reusable styling palette every panel pulls its colors from.
    pub theme: Theme,
}

impl App {
    /// The initial state: System tab, no snapshot yet, pre-allocated empty
    /// histories, the uptime clock started, the default theme.
    pub fn new() -> Self {
        // Start the subsystem cursor on row 0 so the highlight is populated as soon
        // as the first snapshot arrives; `robot_active` likewise starts at 0. Both
        // are re-clamped against the first real snapshot, so an empty/short snapshot
        // can never leave them out of range.
        let mut robot_list_state = ListState::default();
        robot_list_state.select(Some(0));
        let mut robot_table_state = TableState::default();
        robot_table_state.select(Some(0));

        Self {
            tab: Tab::System,
            system: None,
            net_history: VecDeque::with_capacity(NET_HISTORY),
            cpu_history: VecDeque::with_capacity(CHART_HISTORY),
            mem_history: VecDeque::with_capacity(CHART_HISTORY),
            robot: None,
            robot_list_state,
            robot_active: 0,
            robot_table_state,
            start: Instant::now(),
            should_quit: false,
            theme: Theme::new(),
        }
    }

    /// **The single mutation site.** Apply one [`Action`] to the state — the only
    /// `&mut self` method that changes app state, exactly as in ex08/ex09. Every
    /// variant has exactly one arm; the compiler keeps the match exhaustive as the
    /// app grows.
    pub fn update(&mut self, action: Action) {
        match action {
            Action::Quit => self.should_quit = true,
            // Time-based state (the uptime readout) is derived from `start` at
            // render time, so a tick needs no state change — it just guarantees a
            // redraw cadence via the loop.
            Action::Tick => {}
            Action::NextTab => self.tab = self.tab.next(),
            Action::PrevTab => self.tab = self.tab.prev(),
            Action::SysMetrics(snap) => self.ingest_system(snap),
            Action::RobotState(snap) => self.ingest_robot(snap),
            Action::RobotSelectPrev => self.robot_select_prev(),
            Action::RobotSelectNext => self.robot_select_next(),
            Action::RobotActivate => self.robot_activate(),
        }
    }

    /// Store the latest snapshot and fold it into the bounded history buffers.
    /// Factored out of [`App::update`] so the bounding logic lives in one place.
    fn ingest_system(&mut self, snap: SystemSnapshot) {
        let t = self.start.elapsed().as_secs_f64();

        push_bounded(
            &mut self.net_history,
            snap.net_rate_bytes_per_s,
            NET_HISTORY,
        );
        push_trend(&mut self.cpu_history, t, snap.cpu_pct);
        push_trend(&mut self.mem_history, t, snap.mem_pct);

        self.system = Some(snap);
    }

    /// Store the latest robot snapshot and **re-clamp** every robot index against
    /// it, so a snapshot with fewer subsystems (or a shorter active subsystem) can
    /// never leave a cursor/active index dangling out of bounds — the ex05 re-seat,
    /// applied on the data side. Done before storing so the helpers below always see
    /// a consistent (snapshot, index) pair.
    fn ingest_robot(&mut self, snap: RobotSnapshot) {
        let sub_count = snap.subsystems.len();

        // Clamp the active subsystem into range. An empty snapshot resets it to 0
        // (which `subsystems.get(0)` then reports as absent — the UI guards that).
        if sub_count == 0 {
            self.robot_active = 0;
        } else if self.robot_active >= sub_count {
            self.robot_active = sub_count - 1;
        }

        // Clamp the list cursor likewise (empty → no cursor).
        self.robot_list_state
            .select(clamp_selection(self.robot_list_state.selected(), sub_count));

        // Clamp the joint-table cursor into the *active* subsystem's joint count.
        let joint_count = snap
            .subsystems
            .get(self.robot_active)
            .map_or(0, |s| s.joints.len());
        self.robot_table_state.select(clamp_selection(
            self.robot_table_state.selected(),
            joint_count,
        ));

        self.robot = Some(snap);
    }

    /// Number of subsystems in the latest snapshot (0 before the first arrives).
    pub fn robot_subsystem_count(&self) -> usize {
        self.robot.as_ref().map_or(0, |r| r.subsystems.len())
    }

    /// The active subsystem from the latest snapshot, if any. Always in range
    /// because [`Self::ingest_robot`] re-clamps `robot_active` on every snapshot.
    pub fn robot_active_subsystem(&self) -> Option<&crate::robot::Subsystem> {
        self.robot
            .as_ref()
            .and_then(|r| r.subsystems.get(self.robot_active))
    }

    /// Joint count of the active subsystem (0 if none / empty).
    fn robot_active_joint_count(&self) -> usize {
        self.robot_active_subsystem().map_or(0, |s| s.joints.len())
    }

    /// Move the subsystem-list cursor up by one, clamping at the top (row 0 stays
    /// put rather than wrapping). Empty list → no cursor. Moving the cursor never
    /// reloads the joint table — that is [`Self::robot_activate`].
    fn robot_select_prev(&mut self) {
        let len = self.robot_subsystem_count();
        if len == 0 {
            self.robot_list_state.select(None);
            return;
        }
        let next = match self.robot_list_state.selected() {
            Some(current) => current.saturating_sub(1),
            None => 0,
        };
        self.robot_list_state.select(Some(next.min(len - 1)));
    }

    /// Move the subsystem-list cursor down by one, clamping at the bottom (the last
    /// row stays put rather than wrapping). Empty list → no cursor.
    fn robot_select_next(&mut self) {
        let len = self.robot_subsystem_count();
        if len == 0 {
            self.robot_list_state.select(None);
            return;
        }
        let last = len - 1;
        let next = match self.robot_list_state.selected() {
            Some(current) => (current + 1).min(last),
            None => 0,
        };
        self.robot_list_state.select(Some(next));
    }

    /// **Commit** the list cursor as the active subsystem, then re-seat the joint
    /// table to row 0 (or clear it for a 0-joint subsystem). This is the ex05
    /// activation: the joint table only changes which subsystem it shows on Enter,
    /// not as the cursor moves. The cursor is clamped into range first, so even a
    /// stale cursor can never select a subsystem past the snapshot.
    fn robot_activate(&mut self) {
        let len = self.robot_subsystem_count();
        if len == 0 {
            return;
        }
        let Some(cursor) = self.robot_list_state.selected() else {
            return;
        };
        self.robot_active = cursor.min(len - 1);

        // Re-seat the joint table: anything from the old (possibly longer) subsystem
        // is invalid now, so reset to row 0 — or clear it when the new subsystem has
        // no joints. The widget recomputes the scroll offset from this fresh row.
        if self.robot_active_joint_count() == 0 {
            self.robot_table_state.select(None);
        } else {
            self.robot_table_state.select(Some(0));
        }
    }
}

/// Clamp an optional cursor index into `[0, len)`: keep it if in range, snap it down
/// to the last row if it ran past a now-shorter list, and clear it entirely when the
/// list is empty. The one place the snapshot re-seat math lives, so it cannot drift.
fn clamp_selection(selected: Option<usize>, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match selected {
        Some(index) => Some(index.min(len - 1)),
        None => Some(0),
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Push `value` into a bounded ring buffer, popping the oldest entry first when at
/// `cap`. Bounding on *every* push is what keeps the buffer from growing without
/// limit over a long-running session.
fn push_bounded(buf: &mut VecDeque<u64>, value: u64, cap: usize) {
    if buf.len() >= cap {
        buf.pop_front();
    }
    buf.push_back(value);
}

/// Push a `(t, value)` point into a trend series, then enforce both bounds:
/// prune points older than the [`CHART_WINDOW`]-second sliding window from the
/// front, and hard-cap the length at [`CHART_HISTORY`] as a backstop. Both bounds
/// work from the oldest (front) end, so the newest points are always retained.
fn push_trend(buf: &mut VecDeque<(f64, f64)>, t: f64, value: f64) {
    buf.push_back((t, value));
    let cutoff = t - CHART_WINDOW;
    while buf.front().is_some_and(|&(x, _)| x < cutoff) {
        buf.pop_front();
    }
    while buf.len() > CHART_HISTORY {
        buf.pop_front();
    }
}

/// **Pure event → action mapping** (ex08's rule). Translate a raw crossterm
/// [`Event`] into the [`Action`] it means, or `None` for events the app ignores.
/// Takes `&App` (never `&mut`) — it reads, it does not mutate. Only
/// [`KeyEventKind::Press`] events count, so a key *release* on terminals that
/// report them doesn't double-fire.
///
/// The mapping is now **contextual** on the current tab — which is exactly why it
/// takes `&App`. The **global** keys are the same on every tab: `q`/`Esc`/`Ctrl-C`
/// → [`Action::Quit`]; `Tab`/`Right` → [`Action::NextTab`]; `BackTab`/`Left` →
/// [`Action::PrevTab`]. The **tab-local** keys depend on [`App::tab`]:
///
/// * On [`Tab::Robot`]: `Up`/`k` → [`Action::RobotSelectPrev`], `Down`/`j` →
///   [`Action::RobotSelectNext`], `Enter` → [`Action::RobotActivate`].
/// * On [`Tab::System`]: those same keys mean nothing (→ `None`) — the System tab
///   has no per-row selection.
///
/// Everything else → `None`. Reading the tab here (rather than dispatching keys in
/// `update`) keeps `update` a flat per-`Action` match and keeps the meaning of a
/// key a *pure* function of the state it is pressed in.
pub fn event_to_action(app: &App, event: Event) -> Option<Action> {
    let Event::Key(key) = event else {
        return None;
    };
    if key.kind != KeyEventKind::Press {
        return None;
    }
    if is_quit(key) {
        return Some(Action::Quit);
    }
    // Global tab navigation — identical on every tab.
    match key.code {
        KeyCode::Tab | KeyCode::Right => return Some(Action::NextTab),
        KeyCode::BackTab | KeyCode::Left => return Some(Action::PrevTab),
        _ => {}
    }
    // Tab-local keys: the same physical key means different things per tab.
    match app.tab {
        Tab::System => None,
        Tab::Robot => match key.code {
            KeyCode::Up | KeyCode::Char('k') => Some(Action::RobotSelectPrev),
            KeyCode::Down | KeyCode::Char('j') => Some(Action::RobotSelectNext),
            KeyCode::Enter => Some(Action::RobotActivate),
            _ => None,
        },
    }
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`. The caller
/// has already gated on [`KeyEventKind::Press`], so we only inspect the code and
/// modifiers here. Identical to ex08/ex09's helper.
fn is_quit(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

#[cfg(test)]
mod tests {
    //! As in ex08/ex09, these tests drive the app entirely through [`Action`]s and
    //! assert on the resulting state — no terminal, no tokio runtime, no I/O.
    //! [`App::update`] is sync and pure-state, so the async multiplexing is
    //! irrelevant to testing the logic.

    use super::*;
    use crate::robot::{JointSample, Subsystem};

    /// Build a robot snapshot with the given per-subsystem joint counts, so tests
    /// can shape a snapshot's geometry (e.g. a long subsystem then a short one) to
    /// exercise the re-seat clamp. Joint values are placeholders — the clamping
    /// logic only cares about counts.
    fn robot_snapshot(joint_counts: &[usize]) -> RobotSnapshot {
        let subsystems = joint_counts
            .iter()
            .enumerate()
            .map(|(s, &n)| Subsystem {
                name: format!("sub{s}"),
                joints: (0..n)
                    .map(|j| JointSample {
                        name: format!("j{j}"),
                        position: 0.0,
                        velocity: 0.0,
                        effort: 0.0,
                    })
                    .collect(),
            })
            .collect();
        RobotSnapshot { subsystems }
    }

    /// A fully-populated snapshot literal for the metrics tests (`gpu: None`).
    fn sample_snapshot(net_rate: u64) -> SystemSnapshot {
        SystemSnapshot {
            cpu_pct: 42.0,
            per_core: vec![10.0, 20.0, 30.0],
            mem_pct: 73.0,
            mem_used_bytes: 8 * 1024 * 1024 * 1024,
            mem_total_bytes: 16 * 1024 * 1024 * 1024,
            net_rate_bytes_per_s: net_rate,
            gpu: None,
        }
    }

    #[test]
    fn quit_sets_should_quit() {
        let mut app = App::new();
        assert!(!app.should_quit);

        app.update(Action::Quit);
        assert!(app.should_quit, "Quit action must raise should_quit");
    }

    #[test]
    fn next_tab_cycles_and_wraps() {
        let mut app = App::new();
        assert_eq!(app.tab, Tab::System);

        app.update(Action::NextTab);
        assert_eq!(app.tab, Tab::Robot);

        // Wrap back around to the first tab.
        app.update(Action::NextTab);
        assert_eq!(app.tab, Tab::System);
    }

    #[test]
    fn prev_tab_wraps_backwards_from_the_first_tab() {
        let mut app = App::new();
        assert_eq!(app.tab, Tab::System);

        // Stepping back from the first tab wraps to the last.
        app.update(Action::PrevTab);
        assert_eq!(app.tab, Tab::Robot);
    }

    #[test]
    fn sys_metrics_stores_snapshot_and_pushes_history() {
        let mut app = App::new();
        assert!(app.system.is_none());

        app.update(Action::SysMetrics(sample_snapshot(2048)));

        let stored = app.system.as_ref().expect("snapshot must be stored");
        assert_eq!(stored.cpu_pct, 42.0);
        assert_eq!(stored.mem_pct, 73.0);
        assert_eq!(stored.net_rate_bytes_per_s, 2048);

        // One snapshot pushes one point into each history.
        assert_eq!(app.net_history.len(), 1);
        assert_eq!(app.cpu_history.len(), 1);
        assert_eq!(app.mem_history.len(), 1);
    }

    #[test]
    fn histories_stay_bounded() {
        let mut app = App::new();
        // Push well past every cap; no buffer may exceed its bound. The trend
        // series use a constant `t`, so the time-window prune does not apply here —
        // this exercises the hard length cap directly.
        for i in 0..(NET_HISTORY + CHART_HISTORY) * 4 {
            app.update(Action::SysMetrics(sample_snapshot(i as u64)));
        }
        assert!(
            app.net_history.len() <= NET_HISTORY,
            "net_history must be bounded at NET_HISTORY"
        );
        assert!(
            app.cpu_history.len() <= CHART_HISTORY,
            "cpu_history must be bounded at CHART_HISTORY"
        );
        assert!(
            app.mem_history.len() <= CHART_HISTORY,
            "mem_history must be bounded at CHART_HISTORY"
        );
    }

    #[test]
    fn quit_key_maps_to_quit_action() {
        let app = App::new();
        let q = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, q), Some(Action::Quit));
    }

    #[test]
    fn tab_key_maps_to_next_tab() {
        let app = App::new();
        let tab = Event::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, tab), Some(Action::NextTab));
    }

    #[test]
    fn back_tab_key_maps_to_prev_tab() {
        let app = App::new();
        let back = Event::Key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, back), Some(Action::PrevTab));
    }

    #[test]
    fn key_release_maps_to_nothing() {
        let app = App::new();
        let mut release = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(
            event_to_action(&app, Event::Key(release)),
            None,
            "only Press events should map to actions"
        );
    }

    // --- Robot tab (pass 2b) ---

    #[test]
    fn robot_state_stores_snapshot() {
        let mut app = App::new();
        assert!(app.robot.is_none());

        app.update(Action::RobotState(robot_snapshot(&[3, 5, 2])));

        let stored = app.robot.as_ref().expect("snapshot must be stored");
        assert_eq!(stored.subsystems.len(), 3);
        assert_eq!(app.robot_subsystem_count(), 3);
    }

    #[test]
    fn robot_state_clamps_active_and_cursors_when_snapshot_shrinks() {
        let mut app = App::new();
        // Big snapshot, then move both the active subsystem and the table cursor
        // out near the end.
        app.update(Action::RobotState(robot_snapshot(&[7, 7, 7, 7])));
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotActivate); // active = 3, table re-seated to row 0
        // Park the table cursor deep into the 7-joint subsystem.
        app.robot_table_state.select(Some(6));
        app.robot_list_state.select(Some(3));
        assert_eq!(app.robot_active, 3);

        // A much smaller snapshot must drag every index back into range.
        app.update(Action::RobotState(robot_snapshot(&[2, 2])));
        assert!(
            app.robot_active < 2,
            "active subsystem must be clamped into the shorter snapshot"
        );
        assert!(
            app.robot_list_state.selected().unwrap() < 2,
            "list cursor must be clamped into the shorter snapshot"
        );
        assert!(
            app.robot_table_state.selected().unwrap() < 2,
            "table cursor must be clamped into the shorter active subsystem"
        );
    }

    #[test]
    fn robot_state_handles_empty_snapshot() {
        let mut app = App::new();
        app.update(Action::RobotState(robot_snapshot(&[3, 4])));
        app.update(Action::RobotState(robot_snapshot(&[])));

        assert_eq!(app.robot_subsystem_count(), 0);
        assert!(app.robot_active_subsystem().is_none());
        // Empty list/active subsystem clears the cursors rather than dangling.
        assert_eq!(app.robot_list_state.selected(), None);
        assert_eq!(app.robot_table_state.selected(), None);
    }

    #[test]
    fn robot_cursor_nav_clamps_at_both_ends() {
        let mut app = App::new();
        app.update(Action::RobotState(robot_snapshot(&[3, 3, 3])));
        // Cursor starts at 0; Prev clamps at the top.
        app.update(Action::RobotSelectPrev);
        assert_eq!(app.robot_list_state.selected(), Some(0));

        // Walk to the bottom and confirm Next clamps there (3 subsystems → last = 2).
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        assert_eq!(
            app.robot_list_state.selected(),
            Some(2),
            "cursor must clamp at the last subsystem, not wrap or overrun"
        );
    }

    #[test]
    fn robot_cursor_nav_is_empty_guarded() {
        // No snapshot yet → no subsystems. Nav must not panic and must leave no
        // out-of-range cursor.
        let mut app = App::new();
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectPrev);
        assert_eq!(app.robot_list_state.selected(), None);
        // Activating with nothing loaded is a no-op, not a panic.
        app.update(Action::RobotActivate);
        assert_eq!(app.robot_active, 0);
    }

    #[test]
    fn robot_activate_commits_cursor_and_reseats_table() {
        let mut app = App::new();
        app.update(Action::RobotState(robot_snapshot(&[5, 3, 8])));
        // Move the cursor to subsystem 2 (8 joints) but do not activate yet — the
        // active subsystem is still 0.
        app.update(Action::RobotSelectNext);
        app.update(Action::RobotSelectNext);
        assert_eq!(app.robot_list_state.selected(), Some(2));
        assert_eq!(app.robot_active, 0, "cursor moves must not change active");

        // Park the table cursor deep, then activate: the table must re-seat to row 0.
        app.robot_table_state.select(Some(4));
        app.update(Action::RobotActivate);
        assert_eq!(app.robot_active, 2, "Enter commits the cursor to active");
        assert_eq!(
            app.robot_table_state.selected(),
            Some(0),
            "activation must re-seat the joint table to the first row"
        );
    }

    #[test]
    fn robot_activate_cannot_point_past_a_shorter_subsystem() {
        let mut app = App::new();
        // Activate the long (8-joint) subsystem and select its last joint.
        app.update(Action::RobotState(robot_snapshot(&[8, 2])));
        app.update(Action::RobotActivate); // active = 0 (8 joints)
        app.robot_table_state.select(Some(7));

        // Now a snapshot where subsystem 0 has only 2 joints must clamp the table
        // cursor — it can never address joint 7 of a 2-joint subsystem.
        app.update(Action::RobotState(robot_snapshot(&[2, 2])));
        assert!(
            app.robot_table_state.selected().unwrap() < 2,
            "table cursor must not point past the shorter active subsystem"
        );
    }

    #[test]
    fn event_to_action_is_contextual_per_tab() {
        let mut app = App::new();
        let up = Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));

        // System tab: Up means nothing (no per-row selection).
        assert_eq!(app.tab, Tab::System);
        assert_eq!(event_to_action(&app, up.clone()), None);

        // Robot tab: the *same* Up key now means "select previous subsystem".
        app.tab = Tab::Robot;
        assert_eq!(event_to_action(&app, up), Some(Action::RobotSelectPrev));

        // Down / Enter likewise become robot actions on the Robot tab.
        let down = Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let enter = Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, down), Some(Action::RobotSelectNext));
        assert_eq!(event_to_action(&app, enter), Some(Action::RobotActivate));

        // Global keys stay global on the Robot tab.
        let tab = Event::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let q = Event::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, tab), Some(Action::NextTab));
        assert_eq!(event_to_action(&app, q), Some(Action::Quit));
    }
}
