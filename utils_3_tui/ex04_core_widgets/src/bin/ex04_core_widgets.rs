//! # ex04 — Core widgets: building `Block`, `Paragraph`, `Tabs`, and a plain `List`
//!
//! Lesson three made the **layout solver** the subject — turning one `Rect`
//! into many. This lesson fills those rects with the four *static* (non-stateful)
//! widgets you reach for first when building any screen, and shows how each one
//! is **constructed** via its builder API. There is no new loop or layout
//! machinery here (we reuse ex03's header/body/footer split and its safety
//! shape); the payload is watching each widget's builder options change the
//! rendered output.
//!
//! "Static" here means the widget carries *all* of its own draw state — you hand
//! it everything it needs and call [`Frame::render_widget`]. That is the opposite
//! of a *stateful* widget, which keeps separate scroll/selection state across
//! frames and is rendered with `render_stateful_widget`. We deliberately stay on
//! the static side of that line; see the scoping notes below.
//!
//! The screen is a small tabbed showcase: a [`Tabs`] bar selects which widget
//! gets the spotlight in the body, and each tab is its own mini-demo.
//!
//! ## [`Block`] — the frame around almost everything
//!
//! A [`Block`] is the border-plus-title chrome you wrap other widgets in. Its
//! builder parts, all shown on the **Block** tab:
//!
//! * [`Block::borders`] with [`Borders`] — which edges get a line
//!   (`Borders::ALL`, `Borders::NONE`, or a bitflag combo like
//!   `Borders::TOP | Borders::BOTTOM`).
//! * [`Block::border_type`] with [`BorderType`] — the *glyphs* used to draw the
//!   line: [`BorderType::Plain`], [`BorderType::Rounded`], [`BorderType::Double`],
//!   [`BorderType::Thick`]. The Block tab puts these side by side so the visual
//!   difference is obvious.
//! * **Titles** — [`Block::title`] plus alignment helpers
//!   ([`Block::title_alignment`]) and a separate [`Block::title_bottom`] for a
//!   second title on the bottom edge. The grid shows a top+bottom titled block.
//! * [`Block::padding`] with [`Padding`] — inner breathing room between the
//!   border and the content. One cell of the grid shows a padded block so you can
//!   see the content pushed inward.
//!
//! ## [`Paragraph`] — wrapped, aligned, styled text
//!
//! A [`Paragraph`] renders text built from [`Line`]s (each a sequence of
//! [`Span`]s). The **Paragraph** tab demonstrates its three most-used options,
//! two of them as live toggles:
//!
//! * **Content** — `Vec<Line>`, where a `Line` is `Vec<Span>` and each `Span`
//!   can carry its own [`Style`]. We use this minimally — one bold span, one
//!   colored span — purely to show a `Paragraph` *can* hold styled runs.
//! * [`Paragraph::wrap`] with [`Wrap`] `{ trim }` — toggled with `w`. With wrap
//!   on, lines too wide for the panel reflow onto the next row; with it off, they
//!   are clipped at the edge. Watch a long line reflow as you toggle.
//! * [`Paragraph::alignment`] with [`Alignment`] — cycled with `a` through
//!   Left → Center → Right. Watch the block re-align.
//!
//! The current wrap/alignment state is printed in the panel title so each
//! toggle's effect is labeled.
//!
//! ## [`Tabs`] — the selectable tab bar
//!
//! [`Tabs`] is itself a static widget: you give it the list of titles and tell it
//! which index is selected; it has no internal "current tab" state of its own.
//!
//! * [`Tabs::new`] takes the titles (here, the [`Tab`] enum's labels).
//! * [`Tabs::select`] sets the highlighted index — we pass our own state's index,
//!   so *we* own "which tab," not the widget.
//! * [`Tabs::highlight_style`] styles the selected title;
//!   [`Tabs::divider`] sets the glyph drawn between titles.
//!
//! ## [`List`] — here, a PLAIN display list
//!
//! [`List`] turns a sequence of [`ListItem`]s into stacked rows inside a block.
//! On the **List** tab we render it *purely as static display*: a fixed set of
//! items in a titled frame, with **no selection and no scrolling**.
//!
//! ## Scoping — what this lesson deliberately leaves out
//!
//! * **Interactive selection and scrolling are ex05.** That is why the `List`
//!   here has no `ListState`: highlighting a row, moving the selection with the
//!   arrow keys, and scrolling a long list all belong to the stateful-widget
//!   lesson. Here, `List` is a static display only.
//! * **Systematic styling, theming, and color are ex07.** We touch [`Style`],
//!   [`Span`], and [`Color`] only enough to prove a `Paragraph` can hold styled
//!   content and that `Tabs` can highlight a selection. There is no palette or
//!   theme system here — that is built later.
//!
//! ## State and structure
//!
//! State is a tiny loop-local struct: the selected [`Tab`] (an enum with a fixed
//! order, so matching on it stays exhaustive), a `wrap` bool, and an [`Align`]
//! enum for the paragraph. This is *not* the App/state-vs-render split that ex08
//! introduces — just enough scratch space so `render` stays a pure function of
//! it.
//!
//! ## Why there is no logging
//!
//! As in ex01–ex03: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live. Anything written to stdout lands *on top of* the rendered
//! frame and corrupts it. Everything we want to observe — the selected tab, the
//! wrap/alignment state — is drawn into the UI instead.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex04
//! cargo run -p ex04_core_widgets
//! ```
//!
//! Keys: `Tab` / `Right` move to the next tab, `BackTab` / `Left` to the
//! previous one. On the **Paragraph** tab, `w` toggles wrapping and `a` cycles
//! the alignment (both are ignored on the other tabs). Press `q`, `Esc`, or
//! `Ctrl-C` to quit.

use std::time::Duration;

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, List, ListItem, Padding, Paragraph, Tabs, Wrap,
};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and letting the
/// loop redraw. This lesson is event-driven (nothing animates on its own), so a
/// modest timeout keeps the UI responsive to resizes without busy-spinning.
const TICK: Duration = Duration::from_millis(100);

/// The tabs of the showcase, in display order. An enum (rather than a bare
/// `usize`) makes the set fixed and the `match`es over it exhaustive: add a tab
/// and the compiler points at every place that must handle it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    /// Showcases [`Block`] border types, titles, and padding.
    Block,
    /// Showcases [`Paragraph`] content, wrapping, and alignment.
    Paragraph,
    /// Showcases a plain (non-stateful) [`List`].
    List,
}

impl Tab {
    /// All tabs in display order. Used both to build the [`Tabs`] bar titles and
    /// to cycle the selection; keeping one ordered source of truth means the bar
    /// and the navigation can never disagree.
    const ALL: [Tab; 3] = [Tab::Block, Tab::Paragraph, Tab::List];

    /// The label shown in the tab bar.
    fn label(self) -> &'static str {
        match self {
            Tab::Block => "Block",
            Tab::Paragraph => "Paragraph",
            Tab::List => "List",
        }
    }

    /// This tab's index into [`Tab::ALL`], which is what [`Tabs::select`] wants.
    /// Falls back to `0` if somehow not found, keeping this panic-free.
    fn index(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    /// The next tab, wrapping around the end back to the start.
    fn next(self) -> Self {
        let len = Tab::ALL.len();
        Tab::ALL[(self.index() + 1) % len]
    }

    /// The previous tab, wrapping around the start back to the end.
    fn prev(self) -> Self {
        let len = Tab::ALL.len();
        // `+ len - 1` avoids underflow when stepping back from index 0.
        Tab::ALL[(self.index() + len - 1) % len]
    }
}

/// The text alignment of the Paragraph tab's demo text, cycled with `a`. A small
/// enum keeps the cycle order explicit and the mapping to [`Alignment`] in one
/// place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    /// The ratatui [`Alignment`] this corresponds to.
    fn to_ratatui(self) -> Alignment {
        match self {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
        }
    }

    /// Human-readable name for the panel title readout.
    fn label(self) -> &'static str {
        match self {
            Align::Left => "Left",
            Align::Center => "Center",
            Align::Right => "Right",
        }
    }

    /// The next alignment in the Left → Center → Right → Left cycle.
    fn cycled(self) -> Self {
        match self {
            Align::Left => Align::Center,
            Align::Center => Align::Right,
            Align::Right => Align::Left,
        }
    }
}

/// The loop-local state this lesson tracks: which tab is selected, and the two
/// Paragraph-tab toggles. Intentionally tiny — this is *not* the App/render
/// split that ex08 introduces, just enough shared scratch space so `render`
/// stays a pure function of it.
struct LoopState {
    /// The currently selected showcase tab.
    tab: Tab,
    /// Whether the Paragraph tab wraps its text ([`Paragraph::wrap`] on) or lets
    /// long lines clip at the panel edge. Toggled with `w`.
    wrap: bool,
    /// The Paragraph tab's text alignment. Cycled with `a`.
    align: Align,
}

impl LoopState {
    /// Start on the Block tab with wrapping on and left alignment — the most
    /// neutral defaults from which each toggle's effect is easy to see.
    fn new() -> Self {
        Self {
            tab: Tab::Block,
            wrap: true,
            align: Align::Left,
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
/// Each iteration redraws the whole frame from `state`, then waits up to
/// [`TICK`] for input. `Tab`/`Right` and `BackTab`/`Left` move between tabs; `w`
/// and `a` act on the Paragraph tab; a poll timeout simply loops and redraws
/// (which is what keeps a resize reflected promptly).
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

/// Apply a (already press-gated, non-quit) key to the state.
///
/// `Tab`/`Right` advance the selected tab, `BackTab`/`Left` step back. `w` and
/// `a` only do anything on the Paragraph tab — on the other tabs they are
/// ignored, so the toggles can't silently mutate hidden state the learner can't
/// see. Unknown keys are ignored.
fn handle_key(state: &mut LoopState, key: KeyEvent) {
    match key.code {
        KeyCode::Tab | KeyCode::Right => state.tab = state.tab.next(),
        KeyCode::BackTab | KeyCode::Left => state.tab = state.tab.prev(),
        KeyCode::Char('w') if state.tab == Tab::Paragraph => state.wrap = !state.wrap,
        KeyCode::Char('a') if state.tab == Tab::Paragraph => state.align = state.align.cycled(),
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
/// Reuses ex03's outer split: a [`Tabs`] bar on top
/// ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body that the
/// selected tab fills, and a key-hint footer ([`Constraint::Length`]`(3)`).
fn render(frame: &mut Frame, state: &LoopState) {
    let area = frame.area();
    let [tabs_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    render_tabs(frame, tabs_area, state);
    render_body(frame, body_area, state);
    render_footer(frame, footer_area, state);
}

/// The top [`Tabs`] bar. The widget is static: we build it from the ordered tab
/// labels and tell it which index is selected via [`Tabs::select`], so *our*
/// state owns "which tab," not the widget. `highlight_style` makes the selected
/// title stand out and `divider` sets the glyph between titles.
fn render_tabs(frame: &mut Frame, area: Rect, state: &LoopState) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" utils_3_tui \u{00b7} ex04 core_widgets ");

    let titles = Tab::ALL.iter().map(|tab| tab.label());

    let tabs = Tabs::new(titles)
        .block(block)
        .select(state.tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
        .divider(Span::raw("\u{2502}"));

    frame.render_widget(tabs, area);
}

/// Dispatch the body to the selected tab's showcase.
fn render_body(frame: &mut Frame, area: Rect, state: &LoopState) {
    match state.tab {
        Tab::Block => render_block_showcase(frame, area),
        Tab::Paragraph => render_paragraph_showcase(frame, area, state),
        Tab::List => render_list_showcase(frame, area),
    }
}

/// **Block tab**: a 2×3 grid of [`Block`] variants, each labeled with the
/// feature it demonstrates, so the learner can see the border glyphs and the
/// padding/title options side by side.
///
/// The grid is built with the *nested layout* technique from ex03: split the
/// body into two rows, then each row into three columns. Each resulting cell
/// gets one block variant.
fn render_block_showcase(frame: &mut Frame, area: Rect) {
    let [top_row, bottom_row] =
        Layout::vertical([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)]).areas(area);
    let thirds = [
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
        Constraint::Ratio(1, 3),
    ];
    let [tl, tm, tr]: [Rect; 3] = Layout::horizontal(thirds).areas(top_row);
    let [bl, bm, br]: [Rect; 3] = Layout::horizontal(thirds).areas(bottom_row);

    // Top row: three of the border *types* — Plain, Rounded, Double. The fourth
    // (Thick) leads the bottom row, which also holds the borderless and
    // title/padding demos, filling the 2×3 grid.
    render_demo_block(
        frame,
        tl,
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Plain)
            .title(" BorderType::Plain "),
        "the default square corners",
    );
    render_demo_block(
        frame,
        tm,
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(" BorderType::Rounded "),
        "softened corners",
    );
    render_demo_block(
        frame,
        tr,
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Double)
            .title(" BorderType::Double "),
        "double-line border",
    );

    // Bottom row: the Thick glyphs, a borderless block, and the title/padding
    // features.
    render_demo_block(
        frame,
        bl,
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Thick)
            .title(" BorderType::Thick "),
        "heavy-line border",
    );
    render_demo_block(
        frame,
        bm,
        Block::default().borders(Borders::NONE),
        "Borders::NONE (no frame)",
    );
    render_demo_block(
        frame,
        br,
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Line::from(" top title ").alignment(Alignment::Left))
            .title_bottom(Line::from(" bottom title ").alignment(Alignment::Right))
            .padding(Padding::uniform(1)),
        "top+bottom titles + Padding::uniform(1)",
    );
}

/// Render one demo cell for the Block tab: the given pre-built [`Block`] wrapping
/// a one-line caption that names what the block demonstrates. The caption sits
/// *inside* the block, so a padded block visibly pushes it inward.
fn render_demo_block(frame: &mut Frame, area: Rect, block: Block, caption: &str) {
    let text = Paragraph::new(Line::from(Span::styled(
        caption,
        Style::default().add_modifier(Modifier::DIM),
    )))
    .block(block)
    .wrap(Wrap { trim: true });
    frame.render_widget(text, area);
}

/// **Paragraph tab**: one [`Paragraph`] built from several [`Line`]s, with `w`
/// toggling [`Wrap`] and `a` cycling [`Alignment`]. The panel title prints the
/// current wrap/alignment state so each toggle is labeled, and the demo text is
/// deliberately long so wrapping is visible inside the panel.
fn render_paragraph_showcase(frame: &mut Frame, area: Rect, state: &LoopState) {
    let title = format!(
        " Paragraph \u{00b7} wrap: {} \u{00b7} align: {} ",
        if state.wrap { "on" } else { "off" },
        state.align.label()
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(title)
        .padding(Padding::horizontal(1));

    // Content: a few `Line`s, two of them carrying minimal styled `Span`s (one
    // bold, one colored) to show a `Paragraph` can hold styled runs. Styling is
    // kept intentionally sparse — systematic theming is ex07.
    let lines = vec![
        Line::from(vec![
            Span::raw("A "),
            Span::styled("Paragraph", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" is text built from "),
            Span::styled("Line", Style::default().fg(Color::Cyan)),
            Span::raw("s, each a sequence of Spans."),
        ]),
        Line::from(
            "This sentence is intentionally long so that, with wrapping enabled, \
             it reflows onto several rows inside the panel instead of being clipped \
             at the right border the moment it runs out of room.",
        ),
        Line::from(""),
        Line::from(vec![
            Span::styled("w", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" toggles wrap (watch the long line reflow); "),
            Span::styled("a", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" cycles alignment Left \u{2192} Center \u{2192} Right."),
        ]),
    ];

    let mut paragraph = Paragraph::new(lines)
        .block(block)
        .alignment(state.align.to_ratatui());

    // `Wrap { trim: true }` reflows long lines and trims leading whitespace on
    // wrapped rows. With wrap off, lines clip at the panel edge — toggle `w` to
    // watch the long sentence above switch between the two behaviours.
    if state.wrap {
        paragraph = paragraph.wrap(Wrap { trim: true });
    }

    frame.render_widget(paragraph, area);
}

/// **List tab**: a PLAIN [`List`] of items inside a titled [`Block`]. No
/// selection, no scrolling, no [`ListState`](ratatui::widgets::ListState) — that
/// interactivity is ex05. This shows only the static construction: items from
/// [`ListItem`]s, framed by a block.
fn render_list_showcase(frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .title(" List (plain \u{2014} no selection/scroll, that is ex05) ");

    // A fixed set of items; each `ListItem` is built from a `Line`. Nothing here
    // tracks a "current" row — the list is pure display.
    let labels = [
        "joint_0   shoulder_pan",
        "joint_1   shoulder_lift",
        "joint_2   elbow",
        "joint_3   wrist_1",
        "joint_4   wrist_2",
        "joint_5   wrist_3",
        "gripper   parallel_jaw",
        "base      mobile_platform",
        "tool      force_torque",
    ];
    let items: Vec<ListItem> = labels
        .iter()
        .map(|label| ListItem::new(Line::from(*label)))
        .collect();

    frame.render_widget(List::new(items).block(block), area);
}

/// The bottom bar: key hints. Static content, but rendered every frame like
/// everything else — immediate mode has no "draw once" concept. The Paragraph
/// toggles are shown only while that tab is active, so the hints match what the
/// keys actually do right now.
fn render_footer(frame: &mut Frame, area: Rect, state: &LoopState) {
    let block = Block::default().borders(Borders::ALL);

    let hints = if state.tab == Tab::Paragraph {
        "Tab/\u{2192} next  \u{00b7}  BackTab/\u{2190} prev  \u{00b7}  \
         w wrap  \u{00b7}  a align  \u{00b7}  q/Esc/Ctrl-C quit"
    } else {
        "Tab/\u{2192} next  \u{00b7}  BackTab/\u{2190} prev  \u{00b7}  \
         q/Esc/Ctrl-C quit"
    };

    let line = Line::from(Span::styled(
        hints,
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}
