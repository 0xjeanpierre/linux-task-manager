//! Peças comuns das tabelas simples (Serviços, Inicialização): colunas de
//! texto ligadas a propriedades de um GObject, ordenação e menu de contexto.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib, pango};

/// Chamado no botão direito sobre uma célula.
pub type OnContext = Rc<dyn Fn(&gtk::ColumnViewCell, &gtk::Widget, f64, f64)>;

pub fn prop<T: IsA<glib::Object>>(cell: &gtk::ColumnViewCell, p: &str) -> gtk::PropertyExpression {
    cell.property_expression_weak("item").chain_property::<T>(p)
}

pub fn attach(cell: &gtk::ColumnViewCell, w: &gtk::Widget, ctx: &OnContext) {
    let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).build();
    let (c, f) = (cell.downgrade(), ctx.clone());
    click.connect_pressed(move |g, _, x, y| {
        if let (Some(cell), Some(w)) = (c.upgrade(), g.widget()) {
            f(&cell, &w, x, y);
        }
    });
    w.add_controller(click);
}

pub fn text_column<T: IsA<glib::Object>>(
    title: &str,
    p: &'static str,
    numeric: bool,
    tooltip: bool,
    ctx: &OnContext,
) -> gtk::ColumnViewColumn {
    let f = gtk::SignalListItemFactory::new();
    let ctx = ctx.clone();
    f.connect_setup(move |_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let l = gtk::Label::builder().xalign(if numeric { 1.0 } else { 0.0 }).ellipsize(pango::EllipsizeMode::End).build();
        if numeric {
            l.add_css_class("numeric");
        }
        cell.set_child(Some(&l));
        prop::<T>(cell, p).bind(&l, "label", gtk::Widget::NONE);
        if tooltip {
            prop::<T>(cell, p).bind(&l, "tooltip-text", gtk::Widget::NONE);
        }
        attach(cell, l.upcast_ref(), &ctx);
    });
    gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).build()
}

/// Ícone + texto, com dica (tooltip) vinda de outra propriedade.
pub fn icon_column<T: IsA<glib::Object>>(
    title: &str,
    icon: &'static str,
    text: &'static str,
    tooltip: &'static str,
    ctx: &OnContext,
) -> gtk::ColumnViewColumn {
    let f = gtk::SignalListItemFactory::new();
    let ctx = ctx.clone();
    f.connect_setup(move |_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let image = gtk::Image::builder().pixel_size(20).build();
        let label = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        b.append(&image);
        b.append(&label);
        cell.set_child(Some(&b));
        prop::<T>(cell, icon).bind(&image, "gicon", gtk::Widget::NONE);
        prop::<T>(cell, text).bind(&label, "label", gtk::Widget::NONE);
        prop::<T>(cell, tooltip).bind(&b, "tooltip-text", gtk::Widget::NONE);
        attach(cell, b.upcast_ref(), &ctx);
    });
    gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).expand(true).build()
}

pub fn sorter<T: IsA<glib::Object>>(p: &str, numeric: bool) -> gtk::Sorter {
    let e = gtk::PropertyExpression::new(T::static_type(), None::<&gtk::Expression>, p);
    if numeric { gtk::NumericSorter::new(Some(e)).upcast() } else { gtk::StringSorter::new(Some(e)).upcast() }
}

/// Menu de contexto preso à tabela: seleciona a linha e abre o menu no ponto
/// do clique.
pub fn context_menu(view: &gtk::ColumnView, selection: &gtk::SingleSelection, model: &gio::Menu) -> OnContext {
    let menu = gtk::PopoverMenu::from_model(Some(model));
    menu.set_parent(view);
    menu.set_has_arrow(false);
    menu.set_halign(gtk::Align::Start);
    let (view, selection) = (view.downgrade(), selection.downgrade());
    Rc::new(move |cell, w, x, y| {
        let (Some(view), Some(sel)) = (view.upgrade(), selection.upgrade()) else { return };
        sel.set_selected(cell.position());
        if let Some(p) = w.compute_point(&view, &gtk::graphene::Point::new(x as f32, y as f32)) {
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(p.x() as i32, p.y() as i32, 1, 1)));
            menu.popup();
        }
    })
}

/// Ação simples (sem parâmetro) que chama `f` com o objeto vivo.
pub fn add_action<T: 'static>(group: &gio::SimpleActionGroup, name: &str, weak: std::rc::Weak<T>, f: fn(&T)) {
    let a = gio::SimpleAction::new(name, None);
    a.connect_activate(move |_, _| {
        if let Some(t) = weak.upgrade() {
            f(&t);
        }
    });
    group.add_action(&a);
}

pub fn set_enabled(group: &gio::SimpleActionGroup, name: &str, enabled: bool) {
    if let Some(a) = group.lookup_action(name).and_downcast::<gio::SimpleAction>() {
        a.set_enabled(enabled);
    }
}
