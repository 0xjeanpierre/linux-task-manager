//! Menu t!("Colunas", "Columns"): caixas de marcação para mostrar/ocultar colunas de uma
//! tabela, com a escolha salva no settings.toml.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use crate::settings::Shared;

pub struct ColumnSpec {
    pub id: &'static str,
    /// Nome no menu (o título da coluna pode mudar, ex.: "12%\nCPU").
    pub label: &'static str,
    pub column: gtk::ColumnViewColumn,
    pub default_visible: bool,
}

/// Larguras: aplica as salvas e grava quando o usuário arrasta a borda. Uma
/// coluna que preenchia o espaço livre (`expand`) deixa de esticar ao ser
/// redimensionada; senão o GTK a esticaria de volta e ela nunca diminuiria.
fn track_widths(table: &'static str, columns: &[ColumnSpec], settings: &Shared) {
    for spec in columns {
        let column = &spec.column;
        if let Some(w) = settings.borrow().column_width(table, spec.id) {
            column.set_expand(false);
            column.set_fixed_width(w);
        }
        let (settings, id) = (settings.clone(), spec.id);
        let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
        column.connect_fixed_width_notify(move |c| {
            let w = c.fixed_width();
            if w <= 0 {
                return;
            }
            c.set_expand(false);
            // grava uma vez só, ao fim do arraste
            if let Some(old) = pending.take() {
                old.remove();
            }
            let (settings, p) = (settings.clone(), pending.clone());
            pending.set(Some(glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                p.set(None);
                let mut s = settings.borrow_mut();
                s.set_column_width(table, id, w);
                s.save();
            })));
        });
    }
}

pub fn menu_button(table: &'static str, columns: &[ColumnSpec], settings: &Shared) -> gtk::MenuButton {
    track_widths(table, columns, settings);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_margin_top(6);
    list.set_margin_bottom(6);
    list.set_margin_start(6);
    list.set_margin_end(6);
    for spec in columns {
        let visible = settings.borrow().column_visible(table, spec.id, spec.default_visible);
        spec.column.set_visible(visible);
        let check = gtk::CheckButton::builder().label(spec.label).active(visible).build();
        let (column, settings, id) = (spec.column.clone(), settings.clone(), spec.id);
        check.connect_toggled(move |c| {
            column.set_visible(c.is_active());
            let mut s = settings.borrow_mut();
            s.set_column_visible(table, id, c.is_active());
            s.save();
        });
        list.append(&check);
    }
    let popover = gtk::Popover::builder().child(&list).build();
    let content = adw::ButtonContent::builder().icon_name("cp-columns-symbolic").label(t!("Colunas", "Columns")).build();
    gtk::MenuButton::builder().child(&content).popover(&popover).tooltip_text(t!("Escolher colunas visíveis", "Choose visible columns")).build()
}
