//! Draws the player: a cassette deck from the eighties with a list below it.

use crate::{
    app::{Action, App, List, Tab, Target, TargetKind},
    theme::Theme,
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use ytmcli_protocol::{Player, Repeat, Session, Track};

const CASSETTE_WIDTH: u16 = 30;
const SPINNER: [&str; 4] = ["◐", "◓", "◑", "◒"];
const PLAYING: &str = "►";

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme) {
    let area = frame.area();
    app.targets.clear();
    let mut canvas = Canvas { buffer: frame.buffer_mut(), theme, app };
    canvas.fill(area, theme.background);
    if area.width < 40 || area.height < 12 {
        canvas.text(area.x, area.y, area.width, "Please make this window a little bigger.", canvas.style(theme.text));
        return;
    }
    let wide = area.width >= 84 && area.height >= 24;
    let deck_height = if wide { 12 } else { 7 };
    let deck = Rect { y: area.y + 1, height: deck_height, ..area };
    let list_top = deck.bottom();
    canvas.header(Rect { height: 1, ..area });
    canvas.deck(deck, wide);
    canvas.list_panel(Rect { y: list_top, height: area.bottom() - list_top - 1, ..area });
    canvas.footer(Rect { y: area.bottom() - 1, height: 1, ..area });
    if canvas.app.help {
        canvas.help(area);
    }
}

struct Canvas<'a> {
    buffer: &'a mut Buffer,
    theme: &'a Theme,
    app: &'a mut App,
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

    /// A small flat button. Returns the column after it.
    fn button(&mut self, x: u16, y: u16, label: &str, action: Action) -> u16 {
        let area = Rect { x, y, width: label.width() as u16 + 2, height: 1 };
        let face = if self.is_hovered(area) { self.theme.key_hover } else { self.theme.key };
        self.text(x, y, area.width, format!(" {label} "), Style::new().fg(self.theme.ink).bg(face).bold());
        self.target(area, TargetKind::Button(action));
        area.right()
    }

    // ---- Header ----

    fn header(&mut self, area: Rect) {
        let theme = self.theme;
        let name = "▚▚ ytmcli ";
        let mut x = area.x + 1;
        for (at, letter) in name.chars().enumerate() {
            let color = theme.blend(at as f64 / name.chars().count() as f64);
            x = self.text(x, area.y, 1, letter.to_string(), self.style(color).bold());
        }
        x += 1;
        let narrow = area.width < 64;
        for (at, tab) in Tab::ALL.into_iter().enumerate() {
            let label = match tab {
                Tab::Search => "SEARCH",
                Tab::Queue => "QUEUE",
                Tab::Playlists => "PLAYLISTS",
            };
            let label =
                if narrow && tab != self.app.tab { format!(" {} ", at + 1) } else { format!(" {} {label} ", at + 1) };
            let tab_area = Rect { x, y: area.y, width: label.width() as u16, height: 1 };
            let style = match (tab == self.app.tab, self.is_hovered(tab_area)) {
                (true, _) => Style::new().fg(theme.background).bg(theme.accent).bold(),
                (false, true) => Style::new().fg(theme.text).bg(theme.hover),
                (false, false) => self.style(theme.muted),
            };
            self.target(tab_area, TargetKind::Button(Action::Show(tab)));
            x = self.text(x, area.y, area.width, label, style) + 1;
        }
        self.session(Rect { x, width: area.right().saturating_sub(x + 1), ..area });
    }

    fn session(&mut self, area: Rect) {
        let theme = self.theme;
        let blink = self.app.frame % 8 < 4;
        let (color, label, button) = match self.app.session {
            Session::Loading => (if blink { theme.display } else { theme.line }, "TUNING IN", None),
            Session::SignedOut => (theme.display, "GUEST", Some(("SIGN IN", Action::SignIn))),
            Session::SignedIn => (theme.good, "SIGNED IN", None),
            Session::WindowOpen => (theme.detail, "SEE BROWSER WINDOW", Some(("SHOW", Action::SignIn))),
            Session::NeedsAttention => (theme.warning, "GOOGLE ASKS", Some(("ANSWER", Action::OpenWindow))),
            Session::Offline => (theme.warning, "OFFLINE", None),
        };
        let button_width = button.map_or(0, |(label, _)| label.len() as u16 + 3);
        let needed = label.len() as u16 + 2 + button_width;
        if needed > area.width {
            if let Some((label, action)) = button.filter(|_| button_width <= area.width) {
                self.button(area.right() - button_width + 1, area.y, label, action);
            }
            return;
        }
        let x = area.right() - needed;
        let line = Line::from(vec![Span::styled("● ", color), Span::styled(label, theme.muted)]);
        let x = self.text(x, area.y, needed, line, Style::new());
        if let Some((label, action)) = button {
            self.button(x + 1, area.y, label, action);
        }
    }

    // ---- The deck ----

    fn deck(&mut self, area: Rect, wide: bool) {
        let theme = self.theme;
        let brand = Line::from(vec![Span::styled(
            " STEREO CASSETTE DECK ",
            Style::new().fg(theme.muted).add_modifier(Modifier::DIM),
        )]);
        let inner = self.panel(area, brand);
        let inner = Rect { x: inner.x + 1, width: inner.width - 2, ..inner };
        if wide {
            self.cassette(inner.x, inner.y);
            let left = CASSETTE_WIDTH + 3;
            self.display(Rect { x: inner.x + left, width: inner.width - left, ..inner }, true);
            self.progress(Rect { y: inner.y + 7, height: 1, ..inner });
            self.keys(Rect { y: inner.y + 8, height: 2, ..inner }, true);
        } else {
            self.display(inner, false);
            self.progress(Rect { y: inner.y + 3, height: 1, ..inner });
            self.keys(Rect { y: inner.y + 4, height: 1, ..inner }, false);
        }
    }

    fn cassette(&mut self, x: u16, y: u16) {
        let theme = self.theme;
        let player = &self.app.player;
        let title = player.track.as_ref().map_or("INSERT MUSIC", |track| track.title.as_str());
        let label = format!(" A  {} ", fit(title, 22));
        let played = if player.duration > 0.0 { (player.position / player.duration).clamp(0.0, 1.0) } else { 0.0 };
        let turn = if player.playing { self.app.frame / 2 % 4 } else { 0 };
        let shell = self.style(theme.muted);
        let paper = Style::new().fg(theme.ink).bg(theme.key);

        self.text(x, y, 30, "╭────────────────────────────╮", shell);
        for row in 1..6 {
            self.text(x, y + row, 30, "│                            │", shell);
        }
        self.text(x + 2, y + 1, 26, label, paper.bold());
        for at in 0..26 {
            self.text(x + 2 + at, y + 2, 1, "▄", paper.fg(theme.blend(f64::from(at) / 25.0)));
        }
        // The tape winds from the left reel to the right one.
        const TAPE: usize = 11;
        let right = 1 + ((TAPE - 1) as f64 * played) as usize;
        let left = TAPE + 1 - right;
        let tape = format!("{}{}{}", "█".repeat(left), "▁".repeat(14 - left - right), "█".repeat(right));
        for reel in [x + 2, x + 23] {
            self.text(reel, y + 3, 5, "╭───╮", self.style(theme.text));
            self.text(reel, y + 4, 5, format!("│ {} │", SPINNER[turn]), self.style(theme.text));
            self.text(reel, y + 5, 5, "╰───╯", self.style(theme.text));
        }
        self.text(x + 8, y + 3, 14, "▁".repeat(14), self.style(theme.line));
        self.text(x + 8, y + 4, 14, tape, self.style(theme.line));
        self.text(x + 8, y + 5, 14, "▔".repeat(14), self.style(theme.line));
        self.text(x, y + 6, 30, "╰────╱▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔╲────╯", shell);
    }

    fn display(&mut self, area: Rect, large: bool) {
        let theme = self.theme;
        let player = self.app.player.clone();
        let (lamp, state) = match () {
            _ if player.track.is_none() => (theme.line, "■ STOPPED"),
            _ if player.ad => (theme.warning, "● ADVERT"),
            _ if player.playing => (theme.good, "► PLAYING"),
            _ => (theme.display, "▌▌PAUSED"),
        };
        let unlit = theme.line;
        let (repeat, repeat_lamp) = match player.repeat {
            Some(Repeat::All) => ("REPEAT ALL", theme.display),
            Some(Repeat::One) => ("REPEAT ONE", theme.display),
            _ => ("REPEAT", unlit),
        };
        let shuffle_lamp = if player.shuffle == Some(true) { theme.display } else { unlit };
        let mut lamps = vec![Span::styled(state, Style::new().fg(lamp).bold()), Span::raw("   ")];
        lamps.extend([Span::styled("SHUFFLE", shuffle_lamp), Span::raw("  "), Span::styled(repeat, repeat_lamp)]);
        self.text(area.x, area.y, area.width, Line::from(lamps), Style::new());

        let (title, detail) = match &player.track {
            Some(track) => {
                let name = if track.title.is_empty() { "Loading…" } else { &track.title };
                (name.to_owned(), join(&track.artist, &track.album))
            }
            None => ("No tape inserted".into(), "Press / and search for a song".into()),
        };
        self.text(area.x, area.y + 1, area.width, fit(&title, area.width), self.style(theme.text).bold());
        self.text(area.x, area.y + 2, area.width, fit(&detail, area.width), self.style(theme.detail));

        let total = format!("/ {}", clock(player.duration));
        let glow = self.style(if player.track.is_some() { theme.display } else { theme.line });
        if large {
            let x = self.big_clock(area.x, area.y + 4, &clock(player.position), glow);
            self.text(x + 1, area.y + 6, 12, total, self.style(theme.muted));
        } else {
            let time = format!("{} {total}", clock(player.position));
            let width = time.width() as u16;
            self.text(area.right().saturating_sub(width), area.y, width, time, glow);
        }
    }

    /// Draws the time in tall digits and returns the column after it.
    fn big_clock(&mut self, x: u16, y: u16, time: &str, style: Style) -> u16 {
        const DIGITS: [[&str; 3]; 10] = [
            ["█▀█", "█ █", "▀▀▀"],
            ["▀█ ", " █ ", "▀▀▀"],
            ["▀▀█", "█▀▀", "▀▀▀"],
            ["▀▀█", " ▀█", "▀▀▀"],
            ["█ █", "▀▀█", "  ▀"],
            ["█▀▀", "▀▀█", "▀▀▀"],
            ["█▀▀", "█▀█", "▀▀▀"],
            ["▀▀█", "  █", "  ▀"],
            ["█▀█", "█▀█", "▀▀▀"],
            ["█▀█", "▀▀█", "▀▀▀"],
        ];
        let mut x = x;
        for character in time.chars() {
            let rows = character.to_digit(10).map_or(["▄", "▄", " "], |digit| DIGITS[digit as usize]);
            for (row, text) in rows.into_iter().enumerate() {
                self.text(x, y + row as u16, 3, text, style);
            }
            x += rows[0].width() as u16 + 1;
        }
        x
    }

    fn progress(&mut self, area: Rect) {
        let theme = self.theme;
        let Player { position, duration, ad, .. } = self.app.player;
        let played = if duration > 0.0 { (position / duration).clamp(0.0, 1.0) } else { 0.0 };
        let lit = (f64::from(area.width) * played).round() as u16;
        let hovered = self.app.mouse.filter(|mouse| area.contains(*mouse) && duration > 0.0 && !ad);
        for at in 0..area.width {
            let position = f64::from(at) / f64::from(area.width.max(2) - 1);
            let color = match () {
                _ if hovered.is_some_and(|mouse| mouse.x == area.x + at) => theme.text,
                _ if at < lit && ad => theme.warning,
                _ if at < lit => theme.blend(position),
                _ => theme.line,
            };
            self.text(area.x + at, area.y, 1, "■", self.style(color));
        }
        if !ad {
            self.target(area, TargetKind::Progress);
        }
    }

    /// The deck's piano keys and the volume control.
    fn keys(&mut self, area: Rect, tall: bool) {
        let theme = self.theme;
        let play = if self.app.player.playing { "▌▌ PAUSE" } else { "►  PLAY " };
        let compact = area.width < 74;
        let keys = [
            ("◄◄", Action::Previous),
            (play, Action::Toggle),
            ("►►", Action::Next),
            (if compact { "SHUF" } else { "SHUFFLE" }, Action::Shuffle),
            (if compact { "REP" } else { "REPEAT" }, Action::Repeat),
        ];
        let mut x = area.x;
        for (label, action) in keys {
            let padding = if compact { 1 } else { 2 };
            let width = label.width() as u16 + 2 * padding;
            let key = Rect { x, width, ..area };
            if key.right() > area.right() {
                return;
            }
            let face = if self.is_hovered(key) { theme.key_hover } else { theme.key };
            let label = format!("{0}{label}{0}", " ".repeat(padding.into()));
            self.text(x, area.y, width, label, Style::new().fg(theme.ink).bg(face).bold());
            if tall {
                self.text(x, area.y + 1, width, "▀".repeat(width.into()), self.style(theme.key_shadow));
            }
            self.target(key, TargetKind::Button(action));
            x += width + 1;
        }
        self.volume(Rect { x, width: area.right() - x, height: 1, ..area });
    }

    fn volume(&mut self, area: Rect) {
        const BARS: [&str; 10] = ["▁", "▂", "▂", "▃", "▄", "▄", "▅", "▆", "▇", "█"];
        let theme = self.theme;
        let volume = self.app.player.volume;
        let known = self.app.player.track.is_some();
        let number = if known { format!("{volume:>4}") } else { "  --".into() };
        let width = 4 + BARS.len() as u16 + 4;
        if width > area.width {
            return;
        }
        let x = self.text(area.right() - width, area.y, 4, "VOL ", self.style(theme.muted));
        let meter = Rect { x, width: BARS.len() as u16, ..area };
        for (at, bar) in BARS.into_iter().enumerate() {
            let is_lit = known && usize::from(volume) > at * 10;
            let color = if is_lit { theme.blend(at as f64 / 9.0) } else { theme.line };
            self.text(meter.x + at as u16, area.y, 1, bar, self.style(color));
        }
        self.text(meter.right(), area.y, 4, number, self.style(theme.text));
        self.target(meter, TargetKind::Volume);
    }

    // ---- Lists ----

    fn list_panel(&mut self, area: Rect) {
        let theme = self.theme;
        let heading = self.style(theme.accent).bold();
        let title = match (self.app.tab, &self.app.open) {
            (Tab::Search, _) => Line::styled(" SEARCH ", heading),
            (Tab::Queue, _) => Line::styled(" UP NEXT ", heading),
            (Tab::Playlists, Some(open)) => {
                Line::styled(format!(" {} ", cut_start(&open.title, area.width - 6)), heading)
            }
            (Tab::Playlists, None) => Line::styled(" YOUR PLAYLISTS ", heading),
        };
        let inner = self.panel(area, title);
        let inner = Rect { x: inner.x + 1, width: inner.width - 2, ..inner };
        match self.app.tab {
            Tab::Search => {
                self.search_field(Rect { height: 1, ..inner });
                let list = Rect { y: inner.y + 1, height: inner.height - 1, ..inner };
                match &self.app.searched {
                    None => self.message(list, "Search YouTube Music for a song or an artist.", None),
                    Some(_) => self.tracks(list, |app| &mut app.results),
                }
            }
            Tab::Queue if self.app.queue.items.is_empty() => {
                self.message(inner, "The queue is empty. Songs show up here once something plays.", None);
            }
            Tab::Queue => self.tracks(inner, |app| &mut app.queue),
            Tab::Playlists => self.playlists(inner),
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
            self.text(x, area.y, width, "Press / to search", style);
            return;
        }
        // Keep the cursor in view when the text is longer than the field.
        let before = cut_start(&before, width.saturating_sub(1));
        let x = self.text(x, area.y, width, before, style);
        self.text(x, area.y, area.right().saturating_sub(x), after, style);
        if editing && x < area.right() {
            let on = self.app.frame % 10 < 6 || !self.app.is_animated();
            if on {
                self.buffer.set_style(Rect { x, width: 1, ..area }, Style::new().fg(theme.background).bg(theme.accent));
            }
        }
    }

    fn message(&mut self, area: Rect, text: &str, button: Option<(&str, Action)>) {
        let y = area.y + area.height / 2;
        self.app.list_height = area.height.max(1).into();
        if area.height == 0 {
            return;
        }
        let text = cut_end(text, area.width);
        let x = area.x + (area.width - text.width() as u16) / 2;
        self.text(x, y, area.width, text, self.style(self.theme.muted));
        if let Some((label, action)) = button.filter(|_| y + 1 < area.bottom()) {
            let x = area.x + area.width.saturating_sub(label.width() as u16 + 2) / 2;
            self.button(x, y + 1, label, action);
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
                Session::SignedIn => self.message(area, "Loading your playlists…", None),
                Session::WindowOpen => self.message(area, "Sign in inside the browser window to continue.", None),
                Session::SignedOut => {
                    self.message(area, "Sign in with Google to see your playlists.", Some(("SIGN IN", Action::SignIn)));
                }
                _ => self.message(area, "Waiting for YouTube Music.", None),
            };
        };
        if playlists.items.is_empty() {
            return self.message(area, "You have no playlists yet.", None);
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
        let tracks = list(self.app).items.clone();
        if tracks.is_empty() {
            return self.message(area, "Nothing here.", None);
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
                    format!("{PLAYING:>0$} ", digits.into())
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
                    (format!("{:>8}", track.length), Role::Quiet),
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
            let mut x = place.x;
            for (text, role) in row(at, width) {
                let color = match role {
                    Role::Main => theme.text,
                    Role::Detail => theme.detail,
                    Role::Quiet => theme.muted,
                    Role::Playing => theme.good,
                };
                let style = Style::new().fg(color).bg(back);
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

    // ---- Footer and help ----

    fn footer(&mut self, area: Rect) {
        let theme = self.theme;
        let area = Rect { x: area.x + 1, width: area.width - 2, ..area };
        if let Some(task) = self.app.busy() {
            let text = format!("{} {task}…", SPINNER[self.app.frame / 2 % 4]);
            self.text(area.x, area.y, area.width, text, self.style(theme.display));
            return;
        }
        if let Some(notice) = self.app.notice() {
            let text = cut_end(notice, area.width);
            self.text(area.x, area.y, area.width, text, self.style(theme.warning));
            return;
        }
        let in_list = self.app.tab == Tab::Playlists && self.app.open.is_none();
        let hints: &[(&str, &str, Action)] = match () {
            _ if self.app.editing => &[("enter", "search", Action::Activate), ("esc", "done", Action::Back)],
            _ if in_list => &[("enter", "open", Action::Activate), ("p", "play all", Action::PlayAll)],
            _ if self.app.tab == Tab::Playlists => &[
                ("enter", "play", Action::Activate),
                ("p", "play all", Action::PlayAll),
                ("esc", "back", Action::Back),
            ],
            _ => &[("enter", "play", Action::Activate), ("/", "search", Action::EditSearch)],
        };
        let always: &[(&str, &str, Action)] = match self.app.editing {
            true => &[],
            false => &[
                ("space", if self.app.player.playing { "pause" } else { "play" }, Action::Toggle),
                ("n", "next", Action::Next),
                ("?", "help", Action::Help),
                ("d", "leave playing", Action::Detach),
                ("q", "stop & quit", Action::Quit),
            ],
        };
        let mut x = area.x;
        for (key, label, action) in hints.iter().chain(always) {
            let hint = Rect { x, width: (key.width() + label.width() + 1) as u16, ..area };
            if hint.right() > area.right() {
                break;
            }
            let color = if self.is_hovered(hint) { theme.text } else { theme.muted };
            let line = Line::from(vec![
                Span::styled(*key, Style::new().fg(theme.accent).bold()),
                Span::styled(format!(" {label}"), color),
            ]);
            self.text(x, area.y, hint.width, line, Style::new());
            if !self.app.editing {
                self.target(hint, TargetKind::Button(*action));
            }
            x = hint.right() + 3;
        }
    }

    fn help(&mut self, area: Rect) {
        const KEYS: &[(&str, &str)] = &[
            ("space", "play or pause"),
            ("n  b", "next, previous song"),
            ("←  →", "10 seconds back, forward"),
            ("+  -", "volume"),
            ("s  r", "shuffle, repeat"),
            ("/", "search"),
            ("1 2 3", "search, queue, playlists"),
            ("↑ ↓ enter", "choose and play"),
            ("p", "play a whole playlist"),
            ("i", "sign in with Google"),
            ("w", "open YouTube Music in a window"),
            ("d", "leave, music keeps playing"),
            ("q", "stop the music and quit"),
        ];
        let theme = self.theme;
        let (width, height) = (50.min(area.width), (KEYS.len() as u16 + 4).min(area.height));
        let place = Rect { x: (area.width - width) / 2, y: (area.height - height) / 2, width, height };
        Clear.render(place, self.buffer);
        let inner = self.panel(place, Line::styled(" HELP ", self.style(theme.accent).bold()));
        for (at, (key, meaning)) in KEYS.iter().enumerate().take(inner.height.saturating_sub(1).into()) {
            let y = inner.y + at as u16;
            self.text(inner.x + 2, y, 10, *key, self.style(theme.display).bold());
            self.text(inner.x + 13, y, inner.width.saturating_sub(14), *meaning, self.style(theme.text));
        }
        let hint = "The mouse works everywhere. Any key closes this.";
        self.text(inner.x, inner.bottom() - 1, inner.width, hint, self.style(theme.muted));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    Detail,
    Quiet,
    Playing,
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

/// Cuts or pads the text to exactly this many columns.
pub fn fit(text: &str, width: u16) -> String {
    let text = cut_end(text, width);
    let padding = usize::from(width).saturating_sub(text.width());
    text + &" ".repeat(padding)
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
