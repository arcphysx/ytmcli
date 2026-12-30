//! The dialogs that change playlists.

use super::{
    Canvas, Role, cell, cut_end, cut_start,
    dialogs::{buttons_width, cancel, width_for},
};
use crate::{
    app::{Action, TargetKind},
    language::say,
};
use ratatui::{layout::Rect, style::Style};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::Visibility;

impl Canvas<'_> {
    /// Where to put a song.
    pub(super) fn add_to(&mut self, area: Rect) {
        let theme = self.theme;
        let rows = self.app.desk.choices.as_ref().map(|choices| {
            let rows = choices.items.iter();
            rows.map(|choice| (choice.playlist.clone(), choice.has_song)).collect::<Vec<_>>()
        });
        let count = rows.as_ref().map_or(1, Vec::len).max(1) as u16;
        let height = (count + 8).min(area.height.saturating_sub(2)).min(20);
        let inner = self.dialog(area, 60, height, say::playlists::add_title());
        if inner.height < 6 {
            return;
        }
        let title = self.app.desk.song.as_ref().map(|song| song.title.clone()).unwrap_or_default();
        self.centered(inner, inner.y + 1, &title, self.style(theme.text).bold());
        let list = Rect { y: inner.y + 3, height: inner.height - 5, ..inner };
        match rows {
            None => {
                let text = format!("{} {}", self.spinner(), say::playlists::looking());
                self.centered(list, list.y, &text, self.style(theme.display));
            }
            Some(rows) if rows.is_empty() => {
                self.centered(list, list.y, say::lists::no_playlists(), self.style(theme.muted));
            }
            Some(rows) => {
                self.rows(
                    list,
                    rows.len(),
                    |app| app.desk.choices.as_mut().map(|list| (&mut list.offset, list.selected)),
                    |at, width| {
                        let (playlist, has_song) = &rows[at];
                        let there = format!("✓ {}", say::playlists::in_there());
                        let detail = if *has_song { &there } else { &playlist.detail };
                        let detail = cut_end(detail, 20);
                        let title = width.saturating_sub(detail.width() as u16 + 1);
                        let role = if *has_song { Role::Quiet } else { Role::Main };
                        vec![(cell(&format!(" {}", playlist.title), title), role), (detail, Role::Detail)]
                    },
                );
            }
        }
        // The list has its own mark, so none of these is chosen.
        let (new, cancel) = (("c", say::lists::new_playlist()), (say::keys::esc(), say::dialogs::cancel()));
        let width = [new, cancel].iter().map(|(key, label)| (key.width() + label.width()) as u16 + 3).sum::<u16>() + 2;
        let (x, y) = (inner.x + inner.width.saturating_sub(width) / 2, inner.bottom() - 1);
        let x = self.button(x, y, new.0, new.1, Action::NewPlaylist) + 2;
        self.button(x, y, cancel.0, cancel.1, Action::Close);
    }

    /// Asks for the name of a playlist.
    pub(super) fn name(&mut self, area: Rect) {
        use say::playlists as words;
        let theme = self.theme;
        let desk = &self.app.desk;
        let is_new = desk.playlist.id.is_empty();
        let (about, more) = match (&desk.song, is_new) {
            (Some(song), true) => (words::first_song(&song.title), words::only_you()),
            (None, true) => (words::only_you().into(), ""),
            (_, false) => (words::until_now(&desk.playlist.title), ""),
        };
        let (before, after) = desk.name.parts();
        let (heading, button) = match is_new {
            true => (say::lists::new_playlist(), words::create()),
            false => (words::rename(), words::rename()),
        };
        let extra = u16::from(!more.is_empty());
        let inner = self.dialog(area, width_for(60, &[words::only_you()]), 9 + extra, heading);
        if inner.height < 7 + extra {
            return;
        }
        self.centered(inner, inner.y + 1, &about, self.style(theme.muted));
        self.centered(inner, inner.y + 2, more, self.style(theme.muted));
        let field = Rect { y: inner.y + 3 + extra, height: 1, ..inner };
        self.fill(field, theme.hover);
        let x =
            self.text(field.x, field.y, field.width, format!(" {}  ", words::name()), self.style(theme.display).bold());
        let before = cut_start(&before, field.right().saturating_sub(x + 1));
        let x = self.text(x, field.y, field.right().saturating_sub(x), before, self.style(theme.text));
        self.text(x, field.y, field.right().saturating_sub(x), after, self.style(theme.text));
        if x < field.right() {
            let cursor = Style::new().fg(theme.background).bg(theme.accent);
            self.buffer.set_style(Rect { x, width: 1, ..field }, cursor);
        }
        self.choices(inner, field.y + 2, &[(say::keys::enter(), button, Action::SaveName), cancel()]);
    }

    /// What can be changed about a playlist.
    pub(super) fn playlist(&mut self, area: Rect) {
        use say::playlists as words;
        let audiences = [
            ("1", words::nobody(), Visibility::Private),
            ("2", words::link(), Visibility::Unlisted),
            ("3", words::everyone(), Visibility::Public),
        ];
        let buttons = [
            ("n", words::rename(), Action::Rename),
            ("x", words::delete(), Action::AskDelete),
            (say::keys::esc(), say::dialogs::close(), Action::Close),
        ];
        let theme = self.theme;
        let inner = self.dialog(area, buttons_width(&buttons).saturating_add(6).max(60), 11, words::change_title());
        if inner.height < 9 {
            return;
        }
        let title = self.app.desk.playlist.title.clone();
        self.centered(inner, inner.y + 1, &words::who(title), self.style(theme.text).bold());
        for (at, (key, name, visibility)) in audiences.into_iter().enumerate() {
            let place = Rect { y: inner.y + 3 + at as u16, height: 1, ..inner };
            let is_chosen = self.app.focus == at;
            let is_now = self.app.desk.visibility == Some(visibility);
            let back = if is_chosen || self.is_hovered(place) { theme.selection } else { theme.panel };
            self.fill(place, back);
            let x =
                self.text(place.x, place.y, 2, if is_chosen { "▸ " } else { "  " }, self.style(theme.accent).bold());
            let x = self.text(x, place.y, 2, format!("{key} "), self.style(theme.display).bold());
            self.text(x, place.y, place.right().saturating_sub(x), name, self.style(theme.text));
            if is_now {
                let width = words::now().width() as u16 + 1;
                self.text(place.right() - width, place.y, width, words::now(), self.style(theme.good).bold());
            }
            self.target(place, TargetKind::Button(Action::ShowTo(visibility)));
        }
        self.choices_from(inner, inner.y + 7, audiences.len(), &buttons);
    }

    pub(super) fn delete(&mut self, area: Rect) {
        use say::playlists as words;
        let theme = self.theme;
        let desk = &self.app.desk;
        let title = &desk.playlist.title;
        let (button, question, about) = match desk.visibility {
            Some(_) => (words::delete(), words::delete_question(title), words::delete_about()),
            None => (words::leave(), words::leave_question(title), words::leave_about()),
        };
        let inner = self.dialog(area, width_for(60, &[about]), 8, button);
        self.centered(inner, inner.y + 1, &question, self.style(theme.text).bold());
        self.centered(inner, inner.y + 2, about, self.style(theme.muted));
        self.choices(inner, inner.y + 4, &[("y", button, Action::Delete), cancel()]);
    }
}
