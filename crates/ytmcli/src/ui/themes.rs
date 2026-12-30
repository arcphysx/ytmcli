//! The list of themes. The selected one already colours everything around it.

use super::{Canvas, Role, cell};
use crate::{language::say, theme::Theme};
use ratatui::{layout::Rect, style::Style, text::Line};
use std::rc::Rc;

impl Canvas<'_> {
    /// Fills the place of the other lists.
    pub(super) fn theme_list(&mut self, area: Rect) {
        const NAME: u16 = 26;
        const COLORS: u16 = 14;
        const AUTHOR: u16 = 22;
        const OWN: u16 = 8;
        let theme = self.theme;
        let frame =
            self.panel(area, Line::styled(format!(" {} ", say::lists::themes()), self.style(theme.accent).bold()));
        let inner = Rect { x: frame.x + 1, width: frame.width - 2, ..frame };
        let entries: Vec<(Rc<Theme>, bool)> =
            self.app.themes.entries.iter().map(|entry| (entry.item.clone(), entry.file.is_some())).collect();
        let has_hint = usize::from(inner.height) > entries.len() + 1;
        let list = Rect { height: inner.height - u16::from(has_hint), ..inner };
        self.rows(
            list,
            entries.len(),
            |app| Some((&mut app.theme_list.offset, app.theme_list.selected)),
            |at, width| {
                let (entry, is_own) = &entries[at];
                let rest = width.saturating_sub(NAME + COLORS + OWN);
                let about = if rest >= 64 { rest - AUTHOR } else { 0 };
                vec![
                    (cell(&format!(" {}", entry.name), NAME), Role::Main),
                    (" ".repeat(COLORS.into()), Role::Quiet),
                    (cell(&entry.about, about), Role::Quiet),
                    (cell(&say::lists::author(&entry.author), rest - about), Role::Detail),
                    (if *is_own { format!("  {}", say::lists::yours()) } else { String::new() }, Role::Playing),
                ]
            },
        );
        // Every theme shows its own colours.
        let first = self.app.theme_list.offset;
        for (y, (entry, _)) in (list.y..list.bottom()).zip(entries.iter().skip(first)) {
            let colors = [entry.background, entry.selection, entry.text, entry.accent, entry.detail, entry.display];
            for (x, color) in (inner.x + NAME..inner.right()).step_by(2).zip(colors) {
                self.text(x, y, 2, "  ", Style::new().bg(color));
            }
        }
        if has_hint {
            let hint = say::lists::theme_hint("ytm themes new \"My theme\"");
            self.centered(inner, inner.bottom() - 1, &hint, self.style(theme.muted));
        }
    }
}
