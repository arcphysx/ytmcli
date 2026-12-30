//! Everything that opens in front of the player.

use super::{AUTHOR, Canvas, wrap};
use crate::{
    app::{Action, Overlay, TargetKind, Update},
    language::say,
    settings::{Settings, Updates, places},
    theme::mix,
};
use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Clear, Widget},
};
use unicode_width::UnicodeWidthStr;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Between the edges of a dialog and what is in it.
const EDGES: u16 = 6;

/// How wide a dialog has to be for these texts, but not less than usual.
pub(super) fn width_for(usual: u16, texts: &[&str]) -> u16 {
    texts.iter().map(|text| text.width() as u16 + EDGES).max().unwrap_or_default().max(usual)
}

/// The button that leaves everything as it is.
pub(super) fn cancel() -> (&'static str, &'static str, Action) {
    (say::keys::esc(), say::dialogs::cancel(), Action::Close)
}

/// The width of buttons side by side.
pub(super) fn buttons_width(buttons: &[(&str, &str, Action)]) -> u16 {
    buttons.iter().map(|(key, label, _)| (key.width() + label.width()) as u16 + 7).sum()
}

impl Canvas<'_> {
    pub(super) fn overlay(&mut self, area: Rect, overlay: Overlay) {
        // What is behind steps back and stops reacting.
        self.app.targets.clear();
        for cell in &mut self.buffer.content {
            cell.fg = mix(cell.fg, self.theme.background, 0.6);
            cell.bg = mix(cell.bg, self.theme.background, 0.6);
        }
        match overlay {
            Overlay::Help => self.help(area),
            Overlay::SignOut => self.sign_out(area),
            Overlay::Keychain { sign_in } => self.keychain(area, sign_in),
            Overlay::Settings => self.settings(area),
            // Drawn already, in the place of the lists.
            Overlay::Themes | Overlay::Languages => {}
            Overlay::Update => self.update(area),
            Overlay::AddTo => self.add_to(area),
            Overlay::Name => self.name(area),
            Overlay::Playlist => self.playlist(area),
            Overlay::Delete => self.delete(area),
        }
    }

    pub(super) fn dialog(&mut self, area: Rect, width: u16, height: u16, title: &str) -> Rect {
        let (width, height) = (width.min(area.width), height.min(area.height));
        let place = Rect { x: (area.width - width) / 2, y: (area.height - height) / 2, width, height };
        let shadow = Rect { x: place.x + 2, y: place.y + 1, ..place }.intersection(area);
        self.fill(shadow, mix(self.theme.background, ratatui::style::Color::Rgb(0, 0, 0), 0.6));
        Clear.render(place, self.buffer);
        // A wide letter would reach into the frame.
        for y in (place.y..place.bottom()).filter(|_| place.x > 0) {
            let before = &mut self.buffer[(place.x - 1, y)];
            if before.symbol().width() > 1 {
                before.set_symbol(" ");
            }
        }
        let inner = self.panel(place, Line::styled(format!(" {title} "), self.style(self.theme.accent).bold()));
        Rect { x: inner.x + 2, width: inner.width.saturating_sub(4), ..inner }
    }

    /// The dialog's buttons side by side. The chosen one has marks.
    pub(super) fn choices(&mut self, area: Rect, y: u16, choices: &[(&str, &str, Action)]) {
        self.choices_from(area, y, 0, choices);
    }

    /// The same for a dialog that has something else to choose before its buttons.
    pub(super) fn choices_from(&mut self, area: Rect, y: u16, first: usize, choices: &[(&str, &str, Action)]) {
        let mut x = area.x + area.width.saturating_sub(buttons_width(choices)) / 2;
        for (at, (key, label, action)) in choices.iter().enumerate() {
            let is_chosen = self.app.focus == first + at;
            let mark = self.style(self.theme.accent).bold();
            self.text(x, y, 1, if is_chosen { "▸" } else { " " }, mark);
            x = self.button(x + 1, y, key, label, *action);
            self.text(x, y, 1, if is_chosen { "◂" } else { " " }, mark);
            x += 3;
        }
    }

    // ---- Help ----

    fn help(&mut self, area: Rect) {
        use say::{help, keys};
        const KEYS: u16 = 10;
        let (space, choose) = (keys::space(), format!("↑ ↓ {}", keys::enter()));
        let music = [
            (space, help::play()),
            ("n  b", help::skip()),
            ("←  →", help::seek()),
            ("+  -", help::volume()),
            ("s  r", help::shuffle()),
            ("/", help::search()),
            (&*choose, help::choose()),
            ("p", help::play_all()),
            ("f", help::follow()),
            ("v  a", help::like()),
            ("V  A", help::like_playing()),
            ("c  e", help::playlists()),
            ("x z J K", help::take_out()),
        ];
        let app = [
            ("1 2 3 4", help::tabs()),
            ("i  o", help::sign_in()),
            (",", help::settings()),
            ("m", help::player()),
            ("C", help::cover()),
            ("t  L", help::looks()),
            ("u", help::update()),
            ("w", help::browser()),
            ("d", help::leave()),
            ("q", help::quit()),
            ("F1 – F4", help::function_keys()),
            ("F7 F8 F9", help::music_keys()),
        ];
        let theme = self.theme;
        let keys = music.iter().chain(&app).map(|(key, _)| key.width() as u16 + 1).max().unwrap_or(KEYS).max(KEYS);
        let columns = |rows: &[(&str, &str)]| {
            keys + rows.iter().map(|(_, meaning)| meaning.width() as u16).max().unwrap_or_default()
        };
        // Beside each other if there is enough room, or else below each other.
        let second = columns(&music).max(34) + 2;
        let wide = (second + columns(&app) + EDGES).max(78);
        let is_wide = area.width >= wide;
        let rows = if is_wide { music.len().max(app.len()) } else { music.len() + app.len() } as u16;
        let width = if is_wide { wide } else { (columns(&music).max(columns(&app)) + EDGES).max(46) };
        let inner = self.dialog(area, width, rows + 8, say::header::help());
        let columns = match is_wide {
            true => [(&music[..], 0, 0), (&app[..], second, 0)],
            false => [(&music[..], 0, 0), (&app[..], 0, music.len())],
        };
        for (rows, left, top) in columns {
            for (at, (key, meaning)) in rows.iter().enumerate() {
                let y = inner.y + 1 + (top + at) as u16;
                if y + 1 < inner.bottom() {
                    self.text(inner.x + left, y, keys, *key, self.style(theme.display).bold());
                    let width = inner.width.saturating_sub(left + keys);
                    self.text(inner.x + left + keys, y, width, *meaning, self.style(theme.text));
                }
            }
        }
        // In a small window, the keys matter more.
        if inner.height >= rows + 4 {
            self.centered(inner, inner.bottom() - 3, help::note(), self.style(theme.detail));
            let version = concat!("ytmcli ", env!("CARGO_PKG_VERSION"), " · ");
            let (credit, rest) = (format!("{} ", say::lists::made_by()), format!(" · {}", help::unofficial()));
            let width = [version, &credit, AUTHOR, &rest].map(UnicodeWidthStr::width).iter().sum::<usize>() as u16;
            let (x, y) = (inner.x + inner.width.saturating_sub(width) / 2, inner.bottom() - 2);
            let style = self.style(theme.muted);
            let x = self.text(x, y, inner.width, version, style);
            let x = self.credit(x, y, &credit, style);
            self.text(x, y, inner.right().saturating_sub(x), rest, style);
        }
    }

    // ---- Dialogs ----

    fn sign_out(&mut self, area: Rect) {
        let (question, about) = (say::sign_out::question(), say::sign_out::about());
        let inner = self.dialog(area, width_for(52, &[question, about]), 8, say::header::sign_out());
        let theme = self.theme;
        self.centered(inner, inner.y + 1, question, self.style(theme.text).bold());
        self.centered(inner, inner.y + 2, about, self.style(theme.muted));
        let buttons = [("y", say::header::sign_out(), Action::SignOut), cancel()];
        self.choices(inner, inner.y + 4, &buttons);
    }

    fn keychain(&mut self, area: Rect, sign_in: bool) {
        const WIDTH: u16 = 64;
        let theme = self.theme;
        let question = say::keychain::question();
        let width = width_for(WIDTH, &[question]).min(area.width);
        let abouts = places().map(|(_, about)| wrap(about, usize::from(width.saturating_sub(EDGES + 4))));
        let rows = abouts.iter().map(|about| about.len() as u16 + 2).sum::<u16>();
        let inner = self.dialog(area, width, rows + 7, say::keychain::title());
        self.centered(inner, inner.y + 1, question, self.style(theme.text).bold());
        let mut y = inner.y + 3;
        for (at, ((name, _), about)) in places().into_iter().zip(&abouts).enumerate() {
            let height = about.len() as u16 + 1;
            let place = Rect { y, height, ..inner }.intersection(inner);
            let (key, note) = [("1", say::keychain::recommended()), ("2", "")][at];
            if place.height == height {
                self.entry(place, at, [key, name, note], about, Action::KeepSignIn { in_keychain: at == 1 });
            }
            y += height + 1;
        }
        if inner.height >= rows + 5 {
            let is_change = (self.app.focus == 1) != self.app.settings.keychain && self.app.focus < 2;
            let note = match (is_change, sign_in) {
                (true, true) => say::keychain::stops_and_opens(),
                (true, false) => say::keychain::stops(),
                (false, true) => say::keychain::enter_opens(),
                (false, false) => say::keychain::enter_keeps(),
            };
            self.centered(inner, inner.bottom() - 1, note, self.style(theme.muted));
        }
    }

    /// The same with some lines that explain it.
    fn entry(&mut self, place: Rect, at: usize, words: [&str; 3], about: &[String], action: Action) {
        self.choice(Rect { height: 1, ..place }, at, words, action);
        for (row, line) in (1..).zip(about) {
            let style = self.style(self.theme.muted);
            self.text(place.x + 4, place.y + row, place.width.saturating_sub(4), line.as_str(), style);
        }
        self.target(place, TargetKind::Button(action));
    }

    /// A row that can be chosen: its key, its name and a value.
    fn choice(&mut self, place: Rect, at: usize, [key, name, value]: [&str; 3], action: Action) {
        if place.is_empty() {
            return;
        }
        let theme = self.theme;
        let is_chosen = self.app.focus == at;
        let back = if is_chosen || self.is_hovered(place) { theme.selection } else { theme.panel };
        self.fill(place, back);
        let x = self.text(place.x, place.y, 2, if is_chosen { "▸ " } else { "  " }, self.style(theme.accent).bold());
        let x = self.text(x, place.y, 2, format!("{key} "), self.style(theme.display).bold());
        let width = value.width() as u16;
        let room = place.right().saturating_sub(x + width + 2);
        self.text(x, place.y, room, name, self.style(theme.text).bold());
        self.text(place.right().saturating_sub(width + 1), place.y, width, value, self.style(theme.good).bold());
        self.target(place, TargetKind::Button(action));
    }

    /// The key, the name, the value and an explanation of a setting.
    fn setting(&self, settings: &Settings, action: Action) -> (&'static str, String, String, String) {
        use say::settings as words;
        let on = |is_on| if is_on { words::on() } else { words::off() };
        let updates = |updates| match updates {
            Updates::Ask => words::updates_ask(),
            Updates::Automatic => words::updates_automatic(),
            Updates::Off => words::off(),
        };
        let (key, name, value, about) = match action {
            Action::NextMachine => ("m", words::player(), settings.machine.name(), words::player_about().into()),
            Action::Themes => {
                ("t", words::theme(), &*self.theme.name, words::theme_about("ytm themes new \"My theme\""))
            }
            Action::Languages => {
                let language = self.app.languages.entries.iter().find(|entry| entry.id == settings.language);
                let value = language.map_or(words::automatic(), |entry| &entry.item.name);
                ("l", words::language(), value, words::language_about("ytm languages new de"))
            }
            Action::SharpCovers => {
                ("c", words::sharp_covers(), on(!settings.coarse_covers), words::sharp_covers_about(words::off()))
            }
            Action::NextUpdates => {
                let about = match self.app.can_update {
                    true => words::updates_about(updates(Updates::Ask), updates(Updates::Automatic), words::off()),
                    false => words::updates_impossible().into(),
                };
                ("u", words::updates(), updates(settings.updates), about)
            }
            Action::Opening => ("o", words::opening(), on(!settings.skip_opening), words::opening_about().into()),
            _ => ("k", words::sign_in(), places()[usize::from(settings.keychain)].0, words::sign_in_about().into()),
        };
        // Whoever has chosen a language by mistake has to find this one again.
        let is_foreign = action == Action::Languages && name != "Language";
        let name = if is_foreign { format!("{name} · Language") } else { name.into() };
        (key, name, value.to_uppercase(), about)
    }

    fn settings(&mut self, area: Rect) {
        const WIDTH: u16 = 64;
        let theme = self.theme;
        let settings = self.app.settings.clone();
        let actions = self.app.choices(Overlay::Settings);
        let rows: Vec<_> = actions.iter().map(|action| self.setting(&settings, *action)).collect();
        let width = rows.iter().map(|(_, name, value, _)| (name.width() + value.width()) as u16 + 13 + EDGES).max();
        let width = width_for(WIDTH, &[say::settings::keys()]).max(width.unwrap_or_default()).min(area.width);
        let abouts: Vec<_> =
            rows.iter().map(|(.., about)| wrap(about, usize::from(width.saturating_sub(EDGES + 4)))).collect();
        // As high as the longest explanation needs it, so that the dialog stays where it is.
        let longest = abouts.iter().map(Vec::len).max().unwrap_or_default() as u16;
        let inner = self.dialog(area, width, rows.len() as u16 + longest + 6, say::header::settings());
        for (at, ((key, name, value, _), action)) in rows.iter().zip(&actions).enumerate() {
            let place = Rect { y: inner.y + 1 + at as u16, height: 1, ..inner }.intersection(inner);
            self.choice(place, at, [key, name, &format!("‹ {value} ›")], *action);
        }
        let below = inner.y + rows.len() as u16 + 2;
        for (y, line) in (below..inner.bottom()).zip(abouts.get(self.app.focus).into_iter().flatten()) {
            self.text(inner.x + 4, y, inner.width.saturating_sub(4), line.as_str(), self.style(theme.muted));
        }
        if below + longest + 1 < inner.bottom() {
            self.centered(inner, inner.bottom() - 1, say::settings::keys(), self.style(theme.muted));
        }
    }

    fn update(&mut self, area: Rect) {
        let theme = self.theme;
        let own = say::update::about(VERSION);
        let buttons = [("u", say::update::now(), Action::Install), ("l", say::update::later(), Action::Later)];
        let always = say::update::always();
        let width = width_for(58, &[&own, say::update::restarts(), &format!("▸ a [■] {always}")]);
        let width = width.max(buttons_width(&buttons) + EDGES);
        let inner = self.dialog(area, width, 11, say::header::update());
        match self.app.update.clone() {
            Update::Installing { version, percent } => {
                let text = match percent {
                    100 => say::update::unpacking(version),
                    _ => say::update::downloading(version),
                };
                self.centered(inner, inner.y + 1, &text, self.style(theme.text).bold());
                let bar = inner.width.saturating_sub(6);
                let lit = bar * u16::from(percent.min(100)) / 100;
                for at in 0..bar {
                    let color = if at < lit { theme.blend(f64::from(at) / f64::from(bar)) } else { theme.line };
                    self.text(inner.x + at, inner.y + 3, 1, "■", self.style(color));
                }
                self.text(inner.x + bar + 1, inner.y + 3, 5, format!("{percent:>3}%"), self.style(theme.display));
                self.centered(inner, inner.y + 5, say::update::restarts(), self.style(theme.muted));
                self.choices(inner, inner.y + 7, &[(say::keys::esc(), say::update::hide(), Action::Close)]);
            }
            Update::Available(version) | Update::Installed(version) => {
                let news = say::update::news(version);
                self.centered(inner, inner.y + 1, &news, self.style(theme.display).bold());
                self.centered(inner, inner.y + 2, &own, self.style(theme.muted));
                self.choices(inner, inner.y + 4, &buttons);
                let is_automatic = self.app.settings.updates == Updates::Automatic;
                let is_chosen = self.app.focus == 2;
                let line = Line::from(vec![
                    Span::styled(if is_chosen { "▸ " } else { "  " }, self.style(theme.accent).bold()),
                    Span::styled("a ", self.style(theme.display).bold()),
                    Span::styled(if is_automatic { "[■] " } else { "[ ] " }, theme.good),
                    Span::styled(always, theme.text),
                ]);
                let width = line.width() as u16;
                let place =
                    Rect { x: inner.x + inner.width.saturating_sub(width) / 2, y: inner.y + 6, width, height: 1 };
                self.text(place.x, place.y, width, line, Style::new());
                self.target(place, TargetKind::Button(Action::AlwaysInstall));
            }
            Update::None => {}
        }
    }
}
