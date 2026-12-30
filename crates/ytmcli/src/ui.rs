//! Draws the player: a cassette deck from the eighties with a list below it.

mod cassette;
mod cover;
mod deck;
mod dialogs;
mod dots;
mod karaoke;
mod languages;
mod machines;
mod mosaic;
mod opening;
pub mod pixels;
mod playlists;
mod themes;

use crate::{
    app::{Action, App, List, Overlay, Tab, Target, TargetKind, Update},
    language::say,
    theme::{Theme, mix},
    web,
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use ytmcli_protocol::{Session, Track};

const SPINNER: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];
/// From silent to loud.
const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const AUTHOR: &str = "Arcphysx";
/// Between the letters of the logo.
const LETTER_GAP: u16 = 2;
/// Y T M C L I
const SMALL_LETTERS: [[&str; 3]; 6] = [
    ["█ █", "▀█▀", " ▀ "],
    ["▀█▀", " █ ", " ▀ "],
    ["█▄ ▄█", "█ ▀ █", "▀   ▀"],
    ["█▀▀", "█  ", "▀▀▀"],
    ["█  ", "█  ", "▀▀▀"],
    ["█", "█", "▀"],
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let theme = &*app.theme.clone();
    app.targets.clear();
    app.pictures.clear();
    app.shows_machine = false;
    let mut canvas = Canvas { buffer: frame.buffer_mut(), theme, app, landing: None };
    canvas.fill(area, theme.background);
    if area.width < 40 || area.height < 12 {
        canvas.text(area.x, area.y, area.width, say::lists::too_small(), canvas.style(theme.text));
        return;
    }
    let opening = canvas.app.opening_progress();
    if let Some((time, 0.0)) = opening {
        return canvas.opening(area, time, 0.0);
    }
    canvas.header(Rect { height: 1, ..area });
    let deck_height = canvas.deck(Rect { y: area.y + 1, height: area.height - 1, ..area });
    let list_top = area.y + 1 + deck_height;
    let list = Rect { y: list_top, height: area.bottom() - list_top - 1, ..area };
    // The deck stays in sight, because it shows most of a theme.
    let is_choosing = canvas.app.is_choosing();
    match canvas.app.overlay {
        Some(Overlay::Themes) => canvas.theme_list(list),
        Some(Overlay::Languages) => canvas.language_list(list),
        _ => canvas.list_panel(list),
    }
    canvas.footer(Rect { y: area.bottom() - 1, height: 1, ..area });
    if let Some(overlay) = canvas.app.overlay.filter(|_| !is_choosing) {
        canvas.overlay(area, overlay);
    }
    if let Some((time, gone)) = opening {
        canvas.opening(area, time, gone);
    }
}

fn small_logo_width() -> u16 {
    SMALL_LETTERS.iter().map(|rows| rows[0].width() as u16 + LETTER_GAP).sum::<u16>() - LETTER_GAP
}

struct Canvas<'a> {
    buffer: &'a mut Buffer,
    theme: &'a Theme,
    app: &'a mut App,
    /// Where the logo of the opening flies to.
    landing: Option<(u16, u16)>,
}

/// Something in the header.
struct Item {
    /// The key that does the same.
    key: &'static str,
    label: String,
    look: Look,
    action: Option<Action>,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Tab,
    ActiveTab,
    Button,
    Lamp(Color),
    Gold,
}

impl Item {
    fn width(&self) -> u16 {
        let gap = u16::from(!self.key.is_empty() && !self.label.is_empty());
        (self.key.width() + self.label.width()) as u16 + gap + 2
    }
}

impl Canvas<'_> {
    // ---- Basics ----

    fn style(&self, color: Color) -> Style {
        Style::new().fg(color)
    }

    fn fill(&mut self, area: Rect, color: Color) {
        self.buffer.set_style(area, Style::new().bg(color));
    }

    /// Writes one line and returns the column after it.
    fn text<'t>(&mut self, x: u16, y: u16, width: u16, text: impl Into<Line<'t>>, style: Style) -> u16 {
        let line = text.into().style(style);
        self.buffer.set_line(x, y, &line, width).0
    }

    fn centered(&mut self, area: Rect, y: u16, text: &str, style: Style) {
        let text = cut_end(text, area.width);
        self.text(area.x + (area.width - text.width() as u16) / 2, y, area.width, text, style);
    }

    fn is_hovered(&self, area: Rect) -> bool {
        self.app.mouse.is_some_and(|mouse| area.contains(mouse))
    }

    fn target(&mut self, area: Rect, kind: TargetKind) {
        self.app.targets.push(Target { area, kind });
    }

    fn panel(&mut self, area: Rect, title: Line) -> Rect {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(self.style(self.theme.line))
            .style(Style::new().bg(self.theme.panel))
            .title(title);
        let inner = block.inner(area);
        block.render(area, self.buffer);
        inner
    }

    /// A small flat button with its key. Returns the column after it.
    fn button(&mut self, x: u16, y: u16, key: &str, label: &str, action: Action) -> u16 {
        let theme = self.theme;
        let gap = if key.is_empty() { "" } else { " " };
        let area = Rect { x, y, width: (key.width() + gap.len() + label.width()) as u16 + 2, height: 1 };
        let face = match (self.app.motion.is_pressed(action), self.is_hovered(area)) {
            (true, _) => theme.key_shadow,
            (_, true) => theme.key_hover,
            _ => theme.key,
        };
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(key.to_owned(), mix(theme.accent, theme.ink, 0.35)),
            Span::styled(format!("{gap}{label} "), theme.ink),
        ]);
        self.text(x, y, area.width, line, Style::new().bg(face).bold());
        self.target(area, TargetKind::Button(action));
        area.right()
    }

    /// Names the author. A click leads to the project's page.
    fn credit(&mut self, x: u16, y: u16, words: &str, style: Style) -> u16 {
        let area = Rect { x, y, width: (words.width() + AUTHOR.width()) as u16, height: 1 };
        let style = if self.is_hovered(area) { self.style(self.theme.accent).bold() } else { style };
        self.target(area, TargetKind::Button(Action::ShowPage(web::PROJECT)));
        self.text(x, y, area.width, Line::from(vec![Span::raw(words), Span::raw(AUTHOR).underlined()]), style)
    }

    fn spinner(&self) -> &'static str {
        SPINNER[(self.app.time() * 12.0) as usize % SPINNER.len()]
    }

    // ---- Header ----

    fn header(&mut self, area: Rect) {
        const DETAIL: usize = 6;
        let left = area.x + 12;
        let width = area.right() - 1 - left;
        // Words that don't fit are dropped, the least important ones first.
        let size = |items: &[Item]| items.iter().map(|item| item.width() + 1).sum::<u16>();
        let (tabs, status) = (0..DETAIL)
            .map(|dropped| (self.tabs(dropped), self.status(dropped)))
            .find(|(tabs, status)| size(tabs) + size(status) <= width)
            .unwrap_or_else(|| (self.tabs(DETAIL), Vec::new()));
        self.logo(area.x + 1, area.y);
        self.items(left, area.y, &tabs);
        self.items((area.right() - 1).saturating_sub(size(&status).saturating_sub(1)), area.y, &status);
    }

    /// The name jumps a little with the bass.
    fn logo(&mut self, x: u16, y: u16) {
        const NAME: &str = "▚▚ ytmcli";
        let bass = self.app.motion.levels[..3].iter().sum::<f64>() / 3.0;
        for (at, letter) in NAME.chars().enumerate() {
            let color = self.theme.blend(at as f64 / NAME.chars().count() as f64);
            let color = if letter == '▚' { mix(color, self.theme.text, bass * 0.9) } else { color };
            let letter = if letter == '▚' && bass > 0.62 { '▞' } else { letter };
            self.text(x + at as u16, y, 1, letter.to_string(), self.style(color).bold());
        }
    }

    fn tabs(&self, dropped: usize) -> Vec<Item> {
        let tabs = [
            ("1", say::tabs::search()),
            ("2", say::tabs::queue()),
            ("3", say::tabs::playlists()),
            ("4", say::tabs::lyrics()),
        ];
        let item = |((key, label), tab)| {
            let is_active = tab == self.app.tab;
            let is_named = dropped < 5 || (is_active && dropped < 6);
            Item {
                key,
                label: if is_named { label } else { "" }.into(),
                look: if is_active { Look::ActiveTab } else { Look::Tab },
                action: Some(Action::Show(tab)),
            }
        };
        tabs.into_iter().zip(Tab::ALL).map(item).collect()
    }

    fn status(&self, dropped: usize) -> Vec<Item> {
        let theme = self.theme;
        let blink = self.app.time() % 1.0 < 0.5;
        let item = |key, label: &str, look, action| Item { key, label: label.into(), look, action };
        let lamp = |color, label| item("●", label, Look::Lamp(color), None);
        let button = |key, label, action| item(key, label, Look::Button, Some(action));
        let mut items = Vec::new();
        match &self.app.update {
            Update::None => {}
            Update::Available(_) => items.push(button("u", say::header::update(), Action::Update)),
            Update::Installing { percent, .. } => {
                items.push(item("↓", &format!("{percent}%"), Look::Tab, Some(Action::Update)));
            }
            Update::Installed(_) => items.push(button("u", say::header::restart(), Action::Update)),
        }
        if dropped < 2 {
            let word = |word| if dropped < 1 { word } else { "" };
            items.push(item(",", word(say::header::settings()), Look::Tab, Some(Action::Settings)));
            items.push(item("?", word(say::header::help()), Look::Tab, Some(Action::Help)));
        }
        let (state, control) = match self.app.session {
            Session::Loading => (lamp(if blink { theme.display } else { theme.line }, say::header::loading()), None),
            Session::SignedOut => {
                (lamp(theme.display, say::header::guest()), Some(button("i", say::header::sign_in(), Action::SignIn)))
            }
            Session::SignedIn { premium } => {
                let state = match premium {
                    true => item("★", if dropped < 4 { say::header::premium() } else { "" }, Look::Gold, None),
                    false => lamp(theme.good, say::header::signed_in()),
                };
                (state, Some(button("o", say::header::sign_out(), Action::AskSignOut)))
            }
            Session::WindowOpen => {
                let show = button("i", say::header::show_window(), Action::SignIn);
                (lamp(theme.detail, say::header::window_open()), Some(show))
            }
            Session::Offline => (lamp(theme.warning, say::header::offline()), None),
        };
        // The button says enough when there is no room for both.
        let is_needed = control.is_none() || (state.look == Look::Gold && dropped < 5);
        if dropped < 3 || is_needed {
            items.push(state);
        }
        items.extend(control);
        items
    }

    fn items(&mut self, x: u16, y: u16, items: &[Item]) {
        let theme = self.theme;
        let mut x = x;
        for item in items {
            let area = Rect { x, y, width: item.width(), height: 1 };
            let hovered = self.is_hovered(area) && item.action.is_some();
            let (key, label, back) = match item.look {
                Look::Button => {
                    let action = item.action.unwrap_or(Action::Close);
                    x = self.button(x, y, item.key, &item.label, action) + 1;
                    continue;
                }
                Look::ActiveTab => (theme.background, theme.background, theme.accent),
                Look::Tab if hovered => (theme.display, theme.text, theme.hover),
                Look::Tab => (theme.display, theme.muted, theme.background),
                Look::Lamp(color) => (color, theme.muted, theme.background),
                Look::Gold => (theme.ink, theme.ink, theme.gold[0]),
            };
            let gap = if item.key.is_empty() || item.label.is_empty() { "" } else { " " };
            let line = Line::from(vec![
                Span::raw(" "),
                Span::styled(item.key, self.style(key).bold()),
                Span::raw(gap),
                Span::styled(item.label.as_str(), label),
                Span::raw(" "),
            ]);
            let style = if item.look == Look::Tab { Style::new() } else { Style::new().bold() };
            self.text(x, y, area.width, line, style.bg(back));
            if item.look == Look::Gold {
                self.gild(area);
            }
            if let Some(action) = item.action {
                self.target(area, TargetKind::Button(action));
            }
            x = area.right() + 1;
        }
    }

    /// Turns the background into gold, with a gleam that passes by now and then.
    fn gild(&mut self, area: Rect) {
        let gleam = self.app.time() % 5.0 / 0.6 * f64::from(area.width + 6) - 3.0;
        for at in 0..area.width {
            let gold = mix(self.theme.gold[0], self.theme.gold[1], f64::from(at) / f64::from(area.width));
            let shine = (1.0 - (f64::from(at) - gleam).abs() / 3.0).max(0.0);
            self.fill(Rect { x: area.x + at, width: 1, ..area }, mix(gold, Color::Rgb(255, 255, 255), shine * 0.8));
        }
    }

    // ---- Lists ----

    fn list_panel(&mut self, area: Rect) {
        let theme = self.theme;
        let heading = self.style(theme.accent).bold();
        let titled = |title: &str| Line::styled(format!(" {title} "), heading);
        let title = match (self.app.tab, &self.app.open) {
            (Tab::Search, _) => titled(say::tabs::search()),
            (Tab::Queue, _) => titled(say::lists::up_next()),
            (Tab::Playlists, Some(open)) => titled(&cut_start(&open.title, area.width - 6)),
            (Tab::Playlists, None) => titled(say::lists::your_playlists()),
            (Tab::Lyrics, _) => {
                let title = karaoke::heading(self.app.player.track.as_ref());
                Line::styled(cut_end(&title, area.width - 4), heading)
            }
        };
        let frame = self.panel(area, title);
        let inner = Rect { x: frame.x + 1, width: frame.width - 2, ..frame };
        match self.app.tab {
            Tab::Search => {
                self.search_field(Rect { height: 1, ..inner });
                let list = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
                match &self.app.searched {
                    None => self.welcome(list),
                    Some(_) => self.tracks(list, |app| &mut app.results),
                }
            }
            Tab::Queue if self.app.queue.items.is_empty() => {
                self.message(inner, say::lists::queue_empty(), None);
            }
            Tab::Queue => self.tracks(inner, |app| &mut app.queue),
            Tab::Playlists => self.playlists(inner),
            Tab::Lyrics => self.stage(frame),
        }
    }

    fn search_field(&mut self, area: Rect) {
        let theme = self.theme;
        let editing = self.app.editing;
        let style = if editing { self.style(theme.text) } else { self.style(theme.muted) };
        self.target(area, TargetKind::Button(Action::EditSearch));
        if self.is_hovered(area) && !editing {
            self.fill(area, theme.hover);
        }
        let x = self.text(area.x, area.y, 2, "▸ ", self.style(if editing { theme.accent } else { theme.line }));
        let width = area.right() - x;
        let (before, after) = self.app.input.parts();
        if before.is_empty() && after.is_empty() && !editing {
            self.text(x, area.y, width, say::lists::search_empty(), style);
            return;
        }
        // Keep the cursor in view when the text is longer than the field.
        let before = cut_start(&before, width.saturating_sub(1));
        let x = self.text(x, area.y, width, before, style);
        self.text(x, area.y, area.right().saturating_sub(x), after, style);
        let is_lit = self.app.time() % 1.1 < 0.7 || !self.app.is_animated();
        if editing && x < area.right() && is_lit {
            self.buffer.set_style(Rect { x, width: 1, ..area }, Style::new().fg(theme.background).bg(theme.accent));
        }
    }

    /// What the search shows before the first one.
    fn welcome(&mut self, area: Rect) {
        let hint = say::lists::welcome();
        if area.height < 8 {
            return self.message(area, hint, None);
        }
        self.app.list_height = area.height.into();
        let top = area.y + (area.height - 7) / 2;
        let left = area.x + (area.width - small_logo_width()) / 2;
        if self.app.opening_progress().is_some() && self.app.overlay.is_none() {
            self.landing = Some((left, top));
        } else {
            self.small_logo(left, top);
        }
        self.centered(area, top + 4, hint, self.style(self.theme.muted));
        let (words, version) = (format!("{} ", say::lists::made_by()), concat!("  ·  v", env!("CARGO_PKG_VERSION")));
        let style = self.style(self.theme.detail).add_modifier(Modifier::DIM);
        let width = (words.width() + AUTHOR.width() + version.width()) as u16;
        let x = self.credit(area.x + area.width.saturating_sub(width) / 2, top + 6, &words, style);
        self.text(x, top + 6, area.right() - x, version, style);
    }

    /// The name in three rows.
    fn small_logo(&mut self, x: u16, y: u16) {
        let mut left = 0;
        for rows in SMALL_LETTERS {
            for (row, text) in (0..).zip(rows) {
                for (at, dot) in (left..).zip(text.chars()) {
                    let color = self.logo_color(f64::from(at) / f64::from(small_logo_width()), f64::from(row));
                    self.text(x + at, y + row, 1, dot.to_string(), self.style(color));
                }
            }
            left += rows[0].width() as u16 + LETTER_GAP;
        }
    }

    /// Light runs through the small logo. `place` goes from 0 to 1.
    fn logo_color(&self, place: f64, row: f64) -> Color {
        let wave = ((self.app.time() * 2.4 - place * 7.0 + row * 0.5).sin() * 0.5 + 0.5).powi(6);
        mix(self.theme.blend(place), self.theme.text, wave * 0.7)
    }

    fn message(&mut self, area: Rect, text: &str, button: Option<(&str, &str, Action)>) {
        let y = area.y + area.height / 2;
        self.app.list_height = area.height.max(1).into();
        if area.height == 0 {
            return;
        }
        self.centered(area, y, text, self.style(self.theme.muted));
        if let Some((key, label, action)) = button.filter(|_| y + 1 < area.bottom()) {
            let width = (key.width() + label.width()) as u16 + 3;
            self.button(area.x + area.width.saturating_sub(width) / 2, y + 1, key, label, action);
        }
    }

    fn playlists(&mut self, area: Rect) {
        if self.app.open.is_some() {
            return self.tracks(area, |app| match &mut app.open {
                Some(open) => &mut open.tracks,
                None => unreachable!("checked just before"),
            });
        }
        let Some(playlists) = &self.app.playlists else {
            return match self.app.session {
                Session::SignedIn { .. } => self.message(area, say::lists::playlists_loading(), None),
                Session::WindowOpen => self.message(area, say::lists::playlists_window(), None),
                Session::SignedOut => {
                    let button = Some(("i", say::header::sign_in(), Action::SignIn));
                    self.message(area, say::lists::playlists_guest(), button);
                }
                _ => self.message(area, say::lists::playlists_offline(), None),
            };
        };
        if playlists.items.is_empty() {
            let button = Some(("c", say::lists::new_playlist(), Action::NewPlaylist));
            return self.message(area, say::lists::no_playlists(), button);
        }
        let columns = [(area.width.saturating_sub(4) * 6 / 10).max(10), 0];
        let rows: Vec<_> = playlists.items.iter().map(|item| (item.title.clone(), item.detail.clone())).collect();
        self.rows(
            area,
            rows.len(),
            |app| app.playlists.as_mut().map(|list| (&mut list.offset, list.selected)),
            |at, width| {
                let (title, detail) = &rows[at];
                let detail_width = width.saturating_sub(columns[0] + 1);
                vec![(format!("{} ", fit(title, columns[0])), Role::Main), (fit(detail, detail_width), Role::Quiet)]
            },
        );
    }

    fn tracks(&mut self, area: Rect, list: impl Fn(&mut App) -> &mut List<Track>) {
        let is_queue = self.app.tab == Tab::Queue;
        let current = self.app.current;
        let playing = self.app.player.track.as_ref().map(|track| track.id.clone());
        // The playing song dances.
        let mark = match self.app.player.playing {
            true => BARS[1 + (self.app.motion.levels[1..5].iter().sum::<f64>() * 1.75).round() as usize],
            false => "►",
        };
        let tracks = list(self.app).items.clone();
        if tracks.is_empty() {
            let is_own = self.app.open.as_ref().is_some_and(|open| open.visibility.is_some());
            let hint = match self.app.tab == Tab::Playlists && is_own {
                true => say::lists::playlist_empty(),
                false => say::lists::nothing(),
            };
            return self.message(area, hint, None);
        }
        let digits = tracks.len().to_string().len().max(2) as u16;
        self.rows(
            area,
            tracks.len(),
            |app| {
                let list = list(app);
                Some((&mut list.offset, list.selected))
            },
            |at, width| {
                let track = &tracks[at];
                let is_playing = if is_queue {
                    current == Some(at)
                } else {
                    !track.id.is_empty() && playing.as_ref() == Some(&track.id)
                };
                let number = if is_playing {
                    format!("{mark:>0$} ", digits.into())
                } else {
                    format!("{:>1$} ", at + 1, digits.into())
                };
                let has_albums = width >= 90 && !is_queue;
                let texts = width.saturating_sub(digits + 1 + 8);
                let (title, artist) = if has_albums {
                    (texts * 42 / 100, texts * 30 / 100)
                } else {
                    (texts * 58 / 100, texts - texts * 58 / 100)
                };
                let album = if has_albums { texts - title - artist } else { 0 };
                let title_role = if is_playing { Role::Playing } else { Role::Main };
                vec![
                    (number, if is_playing { Role::Playing } else { Role::Quiet }),
                    (cell(&track.title, title), title_role),
                    (cell(&track.artist, artist), Role::Detail),
                    (cell(&track.album, album), Role::Quiet),
                    (if track.liked == Some(true) { "♥" } else { " " }.into(), Role::Liked),
                    (format!("{:>7}", track.length), Role::Quiet),
                ]
            },
        );
    }

    /// Draws the visible rows of a list, with its scroll bar.
    fn rows(
        &mut self,
        area: Rect,
        count: usize,
        place: impl Fn(&mut App) -> Option<(&mut usize, usize)>,
        row: impl Fn(usize, u16) -> Vec<(String, Role)>,
    ) {
        let theme = self.theme;
        let height = usize::from(area.height);
        self.app.list_height = height.max(1);
        let Some((offset, selected)) = place(self.app) else { return };
        // The window may have grown since the last time.
        *offset = (*offset).min(count.saturating_sub(height));
        let first = *offset;
        let width = area.width.saturating_sub(2);
        for (line, at) in (first..count.min(first + height)).enumerate() {
            let place = Rect { y: area.y + line as u16, height: 1, width, ..area };
            let is_selected = at == selected && !self.app.editing;
            let back = match (is_selected, self.is_hovered(place)) {
                (true, _) => theme.selection,
                (false, true) => theme.hover,
                (false, false) => theme.panel,
            };
            self.fill(place, back);
            let light = 0.15 + 0.85 * self.app.motion.arrival(line);
            let mut x = place.x;
            for (text, role) in row(at, width) {
                let color = match role {
                    Role::Main => theme.text,
                    Role::Detail => theme.detail,
                    Role::Quiet => theme.muted,
                    Role::Playing => theme.good,
                    Role::Liked => theme.accent,
                };
                let style = Style::new().fg(mix(back, color, light)).bg(back);
                let style = if is_selected && role == Role::Main { style.bold() } else { style };
                x = self.text(x, place.y, place.right().saturating_sub(x), text, style);
            }
            self.target(place, TargetKind::Row(at));
        }
        if count > height && height > 0 {
            let size = (height * height / count).max(1);
            let top = first * (height - size) / (count - height);
            for line in 0..height {
                let is_bar = (top..top + size).contains(&line);
                let color = if is_bar { theme.accent } else { theme.line };
                let bar = if is_bar { "┃" } else { "│" };
                self.text(area.right() - 1, area.y + line as u16, 1, bar, self.style(color));
            }
        }
    }

    // ---- Footer ----

    fn footer(&mut self, area: Rect) {
        let theme = self.theme;
        let area = Rect { x: area.x + 1, width: area.width - 2, ..area };
        if let Some(task) = self.app.busy() {
            let text = format!("{} {task}", self.spinner());
            self.text(area.x, area.y, area.width, text, self.style(theme.display));
            return;
        }
        if let Some(notice) = self.app.notice() {
            // One that is too long moves on while it is there.
            let text = scroll(&notice.text, area.width, self.app.notice_time());
            let color = if notice.is_good { theme.good } else { theme.warning };
            self.text(area.x, area.y, area.width, text, self.style(color));
            return;
        }
        use say::{footer, keys};
        let (space, enter, esc) = (keys::space(), keys::enter(), keys::esc());
        let play = (space, if self.app.player.playing { footer::pause() } else { footer::play() }, Action::Toggle);
        let add = ("a", footer::add(), Action::AddToPlaylist { playing: false });
        let is_own = self.app.open.as_ref().is_some_and(|open| open.visibility.is_some());
        let is_choosing = self.app.is_choosing();
        let hints: &[(&str, &str, Action)] = match self.app.tab {
            _ if self.app.overlay == Some(Overlay::Languages) => {
                &[(enter, footer::keep_language(), Action::KeepLanguage), (esc, footer::cancel(), Action::Close)]
            }
            _ if is_choosing => {
                &[(enter, footer::keep_theme(), Action::KeepTheme), (esc, footer::cancel(), Action::Close)]
            }
            _ if self.app.editing => {
                &[(enter, footer::search(), Action::Activate), (esc, footer::done(), Action::Back)]
            }
            Tab::Playlists if self.app.open.is_none() => &[
                (enter, footer::open(), Action::Activate),
                ("p", footer::play_all(), Action::PlayAll),
                ("c", footer::new(), Action::NewPlaylist),
                ("e", footer::change(), Action::EditPlaylist),
                ("x", footer::delete(), Action::TakeOut),
            ],
            Tab::Playlists if is_own => &[
                (enter, footer::play(), Action::Activate),
                ("p", footer::play_all(), Action::PlayAll),
                ("x", footer::take_out(), Action::TakeOut),
                ("J", "", Action::MoveSong(1)),
                ("K", footer::move_song(), Action::MoveSong(-1)),
                (esc, footer::back(), Action::Back),
            ],
            Tab::Playlists => &[
                (enter, footer::play(), Action::Activate),
                ("p", footer::play_all(), Action::PlayAll),
                add,
                (esc, footer::back(), Action::Back),
            ],
            Tab::Lyrics if !self.app.songbook.is_reading_ahead() => &[],
            Tab::Lyrics => &[(enter, footer::sing(), Action::Activate), ("f", footer::follow(), Action::Back)],
            Tab::Search | Tab::Queue if self.app.is_signed_in() => {
                &[(enter, footer::play(), Action::Activate), ("/", footer::search(), Action::EditSearch), add]
            }
            Tab::Search | Tab::Queue => {
                &[(enter, footer::play(), Action::Activate), ("/", footer::search(), Action::EditSearch)]
            }
        };
        let always: &[(&str, &str, Action)] = match self.app.editing || is_choosing {
            true => &[],
            false => &[
                play,
                ("n", footer::next(), Action::Next),
                ("?", footer::help(), Action::Help),
                ("d", footer::leave(), Action::Detach),
                ("q", footer::quit(), Action::Quit),
            ],
        };
        let mut x = area.x;
        for (key, label, action) in hints.iter().chain(always) {
            // Two keys with one meaning stand close together.
            let (label, gap) = if label.is_empty() { (String::new(), 1) } else { (format!(" {label}"), 3) };
            let hint = Rect { x, width: (key.width() + label.width()) as u16, ..area };
            if hint.right() > area.right() {
                break;
            }
            let color = if self.is_hovered(hint) { theme.text } else { theme.muted };
            let line =
                Line::from(vec![Span::styled(*key, Style::new().fg(theme.accent).bold()), Span::styled(label, color)]);
            self.text(x, area.y, hint.width, line, Style::new());
            if !self.app.editing || is_choosing {
                self.target(hint, TargetKind::Button(*action));
            }
            x = hint.right() + gap;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    Detail,
    Quiet,
    Playing,
    Liked,
}

// ---- Text ----

fn join(artist: &str, album: &str) -> String {
    [artist, album].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Fills the text up to this many columns.
pub fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}

/// Cuts or fills the text to exactly this many columns.
fn fit(text: &str, width: u16) -> String {
    pad(&cut_end(text, width), width.into())
}

/// A list cell: fitted, with a gap before the next one.
fn cell(text: &str, width: u16) -> String {
    if width < 2 { String::new() } else { fit(text, width - 2) + "  " }
}

/// Cuts the end of a text that is too long.
fn cut_end(text: &str, width: u16) -> String {
    let width = usize::from(width);
    if text.width() <= width {
        return text.into();
    }
    take_columns(text.chars(), width.saturating_sub(1)) + if width > 0 { "…" } else { "" }
}

/// Cuts the start of a text that is too long.
fn cut_start(text: &str, width: u16) -> String {
    let width = usize::from(width);
    if text.width() <= width {
        return text.into();
    }
    take_columns(text.chars().rev(), width).chars().rev().collect()
}

fn take_columns(characters: impl Iterator<Item = char>, width: usize) -> String {
    let mut used = 0;
    characters
        .take_while(|character| {
            used += character.width().unwrap_or_default();
            used <= width
        })
        .collect()
}

/// Splits a text into parts that fit, at spaces where possible. Chinese and Japanese
/// have none, so there it can be anywhere but before a comma.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = ' ';
    for character in text.chars() {
        let is_wide = |character: char| character.width() == Some(2);
        let is_end =
            matches!(character, '，' | '。' | '、' | '；' | '：' | '？' | '！' | '）' | '」' | '』' | '”' | '》');
        let can_break = before == ' ' || is_wide(before) || is_wide(character);
        if can_break && character != ' ' && !is_end && !matches!(before, '（' | '「' | '『' | '“' | '《') {
            words.push(String::new());
        }
        words.last_mut().expect("there is always one").push(character);
        before = character;
    }
    let mut rows = Vec::new();
    let (mut row, mut used) = (String::new(), 0);
    for word in words {
        if used + word.trim_end().width() > width && !row.is_empty() {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        for character in word.chars() {
            let size = character.width().unwrap_or_default();
            // The space after a word may stick out, because nobody sees it.
            if used + size > width && character != ' ' {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push(character);
            used += size;
        }
    }
    rows.push(row);
    rows
}

/// Moves a text that is too long through its place, with a rest at its start.
fn scroll(text: &str, width: u16, time: f64) -> String {
    const SPEED: f64 = 5.0;
    const REST: f64 = 3.0;
    if text.width() <= width.into() {
        return fit(text, width);
    }
    let round: Vec<char> = text.chars().chain("   ·   ".chars()).collect();
    let step = ((time % (REST + round.len() as f64 / SPEED) - REST) * SPEED).max(0.0) as usize;
    let shown = take_columns(round.iter().chain(&round).skip(step).copied(), width.into());
    fit(&shown, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_break_between_words() {
        assert_eq!(wrap("one two three", 8), ["one two ", "three"]);
        assert_eq!(wrap("short", 8), ["short"]);
        assert_eq!(wrap("", 8), [""]);
        assert_eq!(wrap("a abcdefghijk b", 5), ["a ", "abcde", "fghij", "k b"]);
        assert_eq!(wrap("歌詞が長い", 4), ["歌詞", "が長", "い"]);
        assert_eq!(wrap("用 ytm 播放音乐。好", 10), ["用 ytm 播", "放音乐。好"]);
        assert_eq!(wrap("一二三四，五", 8), ["一二三", "四，五"]);
    }

    #[test]
    fn long_titles_scroll_after_a_rest() {
        assert_eq!(scroll("Short", 8, 99.0), "Short   ");
        assert_eq!(scroll("A long title", 6, 2.9), "A long");
        assert_eq!(scroll("A long title", 6, 3.5), "long t");
        assert_eq!(scroll("長い長い題名", 5, 3.3).width(), 5);
    }
}
