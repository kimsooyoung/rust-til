//! Reusable styling palette for the capstone, **ported from ex07**.
//!
//! ex07 built a single [`Theme`] value — a centralized [Catppuccin Mocha] palette
//! plus the semantic looks (panel chrome, title/label styles, severity coloring)
//! the whole dashboard keys off — and proved it out with a sweeping threshold
//! demo. The capstone reuses that exact artifact: the [`App`](crate::app::App)
//! holds a `Theme` and every panel pulls its colors from it, so the UI can be
//! re-skinned from one place. The only change from ex07 is that the type and its
//! methods are now `pub` so sibling modules ([`ui`](crate::ui)) can use them.
//!
//! The whole palette is **truecolor** ([`Color::Rgb`]) and degrades gracefully on
//! a non-truecolor terminal: ratatui/crossterm approximate each `Rgb` to the
//! nearest 256-color/ANSI entry, so you still get a coherent (if coarser) skin
//! rather than a failure. The `justfile` recipe exports `TERM=xterm-256color` as
//! a sane floor everywhere.
//!
//! [Catppuccin Mocha]: https://github.com/catppuccin/catppuccin

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding};

/// The reusable styling palette for the whole dashboard — defined **once** and
/// applied everywhere, instead of scattering color/modifier literals across
/// widgets.
///
/// The concrete colors are the [Catppuccin Mocha] scheme, declared as named
/// [`Color::Rgb`] associated constants (see [`Theme::BASE`] … [`Theme::RED`]) so
/// the palette is centralized and self-documenting; [`Theme::new`] just wires
/// those constants into the semantic fields below. Every field is **truecolor**
/// and degrades gracefully on a non-truecolor terminal.
///
/// The threshold colors ([`Theme::ok`] / [`Theme::warn`] / [`Theme::crit`]) double
/// as the output of [`Theme::severity_color`], so the conditional-coloring pattern
/// and the static palette never drift apart.
///
/// [Catppuccin Mocha]: https://github.com/catppuccin/catppuccin
pub struct Theme {
    /// Border color for panel [`Block`]s — the primary accent, so the rounded
    /// frames read as part of a coherent skin.
    pub border: Color,
    /// Foreground for panel titles, paired with [`Modifier::BOLD`] in
    /// [`Theme::title_style`].
    pub title: Color,
    /// Foreground for secondary/label text. Rendered [`Modifier::DIM`] via
    /// [`Theme::label_style`].
    pub label: Color,
    /// The primary accent (mauve) — titles, header emphasis, the accent bars in
    /// panel titles all key off this.
    pub accent: Color,
    /// The darkest **base** background tone — the panel background.
    pub base: Color,
    /// A subtle raised-surface background for the key "chips" in the footer.
    pub surface: Color,
    /// Main body text color, brighter than [`Theme::label`].
    pub text: Color,
    /// The five **secondary accents** (blue, teal, sky, lavender, peach), used to
    /// distinguish chart series and panel accents. Mauve stays the *primary*.
    pub secondary: [Color; 5],
    /// The "all good" color — below the [`Theme::WARN`] threshold.
    pub ok: Color,
    /// The "getting warm" color — at/above [`Theme::WARN`], below [`Theme::CRIT`].
    pub warn: Color,
    /// The "danger" color — at/above [`Theme::CRIT`].
    pub crit: Color,
}

impl Theme {
    // --- Catppuccin Mocha palette, as named truecolor constants. Centralizing
    // the raw RGB here (rather than inline in `new`) is the self-documenting
    // "palette table": one place names every shade. ---

    /// Mocha **base** — the darkest background tone (`#1e1e2e`).
    pub const BASE: Color = Color::Rgb(0x1e, 0x1e, 0x2e);
    /// Mocha **surface0** — a raised surface tone for chips/insets (`#313244`).
    pub const SURFACE: Color = Color::Rgb(0x31, 0x32, 0x44);
    /// Mocha **overlay0** — a mid-gray for low-attention chrome (`#6c7086`).
    pub const OVERLAY: Color = Color::Rgb(0x6c, 0x70, 0x86);
    /// Mocha **text** — the main bright foreground (`#cdd6f4`).
    pub const TEXT: Color = Color::Rgb(0xcd, 0xd6, 0xf4);
    /// Mocha **subtext0** — secondary/label foreground (`#a6adc8`).
    pub const SUBTEXT: Color = Color::Rgb(0xa6, 0xad, 0xc8);
    /// Mocha **mauve** — the primary accent (`#cba6f7`).
    pub const MAUVE: Color = Color::Rgb(0xcb, 0xa6, 0xf7);
    /// Mocha **blue** — a secondary accent (`#89b4fa`).
    pub const BLUE: Color = Color::Rgb(0x89, 0xb4, 0xfa);
    /// Mocha **teal** — a secondary accent (`#94e2d5`).
    pub const TEAL: Color = Color::Rgb(0x94, 0xe2, 0xd5);
    /// Mocha **sky** — a secondary accent (`#89dceb`).
    pub const SKY: Color = Color::Rgb(0x89, 0xdc, 0xeb);
    /// Mocha **lavender** — a secondary accent (`#b4befe`).
    pub const LAVENDER: Color = Color::Rgb(0xb4, 0xbe, 0xfe);
    /// Mocha **peach** — a secondary accent (`#fab387`).
    pub const PEACH: Color = Color::Rgb(0xfa, 0xb3, 0x87);
    /// Mocha **green** — the OK severity color (`#a6e3a1`).
    pub const GREEN: Color = Color::Rgb(0xa6, 0xe3, 0xa1);
    /// Mocha **yellow** — the WARN severity color (`#f9e2af`).
    pub const YELLOW: Color = Color::Rgb(0xf9, 0xe2, 0xaf);
    /// Mocha **red** — the CRIT severity color (`#f38ba8`).
    pub const RED: Color = Color::Rgb(0xf3, 0x8b, 0xa8);

    /// The **warn** threshold, in percent: at/above this the severity color turns
    /// yellow. Documented as a constant so panels can print it and the value is
    /// impossible to get out of sync with the logic that uses it.
    pub const WARN: f64 = 60.0;

    /// The **crit** threshold, in percent: at/above this the severity color turns
    /// red. Must stay `> WARN` for the three-zone mapping to make sense.
    pub const CRIT: f64 = 85.0;

    /// The course's default palette: Catppuccin Mocha, wired from the named
    /// constants above into the semantic roles. The accent is **mauve**; blue,
    /// teal, sky, lavender, and peach are available secondaries. Severity is
    /// green/yellow/red.
    pub fn new() -> Self {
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
    /// the title, the [`Theme::base`] background tone, and horizontal [`Padding`]
    /// so content breathes. This is the single place panel chrome is built, so
    /// every panel frames identically — the whole point of a theme.
    pub fn panel(&self, mark: &str, title: &str) -> Block<'_> {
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

    /// Title text style: the theme title color, bold.
    pub fn title_style(&self) -> Style {
        Style::default().fg(self.title).add_modifier(Modifier::BOLD)
    }

    /// Secondary-label style: the theme label color, dimmed.
    pub fn label_style(&self) -> Style {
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
    /// read unambiguously, so the color flips crisply exactly at `WARN`/`CRIT`. It
    /// is total over all `f64` (NaN, by failing both `>=` comparisons, falls into
    /// the OK arm — a safe default), so callers never need to pre-validate.
    pub fn severity_color(&self, value: f64) -> Color {
        if value >= Self::CRIT {
            self.crit
        } else if value >= Self::WARN {
            self.warn
        } else {
            self.ok
        }
    }

    /// The severity color from [`Theme::severity_color`], wrapped in a bold
    /// [`Style`] ready to drop into a [`Gauge::gauge_style`](ratatui::widgets::Gauge::gauge_style)
    /// or a text [`Span`]. The bold is what makes the recoloring read clearly.
    pub fn severity_style(&self, value: f64) -> Style {
        Style::default()
            .fg(self.severity_color(value))
            .add_modifier(Modifier::BOLD)
    }

    /// The human-readable zone name for a value, matching [`Theme::severity_color`]'s
    /// arms. Shown next to readouts so the color has a word attached.
    pub fn zone_name(value: f64) -> &'static str {
        if value >= Self::CRIT {
            "CRIT"
        } else if value >= Self::WARN {
            "WARN"
        } else {
            "OK"
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new()
    }
}
