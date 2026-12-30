//! The list of languages. The screen already speaks the selected one.

use super::{Canvas, Role, cell};
use crate::language::say;
use ratatui::{layout::Rect, text::Line};

impl Canvas<'_> {
    /// Fills the place of the other lists.
    pub(super) fn language_list(&mut self, area: Rect) {
        const NAME: u16 = 26;
        const OWN: u16 = 12;
        let theme = self.theme;
        let title = format!(" {} ", say::lists::languages());
        let frame = self.panel(area, Line::styled(title, self.style(theme.accent).bold()));
        let inner = Rect { x: frame.x + 1, width: frame.width - 2, ..frame };
        let mut rows = vec![(say::lists::automatic().to_owned(), say::lists::automatic_about().to_owned(), None)];
        rows.extend(self.app.languages.entries.iter().map(|entry| {
            let language = &entry.item;
            let share = match entry.file {
                Some(_) => say::lists::yours().to_owned(),
                None if language.share() < 98 => format!("{}%", language.share()),
                None => String::new(),
            };
            (language.name.clone(), language.english.clone(), Some((language.translators.join(", "), share)))
        }));
        let has_hint = usize::from(inner.height) > rows.len() + 1;
        let list = Rect { height: inner.height - u16::from(has_hint), ..inner };
        self.rows(
            list,
            rows.len(),
            |app| Some((&mut app.language_list.offset, app.language_list.selected)),
            |at, width| {
                let (name, english, more) = &rows[at];
                let (names, share) = more.clone().unwrap_or_default();
                let author = match (more.is_some(), names.is_empty()) {
                    (true, true) => say::lists::unchecked().to_owned(),
                    (true, false) => say::lists::author(names),
                    (false, _) => String::new(),
                };
                let rest = width.saturating_sub(NAME + OWN);
                let about = if more.is_some() { rest.min(NAME) } else { rest };
                vec![
                    (cell(&format!(" {name}"), NAME), Role::Main),
                    (cell(english, about), Role::Quiet),
                    (cell(&author, rest - about), Role::Detail),
                    (share, Role::Playing),
                ]
            },
        );
        if has_hint {
            let hint = say::lists::language_hint("ytm languages new de");
            self.centered(inner, inner.bottom() - 1, &hint, self.style(theme.muted));
        }
    }
}
