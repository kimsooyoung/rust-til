//! # ex07 — `Style`, `Color`, `Modifier`, and a reusable **theme**
//!
//! Lesson four built the four *static* widgets ([`Block`], [`Paragraph`],
//! [`Tabs`], a plain [`List`]) and deliberately touched styling only enough to
//! prove a `Paragraph` can hold a styled run — it explicitly *deferred*
//! systematic styling, color, and theming to **this** lesson. Lesson six then
//! put live data-viz widgets on screen with ad-hoc per-widget colors. This
//! lesson is where styling becomes a *system*: we learn the three styling
//! primitives ratatui gives us, then fold them into a single [`Theme`] the rest
//! of the dashboard can reuse, and finally apply that theme to the one pattern a
//! real monitor lives or dies by — **threshold-based conditional coloring**.
//!
//! Per this repo's teaching principle the screen itself has to *demonstrate* the
//! concept, so the threshold panel sweeps a value 0 → 100 → 0 automatically and
//! you watch the gauge and the big readout transition green → yellow → red and
//! back, live.
//!
//! ## [`Style`] — the unit of styling, and how it *composes*
//!
//! A [`Style`] is a small bundle of optional attributes: a foreground color
//! ([`Style::fg`]), a background color ([`Style::bg`]), and a set of text
//! [`Modifier`]s ([`Style::add_modifier`] / [`Style::remove_modifier`]). Every
//! field is *optional* — a `Style::default()` changes nothing, and a style only
//! overrides the attributes it actually sets. That is what makes styles
//! **composable**:
//!
//! * **Builder chaining** — `Style::default().fg(...).bg(...).add_modifier(...)`
//!   builds one style up attribute by attribute. (Each setter returns the style
//!   by value, so this is a move-chain, not mutation in place.)
//! * **[`Style::patch`]** — `base.patch(overlay)` layers `overlay` *on top of*
//!   `base`: any attribute the overlay sets wins, any it leaves unset falls
//!   through to `base`. This is exactly how a theme works — define a `base` look
//!   once, then `patch` a small accent (a color, a `BOLD`) per element without
//!   re-specifying everything. The [`Theme`] below leans on this.
//!
//! ## [`Color`] — three ways to name a color, and graceful degradation
//!
//! ratatui's [`Color`] enum covers three families, all used in the palette panel:
//!
//! * **Named ANSI** — [`Color::Red`], [`Color::Green`], [`Color::Cyan`], … the 16
//!   classic terminal colors. These are the most portable: every terminal has
//!   them, and the user's color scheme decides their exact shade.
//! * **Indexed (256-color)** — [`Color::Indexed`]`(n)` picks entry `n` of the
//!   xterm 256-color cube (`0..=15` are the named colors, `16..=231` a 6×6×6 RGB
//!   cube, `232..=255` a grayscale ramp). Portable to any 256-color terminal.
//! * **Truecolor RGB** — [`Color::Rgb`]`(r, g, b)` asks for an exact 24-bit color.
//!   This needs a **truecolor-capable** terminal (one advertising
//!   `COLORTERM=truecolor` or `24bit`). On a terminal without it, ratatui /
//!   crossterm **degrade gracefully** — the request is approximated by the
//!   nearest 256-color or ANSI entry rather than failing — so the gradients still
//!   render, just more coarsely. (This is why the `justfile` recipe exports
//!   `TERM=xterm-256color`: a sane floor everywhere.)
//!
//! ## A cohesive truecolor palette (**Catppuccin Mocha**), and graceful degradation
//!
//! Where ex06 scattered named-ANSI literals per widget, this lesson skins the
//! *entire* chrome from a single curated **truecolor** palette — the popular
//! [Catppuccin Mocha] scheme — declared as named [`Color::Rgb`] associated
//! constants on [`Theme`] (so the palette is centralized and self-documenting),
//! then assembled into the theme in [`Theme::new`]. Because every chrome color is
//! a 24-bit RGB request, the whole UI **degrades gracefully** on a non-truecolor
//! terminal: ratatui/crossterm approximate each `Rgb` to the nearest 256-color or
//! ANSI entry, so you still get a coherent (if coarser) skin rather than a
//! failure. The semantic severity roles ([`Theme::ok`] / [`Theme::warn`] /
//! [`Theme::crit`]) are likewise truecolor now, so the threshold demo recolors in
//! the same palette family as the rest of the screen.
//!
//! [Catppuccin Mocha]: https://github.com/catppuccin/catppuccin
//!
//! ## [`Modifier`] — text-attribute bitflags you can combine
//!
//! [`Modifier`] is a [`bitflags`]-style set of text attributes:
//! [`Modifier::BOLD`], [`Modifier::ITALIC`], [`Modifier::UNDERLINED`],
//! [`Modifier::DIM`], [`Modifier::REVERSED`], [`Modifier::CROSSED_OUT`],
//! [`Modifier::SLOW_BLINK`], and more. Because it is a bitflag set you **combine**
//! them with `|` — e.g. `Modifier::BOLD | Modifier::UNDERLINED` — and add the
//! whole combination to a style in one [`Style::add_modifier`] call. The
//! modifiers panel labels each sample with its name so you can correlate
//! name ↔ effect. Note that some attributes are **terminal-dependent**: italic,
//! blink, and crossed-out are honored by many but not all terminals, so a sample
//! may render plain on yours — that is the terminal, not the code.
//!
//! ## Define the theme **once**, apply it everywhere
//!
//! The core idea of this lesson is captured in the [`Theme`] struct: instead of
//! sprinkling `Color::Cyan` and `Modifier::BOLD` literals across every widget
//! (as ex06 did, deliberately), we centralize the palette and the text looks in
//! *one* value and have every panel pull its colors from it. Change the theme in
//! one place and the whole UI re-skins. The eventual robot-monitor dashboard
//! (ex08 onward) reuses exactly this idea — the theme becomes a field of the App.
//!
//! ## Three truecolor gradient showcases — and one teaching distinction
//!
//! The palette panel now renders **three** labeled [`Color::Rgb`] gradient ramps,
//! each one span-per-column so it reads as a continuous wash of color:
//!
//! * **(a) hue wheel** — a full rainbow across the panel width (HSV at S=V=1,
//!   via [`hue_to_rgb`] / [`hue_channel`]).
//! * **(b) severity gradient** — a smooth multi-stop lerp ok-green → warn-yellow →
//!   crit-red ([`severity_gradient`]). This bar is **continuous on purpose**:
//!   contrast it with the [`Gauge`] in the threshold panel, which uses the
//!   **discrete** zone colors of [`Theme::severity_color`] for *crisp* threshold
//!   semantics (a hard green→yellow→red flip exactly at `WARN`/`CRIT`). The
//!   gradient is for looks; the gauge is for meaning. Keeping the two side by side
//!   is the point — pretty interpolation is the *wrong* tool when a threshold has
//!   to read unambiguously.
//! * **(c) brightness ramp** — the primary accent (mauve) scaled from near-black
//!   up to full intensity ([`accent_brightness`]), a monochrome value ramp.
//!
//! Every ramp keeps each channel in `0..=255` with the same NaN-safe
//! round-then-clamp-then-cast pattern, and every per-column loop guards
//! `width > 0` so a one-cell-wide terminal can never divide by zero.
//!
//! ## The practical payload: **threshold-based conditional coloring**
//!
//! The single most useful styling pattern for a monitor is mapping a *value* to a
//! *color*: a metric that is fine reads green, one creeping up reads yellow, one
//! past the danger line reads red. [`Theme::severity_style`] (and its sibling
//! [`Theme::severity_color`]) encode that with two thresholds —
//! [`Theme::WARN`] (`60`) and [`Theme::CRIT`] (`85`):
//!
//! * `value < WARN` → **OK** (green)
//! * `WARN ≤ value < CRIT` → **WARN** (yellow)
//! * `value ≥ CRIT` → **CRIT** (red)
//!
//! The threshold panel sweeps a value through that whole range so you watch the
//! gauge fill *and recolor* as it crosses each line, with the two threshold
//! values printed alongside so the transitions are explained. When the final
//! monitor wires up real CPU / memory / joint-temperature metrics, it applies
//! this same `severity_style` to each — the demo value is just a stand-in for a
//! real metric.
//!
//! ## Interaction — auto-sweep with a manual override
//!
//! By default the value **auto-sweeps** as a triangle wave from an [`Instant`]
//! clock, so the color transitions happen on their own. To inspect an exact
//! color, take manual control: `Up`/`+` nudge the value up and `Down`/`-` nudge
//! it down (each manual nudge *pauses* the auto-sweep so the value parks where
//! you leave it); `r` resumes the auto-sweep. The value is always clamped to
//! `[0, 100]` — which also satisfies [`Gauge::percent`]'s `percent ≤ 100`
//! assertion.
//!
//! ## State and structure
//!
//! State is a single loop-local [`LoopState`] (the sweep [`Clock`], the current
//! value, and a manual-vs-auto flag). This is intentionally **not** the
//! App / state-vs-render split ex08 introduces — just enough scratch space so
//! `render` is a pure function of it. All number math is panic-free: the value is
//! clamped before any cast (the [`Gauge`] asserts `percent ≤ 100`), and every
//! truecolor RGB ramp keeps each channel in `0..=255`.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex06: no `println!` / `dbg!` / `tracing` while the alternate screen
//! is live. Anything written to stdout lands *on top of* the rendered frame and
//! corrupts it. Everything worth observing — the swept value, the zone, the
//! manual/auto state — is drawn into the UI instead.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex07
//! cargo run -p ex07_style_theme
//! ```
//!
//! Keys: `Up`/`+` and `Down`/`-` nudge the threshold value (and pause the
//! auto-sweep so you can park it); `r` resumes the auto-sweep. Press `q`, `Esc`,
//! or `Ctrl-C` to quit.

use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, Padding, Paragraph};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. ~80 ms is the **UI** refresh rate: smooth enough that the
/// auto-sweep animates fluidly without busy-spinning, and [`event::poll`] still
/// gates [`event::read`] so an idle UI never spins the CPU.
const TICK: Duration = Duration::from_millis(80);

/// How long one full triangle sweep (0 → 100 → 0) of the threshold value takes,
/// in seconds. Slow enough that each color zone is on screen for a beat so the
/// green → yellow → red transitions are easy to watch, not a blur.
const SWEEP_PERIOD_SECS: f64 = 12.0;

/// How much one `Up`/`Down` (or `+`/`-`) keypress nudges the threshold value, in
/// percentage points. Small enough to park precisely on either side of a
/// threshold and inspect the exact color there.
const NUDGE_STEP: f64 = 2.0;

/// The reusable styling palette for the whole dashboard — defined **once** here
/// and applied everywhere, instead of scattering color/modifier literals across
/// widgets (as ex06 did, deliberately).
///
/// The concrete colors are the [Catppuccin Mocha] scheme, declared as named
/// [`Color::Rgb`] associated constants (see [`Theme::BASE`] … [`Theme::RED`]) so
/// the palette is centralized and self-documenting; [`Theme::new`] just wires
/// those constants into the semantic fields below. Every field is **truecolor**
/// and degrades gracefully on a non-truecolor terminal (ratatui/crossterm
/// approximate each `Rgb` to the nearest 256-color/ANSI entry).
///
/// This is the lesson's reusable artifact: the final robot-monitor (ex08 onward)
/// keeps a `Theme` like this as a field of its App and pulls every widget's
/// colors from it, so the UI can be re-skinned from one place. The threshold
/// colors ([`Theme::ok`] / [`Theme::warn`] / [`Theme::crit`]) double as the
/// output of [`Theme::severity_color`], so the conditional-coloring pattern and
/// the static palette never drift apart.
///
/// [Catppuccin Mocha]: https://github.com/catppuccin/catppuccin
struct Theme {
    /// Border color for panel [`Block`]s — the primary accent, so the rounded
    /// frames read as part of a coherent skin.
    border: Color,
    /// Foreground for panel titles, paired with [`Modifier::BOLD`] in
    /// [`Theme::title_style`].
    title: Color,
    /// Foreground for secondary/label text (the small captions next to swatches
    /// and samples). Rendered [`Modifier::DIM`] via [`Theme::label_style`].
    label: Color,
    /// The primary accent (mauve) — titles, header emphasis, the accent bars in
    /// panel titles, and the brightness ramp all key off this.
    accent: Color,
    /// The darkest **base** background tone — used as the chip/inset background's
    /// darker sibling and as the dark end of the brightness ramp's conceptual
    /// floor. Kept on the theme so the whole base tone lives in one place.
    base: Color,
    /// A subtle raised-surface background for the key "chips" in the footer (and
    /// any element that wants to sit slightly proud of the base).
    surface: Color,
    /// Main body text color, brighter than [`Theme::label`].
    text: Color,
    /// The five **secondary accents** (blue, teal, sky, lavender, peach), used to
    /// label the gradient ramps and shown as a swatch row in the palette panel so
    /// the whole accent family is visible at once. Mauve stays the *primary*.
    secondary: [Color; 5],
    /// The "all good" color — below the [`Theme::WARN`] threshold.
    ok: Color,
    /// The "getting warm" color — at/above [`Theme::WARN`], below [`Theme::CRIT`].
    warn: Color,
    /// The "danger" color — at/above [`Theme::CRIT`].
    crit: Color,
}

impl Theme {
    // --- Catppuccin Mocha palette, as named truecolor constants. Centralizing
    // the raw RGB here (rather than inline in `new`) is the self-documenting
    // "palette table" the lesson is about: one place names every shade. ---

    /// Mocha **base** — the darkest background tone (`#1e1e2e`).
    const BASE: Color = Color::Rgb(0x1e, 0x1e, 0x2e);
    /// Mocha **surface0** — a raised surface tone for chips/insets (`#313244`).
    const SURFACE: Color = Color::Rgb(0x31, 0x32, 0x44);
    /// Mocha **overlay0** — a mid-gray for low-attention chrome (`#6c7086`).
    const OVERLAY: Color = Color::Rgb(0x6c, 0x70, 0x86);
    /// Mocha **text** — the main bright foreground (`#cdd6f4`).
    const TEXT: Color = Color::Rgb(0xcd, 0xd6, 0xf4);
    /// Mocha **subtext0** — secondary/label foreground (`#a6adc8`).
    const SUBTEXT: Color = Color::Rgb(0xa6, 0xad, 0xc8);
    /// Mocha **mauve** — the primary accent (`#cba6f7`).
    const MAUVE: Color = Color::Rgb(0xcb, 0xa6, 0xf7);
    /// Mocha **blue** — a secondary accent (`#89b4fa`).
    const BLUE: Color = Color::Rgb(0x89, 0xb4, 0xfa);
    /// Mocha **teal** — a secondary accent (`#94e2d5`).
    const TEAL: Color = Color::Rgb(0x94, 0xe2, 0xd5);
    /// Mocha **sky** — a secondary accent (`#89dceb`).
    const SKY: Color = Color::Rgb(0x89, 0xdc, 0xeb);
    /// Mocha **lavender** — a secondary accent (`#b4befe`).
    const LAVENDER: Color = Color::Rgb(0xb4, 0xbe, 0xfe);
    /// Mocha **peach** — a secondary accent (`#fab387`).
    const PEACH: Color = Color::Rgb(0xfa, 0xb3, 0x87);
    /// Mocha **green** — the OK severity color (`#a6e3a1`).
    const GREEN: Color = Color::Rgb(0xa6, 0xe3, 0xa1);
    /// Mocha **yellow** — the WARN severity color (`#f9e2af`).
    const YELLOW: Color = Color::Rgb(0xf9, 0xe2, 0xaf);
    /// Mocha **red** — the CRIT severity color (`#f38ba8`).
    const RED: Color = Color::Rgb(0xf3, 0x8b, 0xa8);

    /// The **warn** threshold, in percent: at/above this the severity color turns
    /// yellow. Documented as a constant so the threshold panel can print it and
    /// the value is impossible to get out of sync with the logic that uses it.
    const WARN: f64 = 60.0;

    /// The **crit** threshold, in percent: at/above this the severity color turns
    /// red. Must stay `> WARN` for the three-zone mapping to make sense.
    const CRIT: f64 = 85.0;

    /// The course's default palette: Catppuccin Mocha, wired from the named
    /// constants above into the semantic roles. The accent is **mauve**; **blue**,
    /// **teal**, **sky**, **lavender**, and **peach** are available secondaries
    /// (used to label the gradient ramps). Severity is green/yellow/red.
    fn new() -> Self {
        Self {
            border: Self::MAUVE,
            title: Self::MAUVE,
            label: Self::SUBTEXT,
            accent: Self::MAUVE,
            base: Self::BASE,
            surface: Self::SURFACE,
            text: Self::TEXT,
            secondary: [
                Self::BLUE,
                Self::TEAL,
                Self::SKY,
                Self::LAVENDER,
                Self::PEACH,
            ],
            ok: Self::GREEN,
            warn: Self::YELLOW,
            crit: Self::RED,
        }
    }

    /// A bordered, rounded [`Block`] pre-styled with the theme's accent border +
    /// bold accent title, a leading "▌" accent bar plus the given `mark` glyph in
    /// the title, the [`Theme::base`] background tone (so the whole UI sits on a
    /// cohesive Mocha base), and horizontal [`Padding`] so content breathes. This
    /// is the single place panel chrome is built, so every panel frames
    /// identically — the whole point of a theme.
    fn panel(&self, mark: &str, title: &str) -> Block<'_> {
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.border))
            .style(Style::default().bg(self.base))
            .padding(Padding::horizontal(1))
            .title(Line::from(vec![
                Span::styled("\u{258c}", Style::default().fg(self.accent)),
                Span::styled(format!("{mark} "), Style::default().fg(self.accent)),
                Span::styled(title.to_string(), self.title_style()),
                Span::raw(" "),
            ]))
    }

    /// Title text style: the theme title color, bold. Demonstrates `fg` +
    /// `add_modifier` composing into one reusable [`Style`].
    fn title_style(&self) -> Style {
        Style::default().fg(self.title).add_modifier(Modifier::BOLD)
    }

    /// Secondary-label style: the theme label color, dimmed. Used for the small
    /// captions that name each swatch / modifier sample.
    fn label_style(&self) -> Style {
        Style::default().fg(self.label).add_modifier(Modifier::DIM)
    }

    /// **The conditional-coloring primitive.** Map a value in `[0, 100]` to its
    /// **discrete** severity color via the two thresholds:
    ///
    /// * `value < WARN` → [`Theme::ok`]
    /// * `WARN ≤ value < CRIT` → [`Theme::warn`]
    /// * `value ≥ CRIT` → [`Theme::crit`]
    ///
    /// This is intentionally a *hard step*, not a gradient — a threshold has to
    /// read unambiguously, so the color flips crisply exactly at `WARN`/`CRIT`.
    /// (Contrast the continuous [`severity_gradient`] bar in the palette panel,
    /// which interpolates purely for looks.) It is total over all `f64` (NaN, by
    /// failing both `>=` comparisons, falls into the OK arm — a safe default), so
    /// callers never need to pre-validate.
    fn severity_color(&self, value: f64) -> Color {
        if value >= Self::CRIT {
            self.crit
        } else if value >= Self::WARN {
            self.warn
        } else {
            self.ok
        }
    }

    /// The severity color from [`Theme::severity_color`], wrapped in a bold
    /// [`Style`] ready to drop into a [`Gauge::gauge_style`] or a text [`Span`].
    /// The bold is what makes the recoloring read clearly as the value sweeps.
    fn severity_style(&self, value: f64) -> Style {
        Style::default()
            .fg(self.severity_color(value))
            .add_modifier(Modifier::BOLD)
    }

    /// The human-readable zone name for a value, matching [`Theme::severity_color`]'s
    /// arms. Shown next to the big readout so the color has a word attached.
    fn zone_name(value: f64) -> &'static str {
        if value >= Self::CRIT {
            "CRIT"
        } else if value >= Self::WARN {
            "WARN"
        } else {
            "OK"
        }
    }
}

/// A monotonic wall clock used to drive the auto-sweep triangle wave. Unlike
/// ex06's clock this one never pauses *time*; instead the sweep is paused by the
/// manual-override flag in [`LoopState`], so a plain elapsed-seconds reading is
/// all we need.
struct Clock {
    /// Origin of time, captured once at construction.
    start: Instant,
}

impl Clock {
    /// Start the clock at effective time zero.
    fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    /// Seconds elapsed since construction.
    fn seconds(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
}

/// The loop-local state this lesson tracks: the sweep clock, the current
/// threshold value, and whether the user has taken manual control.
///
/// Intentionally tiny — this is *not* the App / render split ex08 introduces,
/// just enough scratch space so `render` stays a pure function of it.
struct LoopState {
    /// Drives the auto-sweep triangle wave.
    clock: Clock,
    /// The current threshold value, always kept in `[0, 100]`. In auto mode this
    /// is recomputed from the clock each tick; in manual mode it holds whatever
    /// the user nudged it to.
    value: f64,
    /// `true` once the user has nudged the value with `Up`/`Down`/`+`/`-`, which
    /// freezes the auto-sweep so they can inspect an exact color. `r` clears it.
    manual: bool,
}

impl LoopState {
    /// Start in auto-sweep mode at the bottom of the range, so the very first
    /// thing the learner sees is the value climbing out of the green zone.
    fn new() -> Self {
        Self {
            clock: Clock::new(),
            value: 0.0,
            manual: false,
        }
    }

    /// Advance the swept value for this tick. In auto mode the value tracks a
    /// triangle wave derived from the clock; in manual mode it is left untouched
    /// so the parked value holds perfectly still.
    fn tick(&mut self) {
        if !self.manual {
            self.value = triangle_wave(self.clock.seconds(), SWEEP_PERIOD_SECS);
        }
    }

    /// Nudge the value by `delta` percentage points and switch to manual mode
    /// (freezing the sweep). The result is clamped to `[0, 100]` so it can never
    /// violate the [`Gauge::percent`] assertion downstream.
    fn nudge(&mut self, delta: f64) {
        self.manual = true;
        self.value = (self.value + delta).clamp(0.0, 100.0);
    }

    /// Resume the auto-sweep. We re-anchor the clock so the wave continues
    /// smoothly from the *current* parked value instead of jumping to wherever
    /// the free-running wave happens to be — avoiding a visible snap on resume.
    fn resume_auto(&mut self) {
        if self.manual {
            self.manual = false;
            self.clock = Clock {
                start: Instant::now() - Duration::from_secs_f64(phase_for_value(self.value)),
            };
        }
    }
}

/// A triangle wave in `[0, 100]` with the given `period` (one full 0 → 100 → 0
/// cycle). Built from elapsed seconds so the sweep is deterministic and
/// frame-rate independent.
///
/// The wave is `t mod period` folded about the half-period: the first half ramps
/// up 0 → 100, the second half ramps back down 100 → 0. Guarded against a
/// non-positive period (returns `0`) so it is panic- and NaN-free.
fn triangle_wave(t: f64, period: f64) -> f64 {
    if period <= 0.0 {
        return 0.0;
    }
    let half = period / 2.0;
    let phase = t.rem_euclid(period);
    let value = if phase < half {
        phase / half * 100.0
    } else {
        (period - phase) / half * 100.0
    };
    value.clamp(0.0, 100.0)
}

/// The inverse of the *rising* half of [`triangle_wave`]: given a value in
/// `[0, 100]`, return the elapsed-second phase on the upward ramp that produces
/// it. Used by [`LoopState::resume_auto`] to continue the sweep smoothly from a
/// parked value (it always resumes on the way *up*, which is fine for a demo).
fn phase_for_value(value: f64) -> f64 {
    let half = SWEEP_PERIOD_SECS / 2.0;
    (value.clamp(0.0, 100.0) / 100.0) * half
}

fn main() -> Result<()> {
    // Keyboard-only lesson, so plain `init` (no mouse capture). The panic hook
    // installed inside `init` still restores the terminal on an unwind.
    let mut terminal = terminal::init()?;

    let theme = Theme::new();
    let mut state = LoopState::new();
    let run_result = run(&mut terminal, &theme, &mut state);

    // Restore on the *normal* path, before returning. The panic path is covered
    // separately by the hook in `init`. We capture the loop result first and
    // restore unconditionally, so a loop error never leaves the terminal wedged.
    terminal::restore()?;
    run_result
}

/// The draw/event loop, factored out so `main` can guarantee `restore()` runs
/// after it regardless of how the loop returns.
///
/// Each iteration advances the swept value (a no-op in manual mode), redraws the
/// whole frame from `state` + `theme`, then waits up to [`TICK`] for input. A
/// poll timeout simply loops and redraws — which animates the sweep and keeps a
/// resize reflected promptly. `poll` gating `read` is what keeps this from
/// busy-spinning.
///
/// Returns `Ok(())` when the user asks to quit (`q`, `Esc`, or `Ctrl-C`), or an
/// error if drawing or reading input fails.
fn run(terminal: &mut terminal::Tui, theme: &Theme, state: &mut LoopState) -> Result<()> {
    loop {
        state.tick();
        terminal.draw(|frame| render(frame, theme, state))?;

        // Block up to TICK for input. A `false` here is a timeout tick: nothing
        // arrived, but we loop and redraw anyway so the sweep animates and a
        // resize is picked up.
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
/// `Up`/`+` and `Down`/`-` nudge the swept value (and pause the auto-sweep); `r`
/// resumes the auto-sweep. Unknown keys are ignored.
fn handle_key(state: &mut LoopState, key: KeyEvent) {
    match key.code {
        KeyCode::Up | KeyCode::Char('+') | KeyCode::Char('=') => state.nudge(NUDGE_STEP),
        KeyCode::Down | KeyCode::Char('-') | KeyCode::Char('_') => state.nudge(-NUDGE_STEP),
        KeyCode::Char('r') => state.resume_auto(),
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

/// Render one frame. Pure function of `state` + `theme`, which is exactly what
/// immediate mode wants — no retained widgets.
///
/// Reuses the canonical outer split from ex03–ex06: a header
/// ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body, and a
/// key-hint footer ([`Constraint::Length`]`(3)`). The body is arranged into the
/// three showcase panels by *nested* layouts (see [`render_body`]).
fn render(frame: &mut Frame, theme: &Theme, state: &LoopState) {
    let area = frame.area();
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    render_header(frame, header_area, theme, state);
    render_body(frame, body_area, theme, state);
    render_footer(frame, footer_area, theme);
}

/// The top title bar: the lesson name in bold accent on a subtle surface band,
/// plus an `AUTO`/`MANUAL` indicator styled with the theme so the header itself
/// demonstrates conditional styling.
fn render_header(frame: &mut Frame, area: Rect, theme: &Theme, state: &LoopState) {
    let block = theme.panel("\u{25c6}", "utils_3_tui \u{00b7} ex07 style_theme");

    let mode_span = if state.manual {
        Span::styled(
            "\u{23f8} MANUAL (sweep paused)",
            Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            "\u{25b6} AUTO sweep",
            Style::default().fg(theme.ok).add_modifier(Modifier::BOLD),
        )
    };

    let line = Line::from(vec![
        Span::styled(
            "styling as a system",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   mode ", theme.label_style()),
        mode_span,
    ]);

    frame.render_widget(Paragraph::new(line).block(block), area);
}

/// Arrange the body into the three showcase panels with *nested* layouts (the
/// ex03 technique), then render each.
///
/// Vertical split into two bands:
/// * **top** (`Length(17)`) — split horizontally into the (taller) Palette panel
///   and the Modifiers panel, side by side. The Palette is taller now because it
///   carries named + indexed swatches *and* three labeled gradient ramps;
/// * **bottom** (`Min(0)`) — the full-width threshold demo (the practical
///   payload), which soaks up the remaining height for its gauge + big readout.
fn render_body(frame: &mut Frame, area: Rect, theme: &Theme, state: &LoopState) {
    let [top, bottom] = Layout::vertical([Constraint::Length(17), Constraint::Min(0)]).areas(area);

    let [palette_area, modifiers_area] =
        Layout::horizontal([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)]).areas(top);

    render_palette(frame, palette_area, theme);
    render_modifiers(frame, modifiers_area, theme);
    render_threshold(frame, bottom, theme, state);
}

/// **Palette panel** — the three [`Color`] families on screen at once, plus three
/// labeled truecolor gradient ramps.
///
/// One row of named-ANSI swatches (each a `REVERSED` block of color plus a dim
/// label), one row of [`Color::Indexed`] swatches from the 256-color cube, then
/// three [`Color::Rgb`] **truecolor** gradient ramps — a hue wheel, a severity
/// gradient, and an accent brightness ramp — each built span-per-column across
/// the panel width. Seeing the RGB ramps render smoothly is the visible proof the
/// terminal is truecolor-capable (and if it isn't, they degrade to coarser banded
/// ramps rather than failing).
fn render_palette(frame: &mut Frame, area: Rect, theme: &Theme) {
    let block = theme.panel(
        "\u{25cf}",
        "Palette \u{00b7} named / indexed / truecolor (Color)",
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [
        named_row,
        indexed_row,
        secondary_row,
        hue_label_row,
        hue_row,
        sev_label_row,
        sev_row,
        bright_label_row,
        bright_row,
    ] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(inner);

    // --- Named ANSI swatches. A REVERSED modifier paints the cell with the fg
    // color as its background, so each name appears on its own color block. ---
    let named = [
        ("Red", Color::Red),
        ("Grn", Color::Green),
        ("Yel", Color::Yellow),
        ("Blu", Color::Blue),
        ("Mag", Color::Magenta),
        ("Cyn", Color::Cyan),
    ];
    let named_spans: Vec<Span> = named
        .iter()
        .flat_map(|(label, color)| {
            [
                Span::styled(
                    format!(" {label} "),
                    Style::default().fg(*color).add_modifier(Modifier::REVERSED),
                ),
                Span::raw(" "),
            ]
        })
        .collect();
    let mut named_line = vec![Span::styled("named   ", theme.label_style())];
    named_line.extend(named_spans);
    frame.render_widget(Paragraph::new(Line::from(named_line)), named_row);

    // --- Indexed (256-color) swatches: a spread across the color cube. ---
    let indexed = [27u8, 39, 51, 82, 154, 220, 208, 196];
    let indexed_spans: Vec<Span> = indexed
        .iter()
        .map(|&n| {
            Span::styled(
                format!(" {n:>3} "),
                Style::default()
                    .fg(Color::Indexed(n))
                    .add_modifier(Modifier::REVERSED),
            )
        })
        .collect();
    let mut indexed_line = vec![Span::styled("indexed ", theme.label_style())];
    indexed_line.extend(indexed_spans);
    frame.render_widget(Paragraph::new(Line::from(indexed_line)), indexed_row);

    // --- Secondary-accent swatches: the five truecolor secondaries the theme
    // exposes (blue/teal/sky/lavender/peach), each a REVERSED block so the whole
    // accent family is visible at once. The label uses the Mocha overlay tone. ---
    let secondary_names = ["blue", "teal", "sky", "lav", "peach"];
    let secondary_spans: Vec<Span> = theme
        .secondary
        .iter()
        .zip(secondary_names)
        .flat_map(|(color, name)| {
            [
                Span::styled(
                    format!(" {name} "),
                    Style::default().fg(*color).add_modifier(Modifier::REVERSED),
                ),
                Span::raw(" "),
            ]
        })
        .collect();
    let mut secondary_line = vec![Span::styled(
        "accents ",
        Style::default()
            .fg(Theme::OVERLAY)
            .add_modifier(Modifier::DIM),
    )];
    secondary_line.extend(secondary_spans);
    frame.render_widget(Paragraph::new(Line::from(secondary_line)), secondary_row);

    // The three ramp labels are tinted with distinct secondary accents (teal /
    // sky / lavender) so each gradient reads as its own labeled showcase.
    let [teal, sky, lavender] = [theme.secondary[1], theme.secondary[2], theme.secondary[3]];

    // --- (a) Truecolor RGB hue-wheel ramp. ---
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "(a) hue wheel \u{00b7} Color::Rgb (truecolor; degrades gracefully):",
            Style::default().fg(teal),
        ))),
        hue_label_row,
    );
    render_ramp(frame, hue_row, hue_to_rgb);

    // --- (b) Severity gradient ramp (continuous, for looks only). ---
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "(b) severity gradient \u{00b7} continuous ok\u{2192}warn\u{2192}crit (gauge uses discrete zones):",
            Style::default().fg(sky),
        ))),
        sev_label_row,
    );
    render_ramp(frame, sev_row, severity_gradient);

    // --- (c) Accent brightness ramp (monochrome value ramp of the mauve accent). ---
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "(c) accent brightness \u{00b7} near-black \u{2192} full mauve:",
            Style::default().fg(lavender),
        ))),
        bright_label_row,
    );
    render_ramp(frame, bright_row, accent_brightness);
}

/// Render one full-width gradient ramp into `area`: one span per column, each a
/// full-block glyph "█" whose fg is the [`Color::Rgb`] produced by `color_at(t)`
/// for `t` in `[0, 1)` swept across the width.
///
/// The single zero-width guard lives here — every ramp goes through this helper,
/// so a one-cell-or-zero-width terminal can never divide by zero or panic. The
/// `color_at` callbacks ([`hue_to_rgb`], [`severity_gradient`], [`accent_brightness`])
/// are each responsible for keeping their channels in `0..=255`.
fn render_ramp<F>(frame: &mut Frame, area: Rect, color_at: F)
where
    F: Fn(f64) -> (u8, u8, u8),
{
    let width = area.width as usize;
    if width > 0 {
        let cells: Vec<Span> = (0..width)
            .map(|i| {
                let t = i as f64 / width as f64;
                let (r, g, b) = color_at(t);
                Span::styled("\u{2588}", Style::default().fg(Color::Rgb(r, g, b)))
            })
            .collect();
        frame.render_widget(Paragraph::new(Line::from(cells)), area);
    }
}

/// Map a hue in `[0, 1)` to an `(r, g, b)` truecolor triple by sweeping a fully
/// saturated, full-brightness HSV color around the wheel. Every channel is
/// produced by [`hue_channel`], which clamps into `0..=255`, so the result is
/// always a valid [`Color::Rgb`] input — no out-of-range casts.
fn hue_to_rgb(hue: f64) -> (u8, u8, u8) {
    // Standard HSV→RGB at S=V=1: each channel is a clipped triangle of the hue,
    // the three offset by a third of the wheel.
    let r = hue_channel(hue);
    let g = hue_channel(hue - 1.0 / 3.0);
    let b = hue_channel(hue - 2.0 / 3.0);
    (r, g, b)
}

/// One HSV channel at full saturation/value for a (possibly offset) hue: a
/// trapezoid that is full-on for a third of the wheel, ramps over a sixth on each
/// side, and is off for the rest. The `* 255.0` result is rounded and clamped
/// into `0..=255` before the `as u8` cast, so it is panic-free and never wraps.
fn hue_channel(hue: f64) -> u8 {
    let h = hue.rem_euclid(1.0) * 6.0;
    let level = if h < 1.0 {
        1.0
    } else if h < 3.0 {
        (2.0 - h).clamp(0.0, 1.0)
    } else if h < 4.0 {
        0.0
    } else if h < 5.0 {
        (h - 4.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    (level * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The OK / WARN / CRIT severity RGB stops (Catppuccin green / yellow / red),
/// used by [`severity_gradient`] as the multi-stop lerp endpoints. Hard-coded as
/// raw triples (rather than read back out of [`Color::Rgb`]) so the gradient math
/// stays simple and total.
const OK_RGB: (u8, u8, u8) = (0xa6, 0xe3, 0xa1);
const WARN_RGB: (u8, u8, u8) = (0xf9, 0xe2, 0xaf);
const CRIT_RGB: (u8, u8, u8) = (0xf3, 0x8b, 0xa8);

/// Map `t` in `[0, 1]` to a **continuous** severity color by a two-segment lerp
/// green → yellow → red ([`OK_RGB`] → [`WARN_RGB`] → [`CRIT_RGB`], with the
/// hand-off at the midpoint). `t` is **clamped to `[0, 1]` first** (so a NaN or
/// out-of-range input is tamed before any arithmetic), and each channel is
/// produced by [`lerp_channel`] which rounds-and-clamps into `0..=255` before the
/// `as u8` cast.
///
/// This is the **continuous** counterpart to [`Theme::severity_color`]'s discrete
/// step. It exists purely for looks — see the module docs and
/// [`Theme::severity_color`] for why the gauge uses the *discrete* zones instead:
/// a continuous wash blurs exactly where a threshold needs to read crisply.
fn severity_gradient(t: f64) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        // First half: OK → WARN, remap the local parameter to [0, 1].
        lerp_rgb(OK_RGB, WARN_RGB, t / 0.5)
    } else {
        // Second half: WARN → CRIT, remap the local parameter to [0, 1].
        lerp_rgb(WARN_RGB, CRIT_RGB, (t - 0.5) / 0.5)
    }
}

/// Scale the primary mauve accent from near-black up to full intensity across
/// `t` in `[0, 1]` — a monochrome **brightness** ramp. `t` is clamped to `[0, 1]`
/// first, and each channel goes through [`lerp_channel`] (round-clamp-cast into
/// `0..=255`), so it is panic-free and never wraps.
fn accent_brightness(t: f64) -> (u8, u8, u8) {
    // Mocha mauve #cba6f7 as the bright end; (0,0,0) as the dark end.
    const MAUVE_RGB: (u8, u8, u8) = (0xcb, 0xa6, 0xf7);
    lerp_rgb((0, 0, 0), MAUVE_RGB, t.clamp(0.0, 1.0))
}

/// Linearly interpolate two RGB triples by `t` (expected pre-clamped to `[0, 1]`
/// by callers). Delegates each channel to [`lerp_channel`] so the `0..=255`
/// invariant is enforced in exactly one place.
fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    (
        lerp_channel(a.0, b.0, t),
        lerp_channel(a.1, b.1, t),
        lerp_channel(a.2, b.2, t),
    )
}

/// Linearly interpolate one 8-bit channel from `a` to `b` by `t`. The result is
/// rounded and clamped into `0..=255` before the `as u8` cast (the same NaN-safe
/// pattern the hue ramp uses), so no input of `t` can produce an out-of-range or
/// wrapping cast.
fn lerp_channel(a: u8, b: u8, t: f64) -> u8 {
    let value = a as f64 + (b as f64 - a as f64) * t;
    value.round().clamp(0.0, 255.0) as u8
}

/// **Modifiers panel** — one labeled sample per [`Modifier`], plus a combined
/// `BOLD | UNDERLINED` sample, so the learner correlates each modifier name with
/// its on-screen effect. Labels are colored with the theme accent so the panel
/// reads as part of the same skin. Italic, blink, and crossed-out are
/// *terminal-dependent* and may render plain on some terminals — that is the
/// terminal, not the code.
fn render_modifiers(frame: &mut Frame, area: Rect, theme: &Theme) {
    let block = theme.panel("\u{25b2}", "Modifiers \u{00b7} text attributes (Modifier)");
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // (name, the modifier(s) to apply) — the sample text is the name itself so
    // the label and the styled effect are one and the same span.
    let samples: [(&str, Modifier); 7] = [
        ("BOLD", Modifier::BOLD),
        ("ITALIC", Modifier::ITALIC),
        ("UNDERLINED", Modifier::UNDERLINED),
        ("DIM", Modifier::DIM),
        ("REVERSED", Modifier::REVERSED),
        ("CROSSED_OUT", Modifier::CROSSED_OUT),
        ("BOLD | UNDERLINED", Modifier::BOLD | Modifier::UNDERLINED),
    ];

    let lines: Vec<Line> = samples
        .iter()
        .map(|(name, modifier)| {
            Line::from(vec![
                Span::styled(format!("{name:<18} "), Style::default().fg(theme.accent)),
                Span::styled(
                    "the quick brown fox",
                    Style::default().fg(theme.text).add_modifier(*modifier),
                ),
            ])
        })
        .collect();

    frame.render_widget(Paragraph::new(lines), inner);
}

/// **Threshold demo panel (the practical payload)** — the swept value shown two
/// ways at once, both colored by [`Theme::severity_style`]: a [`Gauge`] whose
/// fill recolors (using the **discrete** zone colors for crisp threshold
/// semantics), and a big text readout of the value + zone in the matching color.
/// As the value sweeps, both visibly transition green → yellow → red and back.
/// The two threshold values are printed so the transitions are explained.
fn render_threshold(frame: &mut Frame, area: Rect, theme: &Theme, state: &LoopState) {
    let value = state.value;
    let style = theme.severity_style(value);
    let zone = Theme::zone_name(value);

    let block = theme.panel(
        "\u{25c8}",
        &format!(
            "Threshold coloring \u{00b7} WARN={:.0} CRIT={:.0} (discrete severity_style)",
            Theme::WARN,
            Theme::CRIT,
        ),
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [gauge_area, gap, readout_area, explain_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner);

    // (a) The Gauge, recolored by severity. Clamp+round before the `as u16` cast
    // because Gauge::percent asserts percent <= 100 — the clamp guarantees it.
    let percent = value.round().clamp(0.0, 100.0) as u16;
    let gauge = Gauge::default()
        .gauge_style(style)
        .use_unicode(true)
        .percent(percent)
        .label(format!("{percent:>3}%"));
    frame.render_widget(gauge, gauge_area);

    let _ = gap;

    // (b) The big colored readout: value + zone word, both in the severity color.
    let readout = Line::from(vec![
        Span::styled(format!("{value:5.1}%  "), style),
        Span::styled(zone, style),
    ])
    .alignment(Alignment::Center);
    frame.render_widget(Paragraph::new(readout), readout_area);

    // The legend: each zone's name in its own theme color, so the thresholds the
    // sweep crosses are spelled out.
    let explain = Line::from(vec![
        Span::styled("zones: ", theme.label_style()),
        Span::styled(
            format!("OK <{:.0}", Theme::WARN),
            Style::default().fg(theme.ok),
        ),
        Span::styled("  \u{00b7}  ", theme.label_style()),
        Span::styled(
            format!("WARN {:.0}\u{2013}{:.0}", Theme::WARN, Theme::CRIT),
            Style::default().fg(theme.warn),
        ),
        Span::styled("  \u{00b7}  ", theme.label_style()),
        Span::styled(
            format!("CRIT \u{2265}{:.0}", Theme::CRIT),
            Style::default().fg(theme.crit),
        ),
    ])
    .alignment(Alignment::Center);
    frame.render_widget(Paragraph::new(explain), explain_area);
}

/// The bottom bar: key hints rendered as readable "chips" — each key glyph is a
/// bold accent on the theme's subtle [`Theme::surface`] background, followed by
/// its dim label. Static content, but rendered every frame like everything else —
/// immediate mode has no "draw once" concept.
fn render_footer(frame: &mut Frame, area: Rect, theme: &Theme) {
    let block = theme.panel("\u{2328}", "keys");

    // Each entry: (key glyph, what it does). The key gets a chip style, the label
    // a dim style, with a small gap span between hints.
    let hints = [
        ("\u{2191}/+", "up"),
        ("\u{2193}/-", "down (pauses sweep)"),
        ("r", "resume auto"),
        ("q/Esc/^C", "quit"),
    ];

    let chip_style = Style::default()
        .fg(theme.accent)
        .bg(theme.surface)
        .add_modifier(Modifier::BOLD);

    let mut spans: Vec<Span> = Vec::new();
    for (i, (key, label)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  \u{00b7}  ", theme.label_style()));
        }
        spans.push(Span::styled(format!(" {key} "), chip_style));
        spans.push(Span::styled(format!(" {label}"), theme.label_style()));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}
