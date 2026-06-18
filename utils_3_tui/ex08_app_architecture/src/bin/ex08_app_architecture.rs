//! # ex08 — App architecture: the **toy → real** transition (Elm-style / TEA)
//!
//! Every lesson before this one (ex02–ex07) kept its state in a single
//! loop-local `LoopState` struct and mutated it ad-hoc from inside the event
//! loop — `state.tab = state.tab.next()`, `state.wrap = !state.wrap`,
//! `state.nudge(...)` — scattered across a `handle_key` function. That is fine
//! for a one-screen demo, and each of those lessons said so explicitly: "this is
//! *not* the App / state-vs-render split that **ex08** introduces." This is that
//! lesson. It is the hinge between the toy demos and the **real** robot-monitor
//! dashboard the rest of the course builds: we stop scattering mutable state and
//! adopt one clean, unidirectional architecture that *scales*.
//!
//! ## The shape: a one-way data flow
//!
//! The architecture is the **Elm Architecture** (TEA), the same idea behind
//! `iced`, `Redux`, and many other UIs. Data flows in exactly one direction, and
//! every arrow is a different function with a single job:
//!
//! ```text
//! raw crossterm Event ─▶ event_to_action ─▶ Action ─▶ App::update ─▶ view
//!      (input)            (pure mapping)   (message)  (the ONLY      (read state,
//!                                                      mutation)      build widgets)
//! ```
//!
//! Read it left to right: a raw [`Event`] from crossterm is **translated** into
//! an [`Action`] (a small message describing *what should happen*), that action
//! is **applied** by [`App::update`] (the single place state changes), and then
//! [`view`] **renders** the new state. Nothing skips a step; nothing mutates out
//! of band.
//!
//! ## The four pieces, and why each matters
//!
//! ### 1. [`App`] owns ALL state
//!
//! There are **no free-floating mutable locals in the loop** anymore — not a
//! stray `tab`, not a `counter`, not a `bool`. Everything the program can be is a
//! field of one [`App`] value, *including the quit flag* ([`App::should_quit`]).
//! The loop owns exactly two things: the `App` and the terminal handle. When all
//! state lives in one place, you can serialize it, snapshot it, diff it, and —
//! crucially — *test* it, none of which is possible with state smeared across
//! loop locals.
//!
//! ### 2. [`Action`] — the vocabulary of change
//!
//! [`Action`] is an enum that names **everything that can change the app**:
//! [`Action::Quit`], [`Action::Tick`], [`Action::NextTab`], [`Action::PrevTab`],
//! [`Action::Increment`], [`Action::Decrement`], [`Action::SelectNext`],
//! [`Action::SelectPrev`], and [`Action::Reset`]. This is the lesson's key move:
//! **input handling is decoupled from state mutation**. The keyboard code does
//! not know *how* to increment a counter; it only knows that `Up` on the Counter
//! tab *means* [`Action::Increment`]. Something else (a timer, a network message,
//! a test) could emit the very same action and the app would behave identically.
//! Actions are the app's stable internal API.
//!
//! ### 3. [`App::update`] is the ONLY place state mutates
//!
//! [`App::update(&mut self, action)`](App::update) is a single `match` over the
//! [`Action`] enum, and it is the *sole* `&mut self` method that changes app
//! state. This is the property that makes the architecture pay off:
//!
//! * **Testable** — `update` takes an action and mutates `self`; it touches no
//!   terminal, no clock you can't control, no I/O. So you can construct an `App`,
//!   feed it actions, and assert on the resulting state **without a terminal**.
//!   The `#[cfg(test)] mod tests` at the bottom does exactly that — that is the
//!   headline benefit of this whole architecture, demonstrated in cargo test.
//! * **Manageable growth** — when the monitor grows to dozens of interactions,
//!   they are all *new arms in one match*, not new ad-hoc mutations sprinkled
//!   across an ever-growing `handle_key`. The compiler keeps the match exhaustive.
//!
//! ### 4. [`view`] renders FROM state — as pure as ratatui allows
//!
//! [`view`] reads the `App` and builds widgets. It contains **no business
//! logic**: it never decides *what the state should become*, only *how the
//! current state looks*.
//!
//! There is one honest compromise worth being explicit about. A
//! [`StatefulWidget`](ratatui::widgets::StatefulWidget) — here the [`List`] on
//! the List tab — needs `&mut` access to its [`ListState`] at *render* time,
//! because the widget writes back the scroll offset it computed (this is the ex05
//! lesson). So `view` cannot take `&App`; it takes `&mut App` (equivalently, you
//! could thread just `&mut app.list_state`). That `&mut` is **not** a license to
//! mutate app state in the view — it exists solely to *lend the scroll/selection
//! state to the widget*. The selection *index* still only ever moves through
//! [`Action::SelectNext`] / [`Action::SelectPrev`] in `update`; the view just
//! hands ratatui the state struct so it can do its render-time scroll math. Keep
//! that line bright: `view` reads app state and lends list state — it never
//! decides anything.
//!
//! ## The payoff: a trivial, reusable loop
//!
//! Because the four pieces above carry all the specifics, the main loop becomes
//! **completely generic** — it knows nothing about tabs, counters, or lists:
//!
//! ```text
//! while !app.should_quit {
//!     terminal.draw(|f| view(&mut app, f))?;        // render from state
//!     if let Some(action) = next_action(timeout)? { // event → Action (or Tick on timeout)
//!         app.update(action);                       // the one mutation
//!     }
//! }
//! ```
//!
//! That loop is the same three lines no matter how big the app gets — and it is
//! **exactly the shape the final robot-monitor uses**. Growing the app means
//! adding fields to `App`, variants to `Action`, arms to `update`, and panels to
//! `view`; the loop never changes. A [`Action::Tick`] is emitted whenever the
//! input poll times out, which is how time-based state (here the uptime readout)
//! advances without the loop knowing what "time" means to the app.
//!
//! ## The concrete app (small, but multi-part so the structure shows)
//!
//! Three tabs, so the architecture is visible without being huge:
//!
//! * **Counter** — `Up`/`Down` adjust an `i64` counter (saturating, so it can
//!   never overflow). Shows actions carrying a state change.
//! * **List** — `Up`/`Down` move a [`ListState`] selection (clamped, empty-safe).
//!   Shows the StatefulWidget `&mut`-at-render compromise above.
//! * **About** — static text describing the architecture.
//!
//! The same physical keys do the **contextual** thing per tab — `Up`/`Down` is
//! "counter" on the Counter tab and "list nav" on the List tab — because
//! [`event_to_action`] is allowed to read the current tab when mapping a key to
//! an action. This is the right place for that decision: it is *input
//! interpretation*, not state mutation.
//!
//! ## Keys
//!
//! * `Tab` / `Right` → next tab; `BackTab` / `Left` → previous tab.
//! * `Up` / `Down` → contextual: counter inc/dec on **Counter**, list nav on
//!   **List** (ignored on **About**).
//! * `r` → reset (counter to 0, list selection to the first row).
//! * `q` / `Esc` / `Ctrl-C` → quit (sets [`App::should_quit`]).
//!
//! ## Why there is no logging
//!
//! As in ex01–ex07: no `println!` / `dbg!` / `tracing` while the alternate
//! screen is live. Anything written to stdout lands *on top of* the rendered
//! frame and corrupts it. Everything worth observing — the tab, the counter, the
//! selection, the uptime — is drawn into the UI instead.
//!
//! ## Run with:
//!
//! ```text
//! just -f utils_3_tui/justfile run_ex08
//! cargo run -p ex08_app_architecture
//! ```

use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::Frame;
// crossterm via ratatui's re-export: guarantees the same crossterm version/types ratatui uses.
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Tabs};

use shared::terminal;

/// How long [`event::poll`] waits for input before giving up and emitting a
/// [`Action::Tick`]. ~100 ms is fast enough that the uptime readout ticks along
/// smoothly while [`event::poll`] still gates [`event::read`], so an idle UI
/// never busy-spins the CPU.
const TICK: Duration = Duration::from_millis(100);

/// The tabs of the app, in display order. An enum (rather than a bare `usize`)
/// makes the set fixed and every `match` over it exhaustive: add a tab and the
/// compiler points at every place that must handle it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    /// An `i64` counter adjusted with `Up`/`Down`.
    Counter,
    /// A selectable [`List`] navigated with `Up`/`Down`.
    List,
    /// Static text describing the architecture.
    About,
}

impl Tab {
    /// All tabs in display order. The single ordered source of truth: the [`Tabs`]
    /// bar titles and the next/prev cycling both derive from it, so they can never
    /// disagree.
    const ALL: [Tab; 3] = [Tab::Counter, Tab::List, Tab::About];

    /// The label shown in the tab bar.
    fn label(self) -> &'static str {
        match self {
            Tab::Counter => "Counter",
            Tab::List => "List",
            Tab::About => "About",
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

    /// The previous tab, wrapping around the start back to the end. `+ len - 1`
    /// avoids underflow when stepping back from index 0.
    fn prev(self) -> Self {
        let len = Tab::ALL.len();
        Tab::ALL[(self.index() + len - 1) % len]
    }
}

/// **The vocabulary of change.** Every variant names one thing that can happen to
/// the app; [`App::update`] has exactly one arm per variant. Producing an action
/// (from a key, a timer tick, or a test) is completely separate from *applying*
/// it — that decoupling is the whole point of the architecture. Adding a feature
/// means adding a variant here and an arm in `update`, and the compiler enforces
/// that the match stays exhaustive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    /// Tear down and exit (sets [`App::should_quit`]). Emitted by `q`/`Esc`/`Ctrl-C`.
    Quit,
    /// A time tick, emitted whenever the input poll times out. Drives time-based
    /// state (the uptime readout) *through* `update`, so even "nothing happened"
    /// flows through the one mutation site rather than being read ad-hoc.
    Tick,
    /// Advance to the next tab (wraps).
    NextTab,
    /// Step back to the previous tab (wraps).
    PrevTab,
    /// Raise the counter by one (Counter tab).
    Increment,
    /// Lower the counter by one (Counter tab).
    Decrement,
    /// Move the list selection to the next row (List tab; clamps at the end).
    SelectNext,
    /// Move the list selection to the previous row (List tab; clamps at the top).
    SelectPrev,
    /// Reset transient state: counter to `0`, list selection to the first row.
    Reset,
}

/// **The entire application state, in one place.** No mutable state lives outside
/// this struct — the loop owns only an `App` and the terminal. Because every
/// field is here, the app can be constructed, driven by actions, and inspected in
/// a test with no terminal at all (see the tests module).
struct App {
    /// The currently selected tab. Changed only by [`Action::NextTab`] /
    /// [`Action::PrevTab`].
    tab: Tab,
    /// The Counter tab's value. `i64` with saturating arithmetic in `update`, so
    /// it can never overflow or panic.
    counter: i64,
    /// The labels shown on the List tab. Fixed for the program's life; the
    /// *selection* into it lives in [`Self::list_state`].
    items: Vec<&'static str>,
    /// Persistent selection + scroll offset for the List tab's [`List`]. Owned
    /// here and lent by `&mut` to the stateful widget at render time. The
    /// selection *index* only moves through [`Action::SelectNext`] /
    /// [`Action::SelectPrev`]; the view never changes it.
    list_state: ListState,
    /// Captured once at startup; `start.elapsed()` is the uptime shown in the
    /// header. Advanced (conceptually) by [`Action::Tick`].
    start: Instant,
    /// `true` once the user asks to quit. The loop runs `while !should_quit`, so
    /// the quit *condition* is state like everything else — not a `break` buried
    /// in the event handler.
    should_quit: bool,
}

impl App {
    /// The initial application state: Counter tab, counter at `0`, the List
    /// selection on the first row, and the uptime clock started. Seeding the
    /// selection up front (guarding the — here impossible — empty case) means the
    /// List tab has a highlighted row from the very first frame.
    fn new() -> Self {
        let items = vec![
            "left_arm",
            "right_arm",
            "left_hand",
            "right_hand",
            "torso",
            "head",
            "mobile_base",
            "sensors",
        ];

        let mut list_state = ListState::default();
        if !items.is_empty() {
            list_state.select(Some(0));
        }

        Self {
            tab: Tab::Counter,
            counter: 0,
            items,
            list_state,
            start: Instant::now(),
            should_quit: false,
        }
    }

    /// **The single mutation site.** Apply one [`Action`] to the state. This is
    /// the only `&mut self` method that changes app state, which is exactly what
    /// makes the logic testable in isolation (no terminal, no I/O) and keeps the
    /// growth of the app to "one more match arm" rather than scattered mutations.
    ///
    /// All number/index math here is panic-free: the counter uses
    /// [`i64::saturating_add`] / [`i64::saturating_sub`], and the list navigation
    /// clamps within `items` with an empty-collection guard.
    fn update(&mut self, action: Action) {
        match action {
            Action::Quit => self.should_quit = true,
            // `Tick` advances time-based state. The uptime is derived from
            // `start` at render time, so there is nothing numeric to bump here —
            // but routing the tick *through* update (rather than reading the
            // clock ad-hoc in the loop) is the pattern: every change, including
            // "time passed", goes through this one method.
            Action::Tick => {}
            Action::NextTab => self.tab = self.tab.next(),
            Action::PrevTab => self.tab = self.tab.prev(),
            Action::Increment => self.counter = self.counter.saturating_add(1),
            Action::Decrement => self.counter = self.counter.saturating_sub(1),
            Action::SelectNext => self.select_next(),
            Action::SelectPrev => self.select_prev(),
            Action::Reset => {
                self.counter = 0;
                // Reset the list selection to the first row (or clear it if the
                // list is empty), which also re-homes the scroll offset.
                self.list_state
                    .select((!self.items.is_empty()).then_some(0));
            }
        }
    }

    /// Move the list selection down one row, **clamping at the bottom** (the last
    /// row stays put rather than wrapping). The add is bounded by `len - 1`, so the
    /// index can never reach `len`; an empty list is left with no selection.
    fn select_next(&mut self) {
        let len = self.items.len();
        if len == 0 {
            self.list_state.select(None);
            return;
        }
        let last = len - 1;
        let next = match self.list_state.selected() {
            Some(current) => (current + 1).min(last),
            None => 0,
        };
        self.list_state.select(Some(next));
    }

    /// Move the list selection up one row, **clamping at the top** (row 0 stays
    /// put rather than wrapping). [`usize::saturating_sub`] keeps this panic-free
    /// at index 0; an empty list is left with no selection.
    fn select_prev(&mut self) {
        if self.items.is_empty() {
            self.list_state.select(None);
            return;
        }
        let prev = match self.list_state.selected() {
            Some(current) => current.saturating_sub(1),
            None => 0,
        };
        self.list_state.select(Some(prev));
    }
}

/// **Pure event → action mapping.** Translate a raw crossterm [`Event`] into the
/// [`Action`] it *means*, or `None` for events the app ignores. This is the only
/// place that knows about keys, and it is deliberately a *pure read* of the app
/// (it takes `&App`, never `&mut`): it may consult the current tab so the same
/// physical key does the contextual thing, but it does **not** mutate anything —
/// that is `update`'s job.
///
/// Only [`KeyEventKind::Press`] events are considered (so a key *release* on
/// terminals that report them doesn't double-fire). The contextual mapping:
///
/// * Global: `q`/`Esc`/`Ctrl-C` → [`Action::Quit`]; `Tab`/`Right` →
///   [`Action::NextTab`]; `BackTab`/`Left` → [`Action::PrevTab`]; `r` →
///   [`Action::Reset`].
/// * `Up`/`Down`: on [`Tab::Counter`] → [`Action::Increment`] / [`Action::Decrement`];
///   on [`Tab::List`] → [`Action::SelectPrev`] / [`Action::SelectNext`]; on
///   [`Tab::About`] → ignored (`None`).
fn event_to_action(app: &App, event: Event) -> Option<Action> {
    let Event::Key(key) = event else {
        // Non-key events (resize, focus, paste, …) need no action: the loop
        // redraws every iteration regardless, so a resize is reflected anyway.
        return None;
    };
    if key.kind != KeyEventKind::Press {
        return None;
    }

    // Global keys first — these mean the same thing on every tab.
    if is_quit(key) {
        return Some(Action::Quit);
    }
    match key.code {
        KeyCode::Tab | KeyCode::Right => return Some(Action::NextTab),
        KeyCode::BackTab | KeyCode::Left => return Some(Action::PrevTab),
        KeyCode::Char('r') => return Some(Action::Reset),
        _ => {}
    }

    // Contextual keys: `Up`/`Down` mean different things per tab. `About` has no
    // interactive state, so they map to nothing there.
    match (app.tab, key.code) {
        (Tab::Counter, KeyCode::Up) => Some(Action::Increment),
        (Tab::Counter, KeyCode::Down) => Some(Action::Decrement),
        (Tab::List, KeyCode::Up) => Some(Action::SelectPrev),
        (Tab::List, KeyCode::Down) => Some(Action::SelectNext),
        _ => None,
    }
}

/// Decide whether a key event means "quit": `q`, `Esc`, or `Ctrl-C`. The caller
/// has already gated on [`KeyEventKind::Press`], so we only inspect the code and
/// modifiers here.
fn is_quit(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

fn main() -> Result<()> {
    // Keyboard-only lesson, so plain `init` (no mouse capture). The panic hook
    // installed inside `init` still restores the terminal on an unwind.
    let mut terminal = terminal::init()?;

    let mut app = App::new();
    let run_result = run(&mut terminal, &mut app);

    // Restore on the *normal* path, before returning. The panic path is covered
    // separately by the hook in `init`. We capture the loop result first and
    // restore unconditionally, so a loop error never leaves the terminal wedged.
    terminal::restore()?;
    run_result
}

/// **The trivial, reusable loop.** This is the payoff of the architecture: it
/// knows nothing about tabs, counters, or lists. It only renders from state,
/// turns the next event into an action (or a [`Action::Tick`] on timeout), and
/// hands that action to [`App::update`] — then repeats until [`App::should_quit`].
///
/// Note `view` is called with `&mut app`: stateful widgets ([`List`]) need `&mut`
/// to their [`ListState`] at render time. The `&mut` lends scroll/selection state
/// to the widget; it is not used to mutate app state in the view (see the module
/// docs).
///
/// Returns `Ok(())` when the app sets `should_quit`, or an error if drawing or
/// reading input fails.
fn run(terminal: &mut terminal::Tui, app: &mut App) -> Result<()> {
    while !app.should_quit {
        terminal.draw(|frame| view(app, frame))?;

        if let Some(action) = next_action(app)? {
            app.update(action);
        }
    }
    Ok(())
}

/// Wait up to [`TICK`] for the next input and translate it into an [`Action`].
///
/// A poll **timeout** (no input arrived) yields [`Action::Tick`], which is how
/// time-based state advances and the frame keeps refreshing while idle. A real
/// key event is routed through [`event_to_action`]; events that map to nothing
/// (e.g. an ignored key, a resize) yield `None`, so the loop simply redraws. The
/// `poll` gate is what keeps an idle UI from busy-spinning the CPU.
fn next_action(app: &App) -> Result<Option<Action>> {
    if !event::poll(TICK)? {
        // Timeout: synthesize a tick so time-based state flows through `update`.
        return Ok(Some(Action::Tick));
    }
    Ok(event_to_action(app, event::read()?))
}

/// **Render the whole frame FROM state.** Reads `app` to build widgets and lends
/// `app.list_state` to the stateful [`List`]; it contains no business logic and
/// decides nothing about what the state *should* be.
///
/// It takes `&mut App` only because the [`List`] is a
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget) that needs `&mut` to its
/// [`ListState`] at render time (the ex05 lesson) — see the module docs on this
/// deliberate, narrow compromise.
///
/// Layout reuses the canonical outer split from ex04–ex07: a [`Tabs`] bar on top
/// ([`Constraint::Length`]`(3)`), a [`Constraint::Min`]`(0)` body the selected tab
/// fills, and a key-hint footer ([`Constraint::Length`]`(3)`).
fn view(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    let [tabs_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas(area);

    view_tabs(app, frame, tabs_area);
    view_body(app, frame, body_area);
    view_footer(app, frame, footer_area);
}

/// The top [`Tabs`] bar plus the uptime readout. `Tabs` is a static widget: we
/// build it from the ordered labels and tell it which index is selected via
/// [`Tabs::select`], so *the app state* owns "which tab", not the widget. The
/// header title carries the uptime derived from `app.start` (advanced through
/// [`Action::Tick`]).
fn view_tabs(app: &App, frame: &mut Frame, area: Rect) {
    let uptime = app.start.elapsed().as_secs_f64();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(format!(
            " utils_3_tui \u{00b7} ex08 app_architecture \u{00b7} uptime {uptime:6.1}s "
        ));

    let titles = Tab::ALL.iter().map(|tab| tab.label());
    let tabs = Tabs::new(titles)
        .block(block)
        .select(app.tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
        .divider(Span::raw("\u{2502}"));

    frame.render_widget(tabs, area);
}

/// Dispatch the body to the selected tab's panel. The dispatch is exhaustive over
/// [`Tab`], so adding a tab forces a new arm here.
fn view_body(app: &mut App, frame: &mut Frame, area: Rect) {
    match app.tab {
        Tab::Counter => view_counter(app, frame, area),
        Tab::List => view_list(app, frame, area),
        Tab::About => view_about(frame, area),
    }
}

/// **Counter panel** — render the counter value big and centered, reading
/// `app.counter`. Pure display of state; the value only ever changes via
/// [`Action::Increment`] / [`Action::Decrement`] in `update`.
fn view_counter(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Counter \u{00b7} Up/Down adjust, r resets ");

    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("{}", app.counter),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Up = Increment  \u{00b7}  Down = Decrement  \u{00b7}  r = Reset",
            Style::default().add_modifier(Modifier::DIM),
        )),
    ];

    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .alignment(ratatui::layout::Alignment::Center),
        area,
    );
}

/// **List panel** — a stateful [`List`] of items. This is the one place `view`
/// needs `&mut`: the `List` is a
/// [`StatefulWidget`](ratatui::widgets::StatefulWidget), so its [`ListState`]
/// (selection + scroll offset) is passed by `&mut` to
/// [`Frame::render_stateful_widget`], which writes back the scroll offset at
/// render time. We are *lending* that state to the widget — the selection index
/// itself is only ever moved by [`Action::SelectNext`] / [`Action::SelectPrev`]
/// in `update`, never here.
fn view_list(app: &mut App, frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" List \u{00b7} Up/Down move selection, r resets ");

    let items: Vec<ListItem> = app
        .items
        .iter()
        .map(|name| ListItem::new(Line::from(*name)))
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

    // The `&mut app.list_state` is what makes this stateful — and it is the *only*
    // reason `view` takes `&mut App`. We are lending the selection/scroll state to
    // the widget for its render-time math, not deciding anything.
    frame.render_stateful_widget(list, area, &mut app.list_state);
}

/// **About panel** — static text describing the architecture. No app state to
/// read beyond the constant prose, so it takes neither `&App` nor `&mut App`.
fn view_about(frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" About \u{00b7} the Elm-style architecture ");

    let lines = vec![
        Line::from(Span::styled(
            "Event \u{2192} Action \u{2192} App::update \u{2192} view",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("\u{00b7} App owns ALL state (including should_quit)."),
        Line::from("\u{00b7} Action enum names everything that can change."),
        Line::from(
            "\u{00b7} App::update is the ONLY place state mutates \u{2014} so it is testable.",
        ),
        Line::from("\u{00b7} view renders FROM state; it decides nothing."),
        Line::from(
            "\u{00b7} The loop is trivial and reusable \u{2014} the final monitor uses this shape.",
        ),
    ];

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The bottom bar: key hints. The contextual `Up`/`Down` hint matches whatever
/// the keys do on the current tab, so the footer never lies about what a key does
/// right now. Static for a given tab, but rendered every frame like everything
/// else — immediate mode has no "draw once" concept.
fn view_footer(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::ALL);

    let contextual = match app.tab {
        Tab::Counter => "\u{2191}/\u{2193} counter \u{00b1}1",
        Tab::List => "\u{2191}/\u{2193} move selection",
        Tab::About => "\u{2191}/\u{2193} (n/a here)",
    };

    let line = Line::from(Span::styled(
        format!(
            "Tab/\u{2192} next  \u{00b7}  BackTab/\u{2190} prev  \u{00b7}  {contextual}  \u{00b7}  \
             r reset  \u{00b7}  q/Esc/Ctrl-C quit"
        ),
        Style::default().add_modifier(Modifier::DIM),
    ));

    frame.render_widget(Paragraph::new(line).block(block), area);
}

#[cfg(test)]
mod tests {
    //! These tests are the headline benefit of the architecture: because
    //! [`App::update`] is the single, terminal-free mutation site, we can drive
    //! the app entirely through [`Action`]s and assert on the resulting state —
    //! no terminal, no event loop, no I/O. This is impossible when state is
    //! scattered across loop locals.

    use super::*;

    #[test]
    fn increment_and_decrement_move_the_counter() {
        let mut app = App::new();
        assert_eq!(app.counter, 0);

        app.update(Action::Increment);
        app.update(Action::Increment);
        assert_eq!(app.counter, 2);

        app.update(Action::Decrement);
        assert_eq!(app.counter, 1);
    }

    #[test]
    fn counter_is_saturating_not_panicking() {
        let mut app = App::new();
        app.counter = i64::MAX;
        app.update(Action::Increment);
        assert_eq!(
            app.counter,
            i64::MAX,
            "increment must saturate, not overflow"
        );

        app.counter = i64::MIN;
        app.update(Action::Decrement);
        assert_eq!(
            app.counter,
            i64::MIN,
            "decrement must saturate, not overflow"
        );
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
        assert_eq!(app.tab, Tab::Counter);

        app.update(Action::NextTab);
        assert_eq!(app.tab, Tab::List);
        app.update(Action::NextTab);
        assert_eq!(app.tab, Tab::About);
        // Wrap around the end back to the start.
        app.update(Action::NextTab);
        assert_eq!(app.tab, Tab::Counter);
    }

    #[test]
    fn prev_tab_wraps_backwards_from_the_first_tab() {
        let mut app = App::new();
        assert_eq!(app.tab, Tab::Counter);

        // Stepping back from the first tab wraps to the last.
        app.update(Action::PrevTab);
        assert_eq!(app.tab, Tab::About);
    }

    #[test]
    fn list_selection_clamps_at_both_ends() {
        let mut app = App::new();
        let last = app.items.len() - 1;

        // Walk past the top: stays clamped at row 0.
        app.update(Action::SelectPrev);
        assert_eq!(app.list_state.selected(), Some(0));

        // Walk well past the bottom: stays clamped at the last row.
        for _ in 0..app.items.len() + 5 {
            app.update(Action::SelectNext);
        }
        assert_eq!(app.list_state.selected(), Some(last));
    }

    #[test]
    fn reset_clears_counter_and_rehomes_selection() {
        let mut app = App::new();
        app.update(Action::Increment);
        app.update(Action::SelectNext);
        app.update(Action::SelectNext);
        assert_ne!(app.counter, 0);
        assert_ne!(app.list_state.selected(), Some(0));

        app.update(Action::Reset);
        assert_eq!(app.counter, 0);
        assert_eq!(app.list_state.selected(), Some(0));
    }

    #[test]
    fn tick_does_not_disturb_state() {
        let mut app = App::new();
        app.update(Action::Increment);
        app.update(Action::SelectNext);
        let counter_before = app.counter;
        let selection_before = app.list_state.selected();
        let tab_before = app.tab;

        app.update(Action::Tick);

        assert_eq!(app.counter, counter_before);
        assert_eq!(app.list_state.selected(), selection_before);
        assert_eq!(app.tab, tab_before);
        assert!(!app.should_quit);
    }

    #[test]
    fn event_to_action_is_contextual_per_tab() {
        let mut app = App::new();

        // On the Counter tab, Up means Increment.
        let up = Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(event_to_action(&app, up.clone()), Some(Action::Increment));

        // On the List tab, the very same key means SelectPrev.
        app.tab = Tab::List;
        assert_eq!(event_to_action(&app, up.clone()), Some(Action::SelectPrev));

        // On the About tab, Up maps to nothing.
        app.tab = Tab::About;
        assert_eq!(event_to_action(&app, up), None);
    }

    #[test]
    fn event_to_action_ignores_key_release() {
        let app = App::new();
        let mut release = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(
            event_to_action(&app, Event::Key(release)),
            None,
            "only Press events should map to actions"
        );
    }
}
