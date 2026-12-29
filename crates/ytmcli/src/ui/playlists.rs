//! The dialogs that change playlists.

use super::{Canvas, Role, cell, cut_end, cut_start};
use crate::app::{Action, TargetKind};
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
        let inner = self.dialog(area, 60, height, "ADD TO PLAYLIST");
        if inner.height < 6 {
            return;
        }
        let title = self.app.desk.song.as_ref().map(|song| song.title.clone()).unwrap_or_default();
        self.centered(inner, inner.y + 1, &title, self.style(theme.text).bold());
        let list = Rect { y: inner.y + 3, height: inner.height - 5, ..inner };
        match rows {
            None => {
                let text = format!("{} Looking for your playlists…", self.spinner());
                self.centered(list, list.y, &text, self.style(theme.display));
            }
            Some(rows) if rows.is_empty() => {
                self.centered(list, list.y, "You have no playlists yet.", self.style(theme.muted));
            }
            Some(rows) => {
                self.rows(
                    list,
                    rows.len(),
                    |app| app.desk.choices.as_mut().map(|list| (&mut list.offset, list.selected)),
                    |at, width| {
                        let (playlist, has_song) = &rows[at];
                        let detail = if *has_song { "✓ in there" } else { &playlist.detail };
                        let detail = cut_end(detail, 16);
                        let title = width.saturating_sub(detail.width() as u16 + 1);
                        let role = if *has_song { Role::Quiet } else { Role::Main };
                        vec![(cell(&format!(" {}", playlist.title), title), role), (detail, Role::Detail)]
                    },
                );
            }
        }
        // The list has its own mark, so none of these is chosen.
        let (new, cancel) = (("c", "NEW PLAYLIST"), ("esc", "CANCEL"));
        let width = [new, cancel].iter().map(|(key, label)| (key.width() + label.width()) as u16 + 3).sum::<u16>() + 2;
        let (x, y) = (inner.x + inner.width.saturating_sub(width) / 2, inner.bottom() - 1);
        let x = self.button(x, y, new.0, new.1, Action::NewPlaylist) + 2;
        self.button(x, y, cancel.0, cancel.1, Action::Close);
    }

    /// Asks for the name of a playlist.
    pub(super) fn name(&mut self, area: Rect) {
        const ONLY_YOU: &str = "Only you will see it. You can change that later.";
        let theme = self.theme;
        let desk = &self.app.desk;
        let is_new = desk.playlist.id.is_empty();
        let (about, more) = match (&desk.song, is_new) {
            (Some(song), true) => (format!("\"{}\" will be its first song.", song.title), ONLY_YOU),
            (None, true) => (ONLY_YOU.into(), ""),
            (_, false) => (format!("Until now: {}", desk.playlist.title), ""),
        };
        let (before, after) = desk.name.parts();
        let (heading, button) = if is_new { ("NEW PLAYLIST", "CREATE") } else { ("RENAME", "RENAME") };
        let extra = u16::from(!more.is_empty());
        let inner = self.dialog(area, 60, 9 + extra, heading);
        if inner.height < 7 + extra {
            return;
        }
        self.centered(inner, inner.y + 1, &about, self.style(theme.muted));
        self.centered(inner, inner.y + 2, more, self.style(theme.muted));
        let field = Rect { y: inner.y + 3 + extra, height: 1, ..inner };
        self.fill(field, theme.hover);
        let x = self.text(field.x, field.y, 7, " Name  ", self.style(theme.display).bold());
        let before = cut_start(&before, field.right().saturating_sub(x + 1));
        let x = self.text(x, field.y, field.right().saturating_sub(x), before, self.style(theme.text));
        self.text(x, field.y, field.right().saturating_sub(x), after, self.style(theme.text));
        if x < field.right() {
            let cursor = Style::new().fg(theme.background).bg(theme.accent);
            self.buffer.set_style(Rect { x, width: 1, ..field }, cursor);
        }
        self.choices(inner, field.y + 2, &[("enter", button, Action::SaveName), ("esc", "CANCEL", Action::Close)]);
    }

    /// What can be changed about a playlist.
    pub(super) fn playlist(&mut self, area: Rect) {
        const AUDIENCES: [(&str, &str, Visibility); 3] = [
            ("1", "Only you", Visibility::Private),
            ("2", "Everyone who has the link", Visibility::Unlisted),
            ("3", "Everyone", Visibility::Public),
        ];
        let theme = self.theme;
        let inner = self.dialog(area, 60, 11, "CHANGE PLAYLIST");
        if inner.height < 9 {
            return;
        }
        let title = self.app.desk.playlist.title.clone();
        self.centered(inner, inner.y + 1, &format!("Who can see {title}?"), self.style(theme.text).bold());
        for (at, (key, name, visibility)) in AUDIENCES.into_iter().enumerate() {
            let place = Rect { y: inner.y + 3 + at as u16, height: 1, ..inner };
            let is_chosen = self.app.focus == at;
            let is_now = self.app.desk.visibility == Some(visibility);
            let back = if is_chosen || self.is_hovered(place) { theme.selection } else { theme.panel };
            self.fill(place, back);
            let x =
                self.text(place.x, place.y, 2, if is_chosen { "▸ " } else { "  " }, self.style(theme.accent).bold());
            let x = self.text(x, place.y, 2, format!("{key} "), self.style(theme.display).bold());
            self.text(x, place.y, 30, name, self.style(theme.text));
            if is_now {
                self.text(place.right() - 4, place.y, 4, "NOW", self.style(theme.good).bold());
            }
            self.target(place, TargetKind::Button(Action::ShowTo(visibility)));
        }
        let buttons =
            [("n", "RENAME", Action::Rename), ("x", "DELETE", Action::AskDelete), ("esc", "CLOSE", Action::Close)];
        self.choices_from(inner, inner.y + 7, AUDIENCES.len(), &buttons);
    }

    pub(super) fn delete(&mut self, area: Rect) {
        let theme = self.theme;
        let desk = &self.app.desk;
        let title = &desk.playlist.title;
        let (heading, question, about, button) = match desk.visibility {
            Some(_) => {
                ("DELETE", format!("Delete {title}?"), "This can't be undone. The songs themselves stay.", "DELETE")
            }
            None => (
                "TAKE OUT",
                format!("Take {title} out of your library?"),
                "It belongs to someone else and stays on YouTube Music.",
                "TAKE OUT",
            ),
        };
        let inner = self.dialog(area, 60, 8, heading);
        self.centered(inner, inner.y + 1, &question, self.style(theme.text).bold());
        self.centered(inner, inner.y + 2, about, self.style(theme.muted));
        self.choices(inner, inner.y + 4, &[("y", button, Action::Delete), ("esc", "CANCEL", Action::Close)]);
    }
}
