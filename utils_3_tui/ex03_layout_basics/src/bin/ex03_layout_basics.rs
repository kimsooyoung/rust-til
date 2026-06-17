//! # ex03 — Layout & Constraint basics: splitting a `Rect`, and nesting splits
//!
//! Lessons one and two built and exercised the draw/event loop. This lesson
//! makes the **layout system** the subject: how ratatui turns one rectangle —
//! the whole frame — into the smaller rectangles each widget draws into, and
//! how *nesting* those splits gives you a grid. There is no new loop machinery
//! here; the payload is watching the computed sizes change as you adjust the
//! split or resize the window.
//!
//! ## What a [`Layout`] actually does
//!
//! A [`Layout`] takes one input [`Rect`] and produces several child `Rect`s.
//! You give it two things and it does the arithmetic:
//!
//! * a [`Direction`] — split the area top-to-bottom
//!   ([`Layout::vertical`]) or left-to-right ([`Layout::horizontal`]);
//! * a list of [`Constraint`]s — one per child, describing how big each child
//!   *wants* to be along the split axis.
//!
//! Calling [`Layout::split`] (or, when the count is fixed, the array-returning
//! [`Layout::areas`]) walks the constraints, hands out cells to satisfy them as
//! best it can within the available space, and returns the resulting child
//! rects in order. Crucially the children always **tile** the input: together
//! they exactly cover it, with no gaps and no overlap. That is why we never
//! compute coordinates by hand in a TUI — we describe intent with constraints
//! and let the solver place things, so a resize re-solves for free.
//!
//! ## The four constraint kinds, and how they interact
//!
//! This lesson puts all four on screen at once:
//!
//! * [`Constraint::Length(n)`] — "give me exactly `n` cells." Fixed size,
//!   independent of the container. We use it for the 3-row header and footer.
//! * [`Constraint::Min(n)`] — "give me at least `n`, then all the leftover."
//!   `Min(0)` is the idiom for "the body fills whatever the fixed bars don't
//!   take." We use it for the body between header and footer.
//! * [`Constraint::Percentage(p)`] — "give me `p`% of the container." Percent
//!   asks are satisfied by rounding `p`% of the available cells to a whole
//!   number, *independently per child*.
//! * [`Constraint::Ratio(a, b)`] — "give me the fraction `a / b`." `Ratio(1, 3)`
//!   is one third. It expresses a proportion as an exact rational and lets the
//!   solver share out the leftover cells fairly across the children, instead of
//!   each child rounding on its own.
//!
//! How they interact in one layout: ratatui first satisfies the fixed asks
//! (`Length`, and the minimum of `Min`), then distributes the remaining space
//! across the flexible ones (`Percentage`, `Ratio`, and the "grow" part of
//! `Min`). That is exactly the outer split below: two `Length(3)` bars are
//! carved off first, and `Min(0)` soaks up everything in between.
//!
//! ## The case where `Percentage` and `Ratio` visibly diverge: thirds
//!
//! A 50/50 split hides the difference between the two strategies — both land on
//! the same two cells, because half of an even width is exact and half of an odd
//! width rounds the same way for either. To *see* them disagree you need a split
//! that does **not** divide evenly. The canonical one is **thirds**, and this
//! lesson is built around it: the grid's columns are split **three ways**.
//!
//! * In **Percentage** mode each column asks for [`Constraint::Percentage`]`(33)`.
//!   `33 + 33 + 33 = 99`, not 100, and because each ask rounds `33%` of the width
//!   on its own, the three columns can come out unequal and a leftover cell can
//!   be left undistributed. That rounding wobble is the whole point: `33%` simply
//!   cannot name "one third."
//! * In **Ratio** mode each column asks for [`Constraint::Ratio`]`(1, 3)`. Now the
//!   solver knows the three asks are an exact `1/3` each and shares the leftover
//!   cells out fairly, producing three columns that are as equal as the integer
//!   width allows.
//!
//! Press `m` to toggle the columns between the two strategies and **watch the
//! printed cell widths change**: that side-by-side number difference — same
//! terminal, same area, different `w` per column — is the observable payload of
//! this lesson. (On a width that happens to divide evenly by 3 they can briefly
//! agree; nudge the terminal a column wider or narrower and the disagreement
//! reappears.)
//!
//! ## Nesting: a vertical split of horizontal splits → a grid
//!
//! A single [`Layout`] only splits along one axis. To get a grid you *nest*:
//! split the body **vertically** into two rows (a plain, adjustable
//! `Percentage` 2-way split — the boring, always-agreeing case, kept so you can
//! contrast it with the thirds), then split **each row horizontally** into the
//! three mode-driven columns. The output rects of the first split become the
//! inputs of the second. Compose splits like this and you can build arbitrary
//! grids and dashboards — every later lesson's screen is just nested layouts
//! underneath.
//!
//! ## The observable payload
//!
//! Each of the six grid cells is a bordered block that prints **its own
//! computed [`Rect`]** — `x`, `y`, `width`, `height`. Those numbers are the
//! solver's output. Toggle `Percentage` vs `Ratio` (`m`) and watch the three
//! columns' `w` values shift between "uneven / leftover" and "even thirds";
//! adjust the row split (`Up`/`Down`) or resize the terminal and watch every
//! number re-solve. That live constraint → size mapping *is* the lesson: the
//! screen itself demonstrates what the layout solver did, rather than only
//! describing it in comments.
//!
//! ## Why there is no logging
//!
//! As in ex01/ex02: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live. Anything written to stdout lands *on top of* the rendered
//! frame and corrupts it. Everything we want to observe — the row split, the
//! mode, the per-cell rects — is drawn into the UI instead.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex03
//! cargo run -p ex03_layout_basics
//! ```
//!
//! Keys: `Up`/`Down` adjust the row (vertical) split, `m` toggles the columns
//! between `Percentage(33)`×3 and `Ratio(1,3)`×3, `r` resets the row split to
//! 50/50. Press `q`, `Esc`, or `Ctrl-C` to quit.

use std::time::Duration;

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. This lesson is event-driven (nothing animates on its own), so a
/// modest timeout keeps the UI responsive to resizes without busy-spinning.
const TICK: Duration = Duration::from_millis(100);

/// The smallest split percentage we allow (and `100 - this` is the largest), so
/// neither row of the vertical split can collapse to nothing. Keeping a row at
/// least this tall means its panels' printed [`Rect`]s stay legible.
const MIN_SPLIT: u16 = 10;
/// The largest split percentage we allow (mirror of [`MIN_SPLIT`]).
const MAX_SPLIT: u16 = 90;
/// How much one arrow-key press moves the row split.
const SPLIT_STEP: u16 = 5;

/// The number of columns the grid is split into. Three is deliberate: it is the
/// smallest split where `Percentage` and `Ratio` visibly disagree (thirds can't
/// be named by a whole percentage), which is the entire point of the lesson.
const COLS: usize = 3;

/// Which family of constraint the grid **columns** use. Toggled with `m` so the
/// learner can compare the two thirds strategies side by side on the same
/// screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitMode {
    /// Each column asks for [`Constraint::Percentage`]`(33)` — `33 + 33 + 33`
    /// rounds independently and leaves a leftover, so the columns come out
    /// uneven.
    Percentage,
    /// Each column asks for [`Constraint::Ratio`]`(1, 3)` — an exact third, so
    /// the solver shares the leftover out and the columns come out as equal as
    /// the integer width allows.
    Ratio,
}

impl SplitMode {
    /// Human-readable name for the header readout.
    fn label(self) -> &'static str {
        match self {
            SplitMode::Percentage => "Percentage(33)x3",
            SplitMode::Ratio => "Ratio(1,3)x3",
        }
    }

    /// Flip to the other mode.
    fn toggled(self) -> Self {
        match self {
            SplitMode::Percentage => SplitMode::Ratio,
            SplitMode::Ratio => SplitMode::Percentage,
        }
    }

    /// Build the [`COLS`] column constraints for this mode.
    ///
    /// In `Percentage` mode every column asks for `Percentage(33)`: each rounds
    /// `33%` of the width on its own, so `33 + 33 + 33` can leave a leftover cell
    /// undistributed and the columns can differ in width. In `Ratio` mode every
    /// column asks for `Ratio(1, 3)`: the solver treats them as exact thirds and
    /// shares the leftover fairly, so the columns are as equal as the integer
    /// width allows. Toggling the mode is what makes the printed `w` values move.
    fn column_constraints(self) -> [Constraint; COLS] {
        match self {
            SplitMode::Percentage => [Constraint::Percentage(33); COLS],
            SplitMode::Ratio => [Constraint::Ratio(1, COLS as u32); COLS],
        }
    }
}

/// The loop-local state this lesson tracks: the row split value and the column
/// constraint mode. Intentionally tiny — this is *not* the App/state-vs-render
/// split that ex08 introduces, just enough shared scratch space so `render`
/// stays a pure function of it.
struct LoopState {
    /// Percentage of the body's height given to the **top** row (10–90). The
    /// bottom row gets the remainder. This axis is a plain 2-way `Percentage`
    /// split — the always-agreeing case, kept as a foil to the thirds columns.
    row_split: u16,
    /// Whether the grid **columns** are built from `Percentage(33)` or
    /// `Ratio(1, 3)`. This is the toggle whose effect the lesson makes visible.
    mode: SplitMode,
}

impl LoopState {
    /// Start centered: a clean 50/50 row split in `Percentage` column mode.
    fn new() -> Self {
        Self {
            row_split: 50,
            mode: SplitMode::Percentage,
        }
    }

    /// Adjust the row split by `delta`, clamped to [`MIN_SPLIT`]..=[`MAX_SPLIT`].
    fn adjust_row(&mut self, delta: i16) {
        self.row_split = clamp_split(self.row_split, delta);
    }

    /// Build the pair of constraints for the **row** (vertical) split. The top
    /// row gets `row_split`%, the bottom gets the complement, so they always
    /// tile the body. This axis stays plain `Percentage` on purpose: it is the
    /// even, always-agreeing 2-way split that contrasts with the thirds columns.
    fn row_constraints(&self) -> [Constraint; 2] {
        [
            Constraint::Percentage(self.row_split),
            Constraint::Percentage(100 - self.row_split),
        ]
    }
}

/// Move `value` by `delta`, then clamp into the allowed split range so a row
/// can never fully collapse. Saturating arithmetic keeps us safe at the `u16`
/// edges before the clamp.
fn clamp_split(value: u16, delta: i16) -> u16 {
    let moved = if delta >= 0 {
        value.saturating_add(delta as u16)
    } else {
        value.saturating_sub(delta.unsigned_abs())
    };
    moved.clamp(MIN_SPLIT, MAX_SPLIT)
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
/// Each iteration redraws the whole frame from `state`, then waits up to
/// [`TICK`] for input. `Up`/`Down` adjust the row split, `m` toggles the column
/// constraint mode, `r` resets; a poll timeout simply loops and redraws (which
/// is what keeps a resize reflected promptly).
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, state: &mut LoopState) -> Result<()> {
    loop {
        terminal.draw(|frame| render(frame, state))?;

        // Block up to TICK for input. A `false` here is a timeout tick: nothing
        // arrived, but we loop and redraw anyway so a resize is picked up.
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

/// Apply a (already press-gated, non-quit) key to the state: `Up`/`Down` adjust
/// the row split, `m` toggles the column mode, `r` resets the row split. Unknown
/// keys are ignored.
fn handle_key(state: &mut LoopState, key: KeyEvent) {
    match key.code {
        KeyCode::Up => state.adjust_row(-(SPLIT_STEP as i16)),
        KeyCode::Down => state.adjust_row(SPLIT_STEP as i16),
        KeyCode::Char('m') => state.mode = state.mode.toggled(),
        KeyCode::Char('r') => state.row_split = 50,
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

/// Render one frame. Pure function of `state`, which is exactly what immediate
/// mode wants — no retained widgets.
///
/// The outer split is the canonical header/body/footer pattern: two
/// [`Constraint::Length`] bars top and bottom with a [`Constraint::Min`] body
/// soaking up the middle. The body is then turned into a 2-row × 3-column grid
/// by *nested* layouts (see [`render_grid`]).
fn render(frame: &mut Frame, state: &LoopState) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    render_header(frame, header_area, state);
    render_grid(frame, body_area, state);
    render_footer(frame, footer_area);
}

/// The top bar: current column mode and the row split. These echo the state
/// that drives the grid below, so the learner can correlate the controls with
/// the cell sizes — and, crucially, read the `mode` while comparing the column
/// widths printed in the panels.
fn render_header(frame: &mut Frame, area: Rect, state: &LoopState) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui \u{00b7} ex03 layout_basics ");

    let line = Line::from(vec![
        Span::styled("col mode ", Style::default().add_modifier(Modifier::DIM)),
        Span::styled(
            state.mode.label(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "   row split ",
            Style::default().add_modifier(Modifier::DIM),
        ),
        Span::styled(
            format!("{}/{}", state.row_split, 100 - state.row_split),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ]);

    frame.render_widget(Paragraph::new(line).block(block), area);
}

/// Build the 2-row × 3-column grid out of **nested** layouts and render each
/// cell.
///
/// This is the heart of the lesson. First split `area` vertically into a top
/// and bottom row using the plain `Percentage` row split. Then split *each* row
/// horizontally into [`COLS`] columns using the current mode's thirds
/// constraints. The resulting rects are the grid cells; each is handed to
/// [`render_panel`], which prints that cell's own computed dimensions.
///
/// The column constraints are built once and reused for both rows, so the grid
/// columns line up — and so the two rows print *identical* column widths,
/// making the per-column `w` the single number to watch as `m` is toggled.
fn render_grid(frame: &mut Frame, area: Rect, state: &LoopState) {
    // First (vertical) split: the body becomes a top row and a bottom row. This
    // axis is a plain even 2-way `Percentage` split — the foil to the thirds.
    let [top_row, bottom_row] = Layout::vertical(state.row_constraints()).areas(area);

    // Second (horizontal) split, applied to each row independently. The thirds
    // constraints come from the current mode; this is the split that visibly
    // changes when `m` toggles Percentage(33)x3 vs Ratio(1,3)x3.
    let col_constraints = state.mode.column_constraints();
    let top_cells: [Rect; COLS] = Layout::horizontal(col_constraints).areas(top_row);
    let bottom_cells: [Rect; COLS] = Layout::horizontal(col_constraints).areas(bottom_row);

    // Label columns A/B/C across the top row and D/E/F across the bottom row.
    for (index, cell) in top_cells.into_iter().enumerate() {
        render_panel(frame, cell, &format!("Col {}", column_label(index)));
    }
    for (index, cell) in bottom_cells.into_iter().enumerate() {
        render_panel(frame, cell, &format!("Col {}", column_label(COLS + index)));
    }
}

/// Map a flat cell index (0..2*COLS) to a panel letter: top row A/B/C, bottom
/// row D/E/F. Falls back to `?` if the index is somehow out of range, keeping
/// this panic-free.
fn column_label(index: usize) -> char {
    const LABELS: [char; 2 * COLS] = ['A', 'B', 'C', 'D', 'E', 'F'];
    LABELS.get(index).copied().unwrap_or('?')
}

/// Render one grid cell: a bordered block whose body prints the cell's own
/// computed [`Rect`]. Those four numbers are the layout solver's output for
/// this panel — and the `w` (width) is the observable payload of this lesson:
/// toggling `m` switches the three columns between uneven `Percentage(33)`
/// thirds and even `Ratio(1, 3)` thirds, and you read that difference straight
/// off the printed widths.
fn render_panel(frame: &mut Frame, area: Rect, title: &str) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {title} "));

    let body = vec![
        Line::from(Span::styled(
            "computed Rect",
            Style::default().add_modifier(Modifier::DIM),
        )),
        Line::from(vec![
            Span::styled("x ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                area.x.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("  y ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                area.y.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("w ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                area.width.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("  h ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                area.height.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
    ];

    frame.render_widget(Paragraph::new(body).block(block), area);
}

/// The bottom bar: key hints. Static, but rendered every frame like everything
/// else — immediate mode has no "draw once" concept.
fn render_footer(frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::ALL);

    let line = Line::from(Span::styled(
        "\u{2191}\u{2193} row split  \u{00b7}  m cols (% \u{2194} ratio)  \u{00b7}  \
         r reset  \u{00b7}  q/Esc/Ctrl-C quit",
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}
