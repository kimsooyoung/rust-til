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
    use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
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
        install_panic_hook();

        enable_raw_mode().context("failed to enable raw mode")?;
        execute!(stdout(), EnterAlternateScreen).context("failed to enter the alternate screen")?;

        build_terminal()
    }

    /// Enter "TUI mode" *with mouse capture enabled* and return a ready-to-draw
    /// [`Tui`].
    ///
    /// This is the mouse-aware sibling of [`init`]. It performs the same steps in
    /// the same order — install the chaining panic hook, enable raw mode, switch
    /// to the alternate screen — and then additionally enables **mouse capture**
    /// so the program receives [`Event::Mouse`](ratatui::crossterm::event::Event)
    /// events (clicks, scroll, drag, motion).
    ///
    /// ## Why this is a separate function (the teaching point)
    ///
    /// Mouse capture is *extra* global terminal state with its own teardown cost:
    /// once enabled, the terminal stops handling the mouse normally (you can no
    /// longer select/copy text with the mouse the usual way) until it is
    /// explicitly disabled again. Most lessons only care about the keyboard and a
    /// resize, so paying that cost — and the risk of leaving it on — would be pure
    /// downside for them. Keeping mouse capture opt-in via this dedicated
    /// constructor means [`init`] stays the cheap default and only lessons that
    /// genuinely want mouse input reach for [`init_with_mouse`].
    ///
    /// Crucially, the panic hook installed here is the **same** chaining hook
    /// [`init`] installs, and that hook now also runs [`DisableMouseCapture`] as
    /// part of teardown (see [`restore`]). So mouse capture is torn down on *both*
    /// the normal-exit path and the panic path — there is no exit through which a
    /// captured mouse can leak out into the user's restored shell.
    ///
    /// # Errors
    ///
    /// Returns an error if raw mode cannot be enabled, the alternate screen
    /// cannot be entered, mouse capture cannot be enabled, or ratatui fails to
    /// build the [`Terminal`].
    pub fn init_with_mouse() -> Result<Tui> {
        install_panic_hook();

        enable_raw_mode().context("failed to enable raw mode")?;
        // Enter the alternate screen and enable mouse capture together: both are
        // entering "extra terminal state" and both are undone by `restore`.
        execute!(stdout(), EnterAlternateScreen, EnableMouseCapture)
            .context("failed to enter the alternate screen with mouse capture")?;

        build_terminal()
    }

    /// Leave "TUI mode": switch off the alternate screen, disable mouse capture,
    /// and disable raw mode.
    ///
    /// Call this on the normal exit path of every lesson. It is also invoked
    /// automatically by the panic hook that [`init`] / [`init_with_mouse`]
    /// install, so the terminal is restored whether the program ends cleanly or
    /// unwinds.
    ///
    /// The operations are the mirror image of [`init`] / [`init_with_mouse`],
    /// applied in reverse order: leave the alternate screen first (so the cursor
    /// returns to the original buffer), then disable mouse capture, then disable
    /// raw mode.
    ///
    /// Note that [`DisableMouseCapture`] is run **unconditionally**, even for
    /// lessons that entered with plain [`init`] and never enabled capture. That is
    /// safe: disabling capture that was never enabled just emits the (harmless)
    /// disable escape sequence, so a single teardown path can serve both
    /// constructors without tracking whether the mouse was on.
    ///
    /// # Errors
    ///
    /// Returns an error if any teardown step fails. On the panic path the caller
    /// deliberately ignores this.
    pub fn restore() -> Result<()> {
        // Leave alternate screen and disable mouse capture in one batch (the
        // inverse of how `init_with_mouse` set them up), then drop raw mode last.
        execute!(stdout(), LeaveAlternateScreen, DisableMouseCapture)
            .context("failed to leave the alternate screen / disable mouse capture")?;
        disable_raw_mode().context("failed to disable raw mode")?;
        Ok(())
    }

    /// Install the chaining panic hook shared by [`init`] and [`init_with_mouse`].
    ///
    /// Factored out so the two constructors install *exactly* the same hook and
    /// the restore logic lives in one place ([`restore`]). The hook restores the
    /// terminal first — including disabling mouse capture — then chains to the
    /// previously installed hook so the normal backtrace still prints into the
    /// now-clean shell.
    fn install_panic_hook() {
        // Chain, don't clobber: grab whatever hook is currently installed so we
        // can still defer to it after we have cleaned the terminal up.
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            // Best-effort restore: we are already panicking, so there is nothing
            // sensible to do with an error here except ignore it and let the
            // real backtrace through. `restore` also disables mouse capture, so
            // the panic path tears down everything `init_with_mouse` set up.
            let _ = restore();
            previous_hook(panic_info);
        }));
    }

    /// Build the ratatui [`Terminal`] over standard output. Shared by [`init`]
    /// and [`init_with_mouse`]; the only difference between them is which terminal
    /// state they enable before this point.
    fn build_terminal() -> Result<Tui> {
        let backend = CrosstermBackend::new(stdout());
        Terminal::new(backend).context("failed to create the ratatui terminal")
    }
}
