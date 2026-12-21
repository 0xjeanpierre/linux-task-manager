/// Setters das linhas (GObject): só notificam quando o valor muda, para a
/// tabela não redesenhar células à toa.
macro_rules! set_text {
    ($row:expr, $field:ident, $prop:literal, $value:expr) => {{
        let v: String = $value;
        let imp = $row.imp();
        if *imp.$field.borrow() != v {
            imp.$field.replace(v);
            $row.notify($prop);
        }
    }};
}

macro_rules! set_cell {
    ($row:expr, $field:ident, $prop:literal, $value:expr) => {{
        let v = $value;
        let imp = $row.imp();
        if imp.$field.get() != v {
            imp.$field.set(v);
            $row.notify($prop);
        }
    }};
}

pub mod app_index;
pub mod auto_row;
pub mod conn_row;
pub mod connections;
pub mod logs;
pub mod performance;
pub mod proc_row;
pub mod processes;
pub mod prog_row;
pub mod programs;
pub mod services;
pub mod startup;
pub mod svc_row;
pub mod system;
pub mod uninstall;

use std::cell::RefCell;
use std::sync::Arc;

use adw::prelude::*;
use cp_core::monitor::Snapshot;

/// O que todas as páginas compartilham.
pub struct Ctx {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub settings: crate::settings::Shared,
    pub sampler: crate::sampler::Handle,
    pub current: RefCell<&'static str>,
    /// Miniatura para o ícone da bandeja, escrita pela página Desempenho.
    pub tray_feed: RefCell<Option<crate::tray::Feed>>,
}

impl Ctx {
    pub fn toast(&self, msg: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(msg).use_markup(false).build());
    }

    pub fn is_current(&self, id: &str) -> bool {
        *self.current.borrow() == id
    }
}

pub trait Page {
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn icon(&self) -> &'static str;
    fn nav(&self) -> adw::NavigationPage;
    /// Nova amostra do /proc (chega para todas as páginas, visíveis ou não).
    fn on_snapshot(&self, _snap: &Arc<Snapshot>) {}
    /// A página acabou de ficar visível.
    fn shown(&self) {}
}

pub fn content_page(id: &str, title: &str, header: &crate::widgets::header::Head, body: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let view = adw::ToolbarView::new();
    let label = gtk::Label::new(Some(title));
    label.add_css_class("page-title");
    header.tools.prepend(&label);
    view.add_top_bar(&header.tools);
    view.set_content(Some(body));
    adw::NavigationPage::builder().title(title).tag(id).child(&view).build()
}
