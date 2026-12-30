//! Everything that opens in front of the player.

use super::{AUTHOR, Canvas};
use crate::{
    app::{Action, Overlay, TargetKind, Update},
    settings::{PLACES, Updates},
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
            Overlay::Themes => {}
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
        let inner = self.panel(place, Line::styled(format!(" {title} "), self.style(self.theme.accent).bold()));
        Rect { x: inner.x + 2, width: inner.width.saturating_sub(4), ..inner }
    }

    /// The dialog's buttons side by side. The chosen one has marks.
    pub(super) fn choices(&mut self, area: Rect, y: u16, choices: &[(&str, &str, Action)]) {
        self.choices_from(area, y, 0, choices);
    }

    /// The same for a dialog that has something else to choose before its buttons.
    pub(super) fn choices_from(&mut self, area: Rect, y: u16, first: usize, choices: &[(&str, &str, Action)]) {
        let width: u16 = choices.iter().map(|(key, label, _)| (key.width() + label.width()) as u16 + 7).sum();
        let mut x = area.x + area.width.saturating_sub(width) / 2;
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
        const MUSIC: &[(&str, &str)] = &[
            ("space", "play or pause"),
            ("n  b", "next, previous song"),
            ("←  →", "10 seconds back, forward"),
            ("+  -", "volume"),
            ("s  r", "shuffle, repeat"),
            ("/", "search"),
            ("↑ ↓ enter", "choose and play"),
            ("p", "play a whole playlist"),
            ("f", "lyrics: follow the music"),
            ("v  a", "like, add to a playlist"),
            ("V  A", "the same for what plays"),
            ("c  e", "new playlist, change one"),
            ("x z J K", "take out, put back, move"),
        ];
        const APP: &[(&str, &str)] = &[
            ("1 2 3 4", "search to lyrics"),
            ("i  o", "sign in, sign out"),
            (",", "settings"),
            ("m", "another player on top"),
            ("C", "the cover of the album"),
            ("t", "themes"),
            ("u", "update ytmcli"),
            ("w", "YouTube Music in a browser"),
            ("d", "leave, music keeps playing"),
            ("q", "stop the music and quit"),
            ("F1 – F4", "the tabs, while typing too"),
            ("F7 F8 F9", "back, play, next"),
        ];
        let theme = self.theme;
        let is_wide = area.width >= 78;
        let rows = if is_wide { MUSIC.len().max(APP.len()) } else { MUSIC.len() + APP.len() } as u16;
        let inner = self.dialog(area, if is_wide { 78 } else { 46 }, rows + 8, "HELP");
        let columns = if is_wide { [(MUSIC, 0, 0), (APP, 36, 0)] } else { [(MUSIC, 0, 0), (APP, 0, MUSIC.len())] };
        for (keys, left, top) in columns {
            for (at, (key, meaning)) in keys.iter().enumerate() {
                let y = inner.y + 1 + (top + at) as u16;
                if y + 1 < inner.bottom() {
                    self.text(inner.x + left, y, 10, *key, self.style(theme.display).bold());
                    let width = inner.width.saturating_sub(left + 10);
                    self.text(inner.x + left + 10, y, width, *meaning, self.style(theme.text));
                }
            }
        }
        // In a small window, the keys matter more.
        if inner.height >= rows + 4 {
            let note = "The media keys and the mouse work too.";
            self.centered(inner, inner.bottom() - 3, note, self.style(theme.detail));
            let (version, credit) = (concat!("ytmcli ", env!("CARGO_PKG_VERSION"), ", "), "made by ");
            let rest = ". Not affiliated with YouTube.";
            let width = [version, credit, AUTHOR, rest].map(UnicodeWidthStr::width).iter().sum::<usize>() as u16;
            let (x, y) = (inner.x + inner.width.saturating_sub(width) / 2, inner.bottom() - 2);
            let style = self.style(theme.muted);
            let x = self.text(x, y, inner.width, version, style);
            let x = self.credit(x, y, credit, style);
            self.text(x, y, inner.right().saturating_sub(x), rest, style);
        }
    }

    // ---- Dialogs ----

    fn sign_out(&mut self, area: Rect) {
        let inner = self.dialog(area, 52, 8, "SIGN OUT");
        let theme = self.theme;
        self.centered(inner, inner.y + 1, "Sign out of your Google account?", self.style(theme.text).bold());
        self.centered(inner, inner.y + 2, "ytmcli forgets it and the music stops.", self.style(theme.muted));
        self.choices(inner, inner.y + 4, &[("y", "SIGN OUT", Action::SignOut), ("esc", "CANCEL", Action::Close)]);
    }

    fn keychain(&mut self, area: Rect, sign_in: bool) {
        let inner = self.dialog(area, 64, 15, "YOUR SIGN-IN");
        let theme = self.theme;
        let question = "Where should ytmcli keep your Google sign-in?";
        self.centered(inner, inner.y + 1, question, self.style(theme.text).bold());
        for (at, (name, about)) in PLACES.into_iter().enumerate() {
            let place = Rect { y: inner.y + 3 + at as u16 * 4, height: 3, ..inner }.intersection(inner);
            let (key, note) = [("1", "RECOMMENDED"), ("2", "")][at];
            self.entry(place, at, [key, name, note], about, Action::KeepSignIn { in_keychain: at == 1 });
        }
        if inner.height >= 13 {
            let is_change = (self.app.focus == 1) != self.app.settings.keychain && self.app.focus < 2;
            let note = match (is_change, sign_in) {
                (true, true) => "This stops the music and opens the sign-in window.",
                (true, false) => "This stops the music and empties the queue.",
                (false, true) => "enter opens the sign-in window, esc cancels",
                (false, false) => "enter keeps it this way, esc cancels",
            };
            self.centered(inner, inner.bottom() - 1, note, self.style(theme.muted));
        }
    }

    /// The same with two lines that explain it.
    fn entry(&mut self, place: Rect, at: usize, words: [&str; 3], about: [&str; 2], action: Action) {
        if place.height < 3 {
            return;
        }
        self.choice(Rect { height: 1, ..place }, at, words, action);
        for (row, line) in about.into_iter().enumerate() {
            self.text(place.x + 4, place.y + 1 + row as u16, place.width - 4, line, self.style(self.theme.muted));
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
        self.text(x, place.y, 30, name, self.style(theme.text).bold());
        let width = value.width() as u16;
        self.text(place.right().saturating_sub(width + 1), place.y, width, value, self.style(theme.good).bold());
        self.target(place, TargetKind::Button(action));
    }

    fn settings(&mut self, area: Rect) {
        let theme = self.theme;
        let settings = self.app.settings.clone();
        let rows = self.app.choices(Overlay::Settings);
        let inner = self.dialog(area, 64, rows.len() as u16 + 8, "SETTINGS");
        let on = |is_on| if is_on { "ON" } else { "OFF" }.to_owned();
        let mut about = [""; 2];
        for (at, action) in rows.iter().enumerate() {
            let place = Rect { y: inner.y + 1 + at as u16, height: 1, ..inner }.intersection(inner);
            let (key, name, value, explanation) = match action {
                Action::NextMachine => (
                    "m",
                    "Player",
                    settings.machine.name().to_owned(),
                    ["What plays the music at the top left. A click on its", "name changes it too."],
                ),
                Action::Themes => (
                    "t",
                    "Theme",
                    theme.name.to_uppercase(),
                    ["The colours of everything. You can also make your own:", "ytm themes new \"My theme\""],
                ),
                Action::SharpCovers => (
                    "c",
                    "Sharp covers",
                    on(!settings.coarse_covers),
                    ["Shows albums as real pictures, which your terminal", "can do. OFF draws them with characters."],
                ),
                Action::NextUpdates => (
                    "u",
                    "New versions",
                    match settings.updates {
                        Updates::Ask => "ASK ME",
                        Updates::Automatic => "AUTOMATIC",
                        Updates::Off => "OFF",
                    }
                    .into(),
                    match self.app.can_update {
                        true => [
                            "ASK ME shows a question, AUTOMATIC installs them",
                            "in the background, OFF never looks for them.",
                        ],
                        false => [
                            "This copy was built from its source and can't",
                            "replace itself. This is for installed copies.",
                        ],
                    },
                ),
                Action::Opening => (
                    "o",
                    "Opening animation",
                    on(!settings.skip_opening),
                    ["Plays while ytmcli starts. Any key skips it.", ""],
                ),
                _ => (
                    "k",
                    "Google sign-in",
                    PLACES[usize::from(settings.keychain)].0.to_uppercase(),
                    ["Where ytmcli keeps your Google sign-in on this Mac.", "After a change, you sign in once more."],
                ),
            };
            if self.app.focus == at {
                about = explanation;
            }
            self.choice(place, at, [key, name, &format!("‹ {value} ›")], *action);
        }
        let below = inner.y + rows.len() as u16 + 2;
        for (y, line) in (below..inner.bottom()).zip(about) {
            self.text(inner.x + 4, y, inner.width.saturating_sub(4), line, self.style(theme.muted));
        }
        if below + 3 < inner.bottom() {
            self.centered(inner, inner.bottom() - 1, "enter changes, esc closes", self.style(theme.muted));
        }
    }

    fn update(&mut self, area: Rect) {
        let theme = self.theme;
        let inner = self.dialog(area, 58, 11, "UPDATE");
        match self.app.update.clone() {
            Update::Installing { version, percent } => {
                let text = match percent {
                    100 => format!("Unpacking version {version}…"),
                    _ => format!("Downloading version {version}…"),
                };
                self.centered(inner, inner.y + 1, &text, self.style(theme.text).bold());
                let bar = inner.width.saturating_sub(6);
                let lit = bar * u16::from(percent.min(100)) / 100;
                for at in 0..bar {
                    let color = if at < lit { theme.blend(f64::from(at) / f64::from(bar)) } else { theme.line };
                    self.text(inner.x + at, inner.y + 3, 1, "■", self.style(color));
                }
                self.text(inner.x + bar + 1, inner.y + 3, 5, format!("{percent:>3}%"), self.style(theme.display));
                self.centered(
                    inner,
                    inner.y + 5,
                    "ytmcli restarts by itself when it is done.",
                    self.style(theme.muted),
                );
                self.choices(inner, inner.y + 7, &[("esc", "HIDE", Action::Close)]);
            }
            Update::Available(version) | Update::Installed(version) => {
                let news = format!("Version {version} is here!");
                self.centered(inner, inner.y + 1, &news, self.style(theme.display).bold());
                let own = format!("You have {VERSION}. Everything installs by itself.");
                self.centered(inner, inner.y + 2, &own, self.style(theme.muted));
                self.choices(
                    inner,
                    inner.y + 4,
                    &[("u", "UPDATE NOW", Action::Install), ("l", "LATER", Action::Later)],
                );
                let is_automatic = self.app.settings.updates == Updates::Automatic;
                let is_chosen = self.app.focus == 2;
                let line = Line::from(vec![
                    Span::styled(if is_chosen { "▸ " } else { "  " }, self.style(theme.accent).bold()),
                    Span::styled("a ", self.style(theme.display).bold()),
                    Span::styled(if is_automatic { "[■] " } else { "[ ] " }, theme.good),
                    Span::styled("Install new versions automatically", theme.text),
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
