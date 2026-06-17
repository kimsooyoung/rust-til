//! # ex02 — The draw/event loop, up close: poll, read, and the crossterm `Event`
//!
//! Lesson one ([`ex01_hello_terminal`]) showed the *skeleton*: enter TUI mode,
//! run a loop, restore on the way out. It quietly drew a ticking counter and
//! only ever looked at the keyboard to ask "is this a quit key?". This lesson
//! slows the loop down and makes the **event handling itself** the subject:
//! what `crossterm` actually hands us each iteration, and how we turn that into
//! a redraw.
//!
//! ## The immediate-mode mental model (the one idea to internalize)
//!
//! ratatui is *immediate mode*: there is no retained widget tree that you mutate
//! and that redraws itself. Instead, **every loop iteration redraws the entire
//! frame from the current state**. There is no "update this label" call — you
//! re-describe the whole screen, every time, and ratatui diffs your new frame
//! against the last one to emit the minimal terminal writes. That inverts the
//! usual GUI intuition: the screen is a pure function of your state, recomputed
//! continuously, rather than a thing you incrementally edit.
//!
//! Given that, the loop's only job is: keep the state current and keep redrawing.
//! Two things drive a redraw here:
//!
//! 1. **An event** — a keypress or a resize arrived; we fold it into the state.
//! 2. **A poll-timeout tick** — *no* input arrived within the timeout; we redraw
//!    anyway (bumping a tick counter) so the UI stays visibly alive.
//!
//! ## `poll` vs `read` — the two-call rhythm
//!
//! crossterm separates *"is there input?"* from *"give me the input"*:
//!
//! * [`event::poll(timeout)`] returns `Ok(true)` if an event is ready to be read
//!   within `timeout`, or `Ok(false)` if the timeout elapsed with nothing
//!   waiting. It does **not** consume anything.
//! * [`event::read()`] consumes and returns the next [`Event`]. It *blocks*
//!   until one exists — so we only ever call it after `poll` returned `true`,
//!   guaranteeing it returns immediately.
//!
//! The key teaching point: **`poll` returning `false` is a timeout tick, not an
//! error and not idleness to be ignored.** That bounded wait is exactly what
//! keeps the loop responsive between keystrokes — without it we would block in
//! `read()` forever and the tick counter would freeze until you pressed a key.
//!
//! ## The events we handle
//!
//! crossterm's [`Event`] is an enum; this lesson matches four of its variants:
//!
//! * [`Event::Key`] — a key event. We gate on [`KeyEventKind::Press`] (some
//!   terminals also report `Repeat`/`Release`; ignoring those stops us logging a
//!   single tap two or three times) and record both the [`KeyCode`] and any
//!   [`KeyModifiers`] (Ctrl/Alt/Shift), e.g. `Char('a') + CTRL`.
//! * [`Event::Resize`] — the terminal was resized; carries the new
//!   `width × height`. The status area reflects the new size immediately —
//!   immediate mode re-lays-out against the current size for free, so we only
//!   log it; we don't have to manually move anything.
//! * [`Event::Mouse`] — a mouse event. This lesson **enables mouse capture** via
//!   [`shared::terminal::init_with_mouse`], so these now actually arrive. Mouse
//!   capture is global terminal state with its own teardown, but that is handled
//!   for us: the shared panic hook *and* `restore` both disable it, so it is torn
//!   down on every exit path. To keep the log readable we record only the
//!   *meaningful, low-volume* kinds — button-down clicks and scroll wheel — and
//!   deliberately **drop** the high-frequency `Up`/`Drag`/`Moved` kinds that would
//!   otherwise flood the log on every pixel of motion.
//! * everything else (focus, paste) — collapsed into a single "other" entry.
//!
//! ## Why there is no logging
//!
//! As in ex01: no `println!` / `dbg!` / `tracing` while the alternate screen is
//! live. Anything written to stdout lands *on top of* the rendered frame and
//! corrupts it. The "log" in this lesson is therefore an on-screen pane, which
//! is also the point — diagnostics in a TUI belong inside the UI.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex02
//! cargo run -p ex02_draw_event_loop
//! ```
//!
//! Press keys, click/scroll with the mouse, and resize the window to watch the
//! log fill up. Press `q`, `Esc`, or `Ctrl-C` to quit.

use std::collections::VecDeque;
use std::time::Duration;

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};

use shared::terminal;

/// How long [`event::poll`] waits for input before reporting a timeout. This
/// doubles as the frame tick: ~150 ms ≈ 6–7 redraws per second, lively enough to
/// see the tick counter move without busy-spinning the CPU. A *longer* timeout
/// than ex01's so the poll-timeout-vs-event distinction is easier to watch.
const TICK: Duration = Duration::from_millis(150);

/// How many past events the on-screen log keeps. Bounded so the history can't
/// grow without limit over a long session; older entries fall off the back.
const LOG_CAPACITY: usize = 14;

/// The loop-local state this lesson tracks. Intentionally tiny: a counter, the
/// last terminal size we were told about, and a bounded ring of log lines.
///
/// This is *not* the App/state-vs-render split that a later lesson (ex08)
/// introduces — it is just enough shared scratch space for the loop, kept here
/// so `render` can stay a pure function of it.
struct LoopState {
    /// Incremented on every loop iteration (every redraw), whether the redraw
    /// was triggered by an event or by a poll timeout. Proof the loop is live.
    ticks: u64,
    /// Newest-first ring of human-readable event descriptions. Front is the most
    /// recent; capped at [`LOG_CAPACITY`]. Each entry is pre-formatted so
    /// `render` does no string work.
    log: VecDeque<String>,
    /// The last event we received, rendered into the status area as a headline.
    /// `None` until the first event arrives (pure ticks don't set it).
    last_event: Option<String>,
    /// Monotonic sequence number stamped on each logged event, so repeated
    /// identical keypresses are still visibly distinct in the log.
    seq: u64,
}

impl LoopState {
    fn new() -> Self {
        Self {
            ticks: 0,
            log: VecDeque::with_capacity(LOG_CAPACITY),
            last_event: None,
            seq: 0,
        }
    }

    /// Record one event: stamp it with the next sequence number, set it as the
    /// "last event" headline, and push it to the front of the bounded log,
    /// evicting the oldest entry if we are at capacity.
    fn record(&mut self, description: String) {
        self.seq += 1;
        self.last_event = Some(description.clone());
        if self.log.len() == LOG_CAPACITY {
            self.log.pop_back();
        }
        self.log
            .push_front(format!("#{:>4}  {description}", self.seq));
    }
}

fn main() -> Result<()> {
    // Take over the terminal *with mouse capture* so we receive `Event::Mouse`.
    // From here on, a panic will still restore it — and disable mouse capture —
    // thanks to the hook installed inside `init_with_mouse`.
    let mut terminal = terminal::init_with_mouse()?;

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
/// Each iteration: redraw the whole frame from `state`, then wait up to [`TICK`]
/// for input. If input arrives, fold it into `state` (and maybe quit); if the
/// poll times out, just bump the tick counter and loop — that timeout tick is
/// what keeps the UI live between keystrokes.
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, state: &mut LoopState) -> Result<()> {
    loop {
        // Describe the whole screen for this frame from the current state.
        terminal.draw(|frame| render(frame, state))?;
        state.ticks += 1;

        // Block up to TICK for input. `poll` is the "is anything waiting?"
        // question; only when it says yes do we `read` (which then returns
        // without blocking). A `false` here is a timeout tick: no input, but we
        // looped and redrew anyway.
        if !event::poll(TICK)? {
            continue;
        }

        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if is_quit(key) {
                    return Ok(());
                }
                state.record(format!("Key: {}", describe_key(key)));
            }
            // Non-press key kinds (Repeat/Release on terminals that report them)
            // are intentionally dropped so a single tap logs exactly once.
            Event::Key(_) => {}
            Event::Resize(width, height) => {
                state.record(format!("Resize \u{2192} {width}\u{00d7}{height}"));
            }
            // Mouse capture is on (see `init_with_mouse`), so these arrive. We log
            // only the low-volume, meaningful kinds — clicks and scroll — and drop
            // the rest. `describe_mouse` returns `None` for the noisy kinds
            // (`Up`/`Drag`/`Moved`), which fire on every pixel of motion and would
            // otherwise flood the log; we skip recording those entirely.
            Event::Mouse(mouse) => {
                if let Some(description) = describe_mouse(mouse) {
                    state.record(description);
                }
            }
            other => {
                // Focus / paste: collapsed into one entry. This arm keeps the
                // match exhaustive and future-proof.
                state.record(format!("Other: {other:?}"));
            }
        }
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

/// Format a key event the way the status/log shows it, e.g. `Char('a') + CTRL`,
/// `Enter`, or `F(5) + SHIFT`. Modifiers are appended only when present.
fn describe_key(key: KeyEvent) -> String {
    let code = match key.code {
        KeyCode::Char(c) => format!("Char({c:?})"),
        KeyCode::F(n) => format!("F({n})"),
        other => format!("{other:?}"),
    };
    let modifiers = describe_modifiers(key.modifiers);
    if modifiers.is_empty() {
        code
    } else {
        format!("{code} + {modifiers}")
    }
}

/// Render the active modifiers as a `+`-joined string (`CTRL+SHIFT`), or empty
/// when none are held.
fn describe_modifiers(modifiers: KeyModifiers) -> String {
    let mut parts = Vec::new();
    if modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("CTRL");
    }
    if modifiers.contains(KeyModifiers::ALT) {
        parts.push("ALT");
    }
    if modifiers.contains(KeyModifiers::SHIFT) {
        parts.push("SHIFT");
    }
    parts.join("+")
}

/// Format a mouse event for the log, or return `None` for kinds we deliberately
/// drop.
///
/// We keep only the *meaningful, low-volume* kinds so the log stays readable:
///
/// * [`MouseEventKind::Down`] — a button click, e.g. `Mouse: click Left @ (12,4)`.
/// * [`MouseEventKind::ScrollUp`] / [`MouseEventKind::ScrollDown`] — the wheel,
///   e.g. `Mouse: scroll up @ (12,4)`.
///
/// The high-frequency kinds — `Up`, `Drag`, and `Moved` — fire continuously as
/// the pointer moves and would flood the log, so we return `None` and the caller
/// records nothing. Position uses the event's own `column`/`row` (0-based cells).
fn describe_mouse(mouse: MouseEvent) -> Option<String> {
    let (col, row) = (mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::Down(button) => Some(format!(
            "Mouse: click {} @ ({col},{row})",
            describe_button(button)
        )),
        MouseEventKind::ScrollUp => Some(format!("Mouse: scroll up @ ({col},{row})")),
        MouseEventKind::ScrollDown => Some(format!("Mouse: scroll down @ ({col},{row})")),
        // `Up`, `Drag`, `Moved`, and any scroll variants we don't surface: dropped
        // to keep the log free of motion spam.
        _ => None,
    }
}

/// Name a mouse button for the log: `Left`, `Right`, or `Middle`.
fn describe_button(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "Left",
        MouseButton::Right => "Right",
        MouseButton::Middle => "Middle",
    }
}

/// Render one frame: a status header over a scrolling event log. Pure function
/// of `state`, which is exactly what immediate mode wants — no retained widgets.
///
/// We split the screen with a [`Layout`]: a fixed-height status block on top and
/// the rest given to the log. This also previews the layout lesson — splitting an
/// area into [`Constraint`]-sized chunks is the bread and butter of TUI layout.
fn render(frame: &mut Frame, state: &LoopState) {
    let area = frame.area();
    let [status_area, log_area] =
        Layout::vertical([Constraint::Length(6), Constraint::Min(0)]).areas(area);

    render_status(frame, status_area, state);
    render_log(frame, log_area, state);
}

/// The top status pane: live terminal size, the tick counter, and the most
/// recent event as a headline.
fn render_status(frame: &mut Frame, area: ratatui::layout::Rect, state: &LoopState) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui \u{00b7} ex02 draw_event_loop \u{00b7} status ");

    // `area` is the *outer* rect; the bordered block consumes one cell on each
    // side, so the size we report is the full frame area (what the user sees as
    // the window), tracked live via Event::Resize.
    let size = frame.area();
    let last = state
        .last_event
        .as_deref()
        .unwrap_or("(none yet \u{2014} press a key or resize)");

    let body = vec![
        Line::from(vec![
            Span::styled("size  ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                format!("{}\u{00d7}{}", size.width, size.height),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("   ticks  ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(
                state.ticks.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("last  ", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(last, Style::default().add_modifier(Modifier::BOLD)),
        ]),
        Line::from(Span::styled(
            "press keys / resize to log events  \u{00b7}  q, Esc, or Ctrl-C to quit",
            Style::default().add_modifier(Modifier::DIM),
        )),
    ];

    frame.render_widget(Paragraph::new(body).block(block), area);
}

/// The bottom log pane: the bounded event history, newest at the top. Each
/// keypress or resize visibly appends an entry here — that growing list is the
/// observable proof that the event loop is doing what the docs describe.
fn render_log(frame: &mut Frame, area: ratatui::layout::Rect, state: &LoopState) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" event log (newest first, last {LOG_CAPACITY}) "));

    let items: Vec<ListItem> = state
        .log
        .iter()
        .map(|entry| ListItem::new(Line::from(entry.as_str())))
        .collect();

    frame.render_widget(List::new(items).block(block), area);
}
