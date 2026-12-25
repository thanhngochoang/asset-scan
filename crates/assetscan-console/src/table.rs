//! A table that can be searched and sorted.

use std::cmp::Ordering;
use std::net::Ipv4Addr;

use assetscan_console::report::Table;
use assetscan_ui::Tone;
use assetscan_ui::egui::{Align, Label, Layout, RichText, ScrollArea, Sense, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};

const ROW_HEIGHT: f32 = 28.0;

pub struct View {
    table: Table,
    /// Initial widths; the last column takes the rest.
    widths: &'static [f32],
    filter: String,
    sort: Option<(usize, bool)>,
    /// Rows to show, in order.
    visible: Vec<usize>,
    pub selected: Option<usize>,
}

impl View {
    pub fn new(widths: &'static [f32]) -> Self {
        Self {
            table: Table::default(),
            widths,
            filter: String::new(),
            sort: None,
            visible: Vec::new(),
            selected: None,
        }
    }

    pub fn set(&mut self, table: Table) {
        self.table = table;
        self.selected = None;
        self.update();
    }

    fn update(&mut self) {
        let words: Vec<String> = self
            .filter
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let rows = &self.table.rows;
        self.visible = (0..rows.len())
            .filter(|index| {
                let text = rows[*index].join("\n").to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect();
        if let Some((column, ascending)) = self.sort {
            self.visible.sort_by(|a, b| {
                let order = compare(&rows[*a][column], &rows[*b][column]);
                if ascending { order } else { order.reverse() }
            });
        }
    }

    /// Search field and number of rows; `more` adds buttons at the right.
    pub fn toolbar(&mut self, ui: &mut Ui, more: impl FnOnce(&mut Ui)) {
        ui.horizontal(|ui| {
            let search = TextEdit::singleline(&mut self.filter)
                .hint_text("Search")
                .margin(assetscan_ui::egui::vec2(8.0, 6.0))
                .desired_width(260.0);
            if ui.add(search).changed() {
                self.update();
            }
            let (shown, all) = (self.visible.len(), self.table.rows.len());
            ui.weak(if shown == all {
                all.to_string()
            } else {
                format!("{shown} of {all}")
            });
            ui.with_layout(Layout::right_to_left(Align::Center), more);
        });
    }

    /// `tone` colors the first column.
    pub fn show(&mut self, ui: &mut Ui, id: &str, tone: fn(&str) -> Option<Tone>) {
        ScrollArea::horizontal()
            .id_salt((id, "horizontal"))
            .auto_shrink(false)
            .show(ui, |ui| self.show_table(ui, id, tone));
    }

    fn show_table(&mut self, ui: &mut Ui, id: &str, tone: fn(&str) -> Option<Tone>) {
        let last = self.table.headers.len().saturating_sub(1);
        let mut builder = TableBuilder::new(ui)
            .id_salt(id)
            .striped(true)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center));
        for index in 0..=last {
            builder = builder.column(if index == last {
                Column::remainder().at_least(90.0).clip(true)
            } else {
                let width = self.widths.get(index).copied().unwrap_or(120.0);
                Column::initial(width)
                    .at_least(40.0)
                    .resizable(true)
                    .clip(true)
            });
        }
        let mut clicked = None;
        let sort = self.sort;
        let mut selected = self.selected;
        builder
            .header(ROW_HEIGHT, |mut header| {
                for (index, name) in self.table.headers.iter().enumerate() {
                    header.col(|ui| {
                        let mark = match sort {
                            Some((column, true)) if column == index => " ⏶",
                            Some((column, false)) if column == index => " ⏷",
                            _ => "",
                        };
                        let text = RichText::new(format!("{name}{mark}")).strong();
                        let label = Label::new(text).selectable(false).sense(Sense::click());
                        if ui.add(label).clicked() {
                            clicked = Some(index);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, self.visible.len(), |mut row| {
                    let index = self.visible[row.index()];
                    row.set_selected(selected == Some(index));
                    for (column, cell) in self.table.rows[index].iter().enumerate() {
                        row.col(|ui| {
                            let mut text = RichText::new(cell);
                            if column == 0
                                && let Some(tone) = tone(cell)
                            {
                                text = text.color(tone.color(ui));
                            }
                            // Clicks belong to the row.
                            ui.add(Label::new(text).selectable(false).truncate());
                        });
                    }
                    if row.response().clicked() {
                        selected = (selected != Some(index)).then_some(index);
                    }
                });
            });
        self.selected = selected;
        if let Some(column) = clicked {
            self.sort = Some(match sort {
                Some((current, ascending)) if current == column => (column, !ascending),
                _ => (column, true),
            });
            self.update();
        }
    }
}

/// Numbers and addresses by value, everything else by letter.
fn compare(a: &str, b: &str) -> Ordering {
    if let (Ok(a), Ok(b)) = (a.parse::<u64>(), b.parse::<u64>()) {
        return a.cmp(&b);
    }
    if let (Ok(a), Ok(b)) = (a.parse::<Ipv4Addr>(), b.parse::<Ipv4Addr>()) {
        return a.cmp(&b);
    }
    a.to_lowercase().cmp(&b.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_searches() {
        let mut view = View::new(&[]);
        view.sort = Some((1, true));
        let row = |name: &str, count: &str| vec![name.to_owned(), count.to_owned()];
        view.set(Table {
            headers: &["Name", "Count"],
            rows: vec![
                row("Beta tool", "10"),
                row("Alpha tool", "9"),
                row("Other", "1"),
            ],
        });
        assert_eq!(view.visible, [2, 1, 0]);
        view.filter = "TOOL a".into();
        view.update();
        assert_eq!(view.visible, [1, 0]);
        assert_eq!(compare("10.0.0.9", "10.0.0.10"), Ordering::Less);
    }
}
