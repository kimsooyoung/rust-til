//! # ex01 — Hello, terminal: the safe enter/restore skeleton + draw loop
//!
//! This is lesson one. It does almost nothing *useful* on purpose — its whole
//! job is to teach the skeleton that **every** later lesson is built on:
//!
//! 1. Safely take over the terminal ("TUI mode").
//! 2. Run an immediate-mode draw/poll loop that stays visibly alive.
//! 3. Hand the terminal back exactly as we found it on exit — even on panic.
//!
//! ## Raw mode and the alternate screen — what and why
//!
//! Normally a terminal is *cooked*: it echoes your keystrokes, buffers input a
//! line at a time, and your program's output scrolls into the shell's
//! scrollback. A TUI wants none of that. So before we draw, we switch on:
//!
//! * **Raw mode** — input arrives keypress-by-keypress with no echo, so *we*
//!   decide what appears on screen and can react to a single `q` instantly.
//! * **The alternate screen** — a separate full-screen buffer (the one `vim`
//!   and `less` use). When we leave it, the user's original shell contents are
//!   still right there, unscrolled and unscribbled.
//!
//! ## Why restoring (and the panic hook) is mandatory
//!
//! Both of those states are *global terminal state*, not something scoped to
//! our process. If we exit without undoing them, we hand the user back a
//! terminal that no longer echoes their typing and is stuck on a blank
//! alternate buffer — they usually have to blindly type `reset`. A normal
//! return path can call `restore()`, but a **panic** would unwind straight past
//! it. That is why [`shared::terminal::init`] installs a panic hook that
//! restores the terminal *first*, then lets the real backtrace print into the
//! now-healthy shell. Study that function — it is the single most important
//! safety habit in TUI programming.
//!
//! ## The shape of the draw/poll loop
//!
//! ratatui is *immediate mode*: there is no retained widget tree. Every frame
//! we describe the entire screen from scratch inside `terminal.draw(|frame| …)`,
//! and ratatui diffs it against the previous frame to emit minimal terminal
//! writes. The loop here is the canonical pattern:
//!
//! ```text
//! loop {
//!     terminal.draw(render)?;          // describe this frame
//!     if event::poll(timeout)? {       // is input waiting?
//!         match event::read()? { … }   // handle it (maybe quit)
//!     }
//!     // poll's timeout is also our frame tick: it bounds how long we block,
//!     // so the on-screen counter keeps advancing even with no keypresses.
//! }
//! ```
//!
//! ## Why there is no logging
//!
//! You will not find `println!` / `dbg!` / `tracing` anywhere here. While the
//! alternate screen is active, anything written to stdout lands *on top of* the
//! rendered frame and corrupts the display. Diagnostics in a TUI belong inside
//! the UI (a status line), never on stdout. We surface "is it alive?" the right
//! way instead: by drawing a ticking counter.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex01
//! cargo run -p ex01_hello_terminal
//! ```
//!
//! Press `q`, `Esc`, or `Ctrl-C` to quit.

use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Alignment;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. This doubles as the frame tick: ~125 ms ≈ 8 redraws per second,
/// which is smooth enough for a ticking counter without busy-spinning the CPU.
const TICK: Duration = Duration::from_millis(125);

fn main() -> Result<()> {
    // Take over the terminal. From here on, a panic will still restore it
    // thanks to the hook installed inside `init`.
    let mut terminal = terminal::init()?;

    // `start` anchors the elapsed-seconds readout; `frames` counts how many
    // times we have redrawn. Either changing on screen proves the loop is live.
    let start = Instant::now();
    let mut frames: u64 = 0;

    let run_result = run(&mut terminal, start, &mut frames);

    // Restore on the *normal* path, before returning. The panic path is covered
    // separately by the hook in `init`, so we only need this for clean exits.
    // We restore first, then propagate any error from the loop, so a loop error
    // never leaves the terminal wedged.
    terminal::restore()?;
    run_result
}

/// The draw/poll loop, factored out so `main` can guarantee `restore()` runs
/// after it regardless of how the loop returns.
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, start: Instant, frames: &mut u64) -> Result<()> {
    loop {
        let elapsed = start.elapsed();
        // Describe the whole screen for this frame. Resizes need no special
        // handling: immediate mode re-lays-out against the current size for free.
        terminal.draw(|frame| render(frame, *frames, elapsed))?;
        *frames += 1;

        // Block up to TICK for input. If none arrives, we fall through and
        // redraw anyway, advancing the counter.
        if event::poll(TICK)?
            && let Event::Key(key) = event::read()?
            && is_quit(key)
        {
            return Ok(());
        }
    }
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`.
///
/// We gate on [`KeyEventKind::Press`] so that on terminals which also report
/// key *release* events we don't act twice on a single tap.
fn is_quit(key: KeyEvent) -> bool {
    if key.kind != KeyEventKind::Press {
        return false;
    }
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// Render one frame: a bordered block wrapping a centered, live-updating
/// paragraph. Pure function of the frame state, which is exactly what
/// immediate-mode rendering wants — no hidden retained widgets.
fn render(frame: &mut Frame, frames: u64, elapsed: Duration) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui · ex01 hello_terminal ");

    // The live-updating values: a frame counter and elapsed seconds. Either one
    // changing on screen is the proof that the draw loop is actually running.
    let body = vec![
        Line::from(Span::styled(
            "Hello, ratatui!",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(format!(
            "frame #{frames}  ·  elapsed {:.1}s",
            elapsed.as_secs_f64(),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "press q (or Esc) to quit",
            Style::default().add_modifier(Modifier::DIM),
        )),
    ];

    let paragraph = Paragraph::new(body)
        .block(block)
        .alignment(Alignment::Center);

    frame.render_widget(paragraph, frame.area());
}
