//! # `shared` — common helpers for the utils_3_tui ratatui + crossterm tutorial
//!
//! This is the `shared` crate of the `utils_3_tui` workspace: a hands-on,
//! lesson-by-lesson introduction to building terminal user interfaces with
//! [`ratatui`](https://ratatui.rs) on top of the [`crossterm`] backend, working
//! up toward a real-time robot-monitor dashboard.
//!
//! ## How the course is laid out
//!
//! Each *lesson* is its own crate in the workspace (e.g. `ex01_hello_terminal`),
//! with the runnable binary under `src/bin/exNN_*.rs`. Run any one with
//! `cargo run -p exNN_*` (or via the recipes in `justfile`). This crate is
//! **not** a lesson — it holds the small pieces of plumbing that every lesson
//! reuses, so the lessons themselves can stay focused on the *one* new concept
//! they are teaching. Lessons depend on it as `shared` and reach the helpers
//! through `shared::...`.
//!
//! ## What lives here (and what will, later)
//!
//! Right now there is exactly one helper module — [`terminal`] — because that
//! is the only shared machinery `ex01` needs: safely entering and leaving the
//! "TUI mode" of the terminal. As later lessons arrive, more reusable helpers
//! (a color/theme palette, dummy telemetry generators that fake robot joint
//! data, etc.) will be **added here** so the lessons don't each re-roll them.
//! We intentionally do **not** add those yet — a helper with no caller is dead
//! weight that drifts out of sync with its first real use.
//!
//! ## Why there is no logging
//!
//! You will notice the course never calls `println!`, `dbg!`, `tracing`, or any
//! other stdout/stderr logger while a UI is on screen. That is deliberate: a
//! TUI takes over the terminal (see [`terminal`]), and writing raw text into
//! that same stream scribbles over the rendered frame and corrupts the display.
//! Diagnostics, when we need them, go *into the UI itself* (a status line, a log
//! pane) — never to stdout.

pub mod terminal {
    //! Terminal lifecycle: entering and leaving "TUI mode" safely.
    //!
    //! A normal terminal echoes your keystrokes, processes them line-by-line
    //! (you only "get" input after Enter), and scrolls program output into the
    //! scrollback buffer. A TUI needs the opposite of all three, so before
    //! drawing anything we put the terminal into two special states:
    //!
    //! * **Raw mode** — turns off line buffering and echo, so we receive each
    //!   keypress *immediately* and decide ourselves what (if anything) to show.
    //! * **The alternate screen** — a separate, full-screen buffer (the same one
    //!   `vim` and `less` use). Drawing here means that when we leave, the user's
    //!   original shell scrollback reappears untouched.
    //!
    //! The crucial, easy-to-forget rule: **whatever we turn on, we must turn
    //! back off**, on *every* exit path — including a panic. See [`init`] for the
    //! panic-hook trick that makes that bulletproof.

    use std::io::{Stdout, stdout};

    use anyhow::{Context, Result};
    use ratatui::Terminal;
    use ratatui::backend::CrosstermBackend;
    // Import crossterm via ratatui's re-export so these types are byte-identical to the
    // ones ratatui's backend expects; the direct `crossterm` dep in Cargo.toml is what
    // lets these lessons name and teach the crate.
    use ratatui::crossterm::execute;
    use ratatui::crossterm::terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    };

    /// The concrete terminal type used throughout the course: a ratatui
    /// [`Terminal`] driving the [`CrosstermBackend`] over standard output.
    ///
    /// Aliasing it keeps the lesson signatures short and means that if we ever
    /// swap the backend or the writer, only this one line changes.
    pub type Tui = Terminal<CrosstermBackend<Stdout>>;

    /// Enter "TUI mode" and return a ready-to-draw [`Tui`].
    ///
    /// This performs three steps, in order:
    ///
    /// 1. **Install a panic hook** that restores the terminal *before* the
    ///    normal panic message is printed.
    /// 2. Enable raw mode.
    /// 3. Switch to the alternate screen.
    ///
    /// ## Why the panic hook matters (the teaching point)
    ///
    /// Suppose a lesson panics in the middle of rendering — an out-of-bounds
    /// index, an `unwrap` on `None`, anything. Rust will unwind the stack and
    /// print a backtrace, but it does **not** know our terminal is in raw mode
    /// on the alternate screen. The panic message would be dumped into the raw
    /// alternate buffer (no echo, no line wrapping, no cursor) and then the
    /// process would exit *without* ever running our [`restore`] call. The user
    /// is left staring at a wedged, garbled terminal that no longer echoes what
    /// they type.
    ///
    /// To prevent that, we replace the default panic hook with one that first
    /// calls [`restore`] (leave the alternate screen, disable raw mode) and
    /// *then* chains to the previously installed hook so the normal, readable
    /// backtrace still prints — now into the user's restored shell. We capture
    /// the prior hook with [`std::panic::take_hook`] and call it, rather than
    /// discarding it, so we cooperate with (rather than clobber) any hook the
    /// runtime or a test harness already set up.
    ///
    /// # Errors
    ///
    /// Returns an error if raw mode cannot be enabled, the alternate screen
    /// cannot be entered, or ratatui fails to build the [`Terminal`].
    pub fn init() -> Result<Tui> {
        // Chain, don't clobber: grab whatever hook is currently installed so we
        // can still defer to it after we have cleaned the terminal up.
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            // Best-effort restore: we are already panicking, so there is nothing
            // sensible to do with an error here except ignore it and let the
            // real backtrace through.
            let _ = restore();
            previous_hook(panic_info);
        }));

        enable_raw_mode().context("failed to enable raw mode")?;
        execute!(stdout(), EnterAlternateScreen).context("failed to enter the alternate screen")?;

        let backend = CrosstermBackend::new(stdout());
        let terminal = Terminal::new(backend).context("failed to create the ratatui terminal")?;
        Ok(terminal)
    }

    /// Leave "TUI mode": switch off the alternate screen and disable raw mode.
    ///
    /// Call this on the normal exit path of every lesson. It is also invoked
    /// automatically by the panic hook that [`init`] installs, so the terminal
    /// is restored whether the program ends cleanly or unwinds.
    ///
    /// The operations are the mirror image of [`init`], applied in reverse
    /// order: leave the alternate screen first (so the cursor returns to the
    /// original buffer), then disable raw mode.
    ///
    /// # Errors
    ///
    /// Returns an error if leaving the alternate screen or disabling raw mode
    /// fails. On the panic path the caller deliberately ignores this.
    pub fn restore() -> Result<()> {
        execute!(stdout(), LeaveAlternateScreen).context("failed to leave the alternate screen")?;
        disable_raw_mode().context("failed to disable raw mode")?;
        Ok(())
    }
}
