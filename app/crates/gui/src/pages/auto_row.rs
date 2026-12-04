//! Linha da tabela de inicialização (um `.desktop` de autostart).

use std::cell::{Cell, RefCell};

use cp_core::autostart::Entry;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::AutoRow)]
    pub struct AutoRow {
        #[property(get)]
        pub name: RefCell<String>,
        #[property(get, nullable)]
        pub icon: RefCell<Option<gio::Icon>>,
        #[property(get)]
        pub tooltip: RefCell<String>,
        #[property(get)]
        pub status: RefCell<String>,
        #[property(get)]
        pub status_class: RefCell<String>,
        #[property(get)]
        pub status_rank: Cell<i32>,
        #[property(get)]
        pub package: RefCell<String>,
        #[property(get)]
        pub command: RefCell<String>,
        #[property(get)]
        pub origin: RefCell<String>,
        #[property(get)]
        pub path: RefCell<String>,

        pub entry: RefCell<Entry>,
        pub search: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AutoRow {
        const NAME: &'static str = "CpAutoRow";
        type Type = super::AutoRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for AutoRow {}
}

glib::wrapper! {
    pub struct AutoRow(ObjectSubclass<imp::AutoRow>);
}

fn icon_for(icon: Option<&str>) -> gio::Icon {
    match icon {
        Some(p) if p.starts_with('/') => gio::FileIcon::new(&gio::File::for_path(p)).upcast(),
        Some(name) => gio::ThemedIcon::from_names(&[name, "application-x-executable"]).upcast(),
        None => gio::ThemedIcon::new("application-x-executable").upcast(),
    }
}

pub fn origin_label(e: &Entry) -> &'static str {
    match (e.system_path.is_some(), e.user_path.is_some()) {
        (true, true) => t!("Sistema (alterado)", "System (modified)"),
        (true, false) => t!("Sistema", "System"),
        _ => t!("Usuário", "User"),
    }
}

impl AutoRow {
    pub fn new(entry: Entry, package: Option<&str>) -> Self {
        let row: Self = glib::Object::new();
        row.update(entry, package);
        row
    }

    pub fn entry(&self) -> Entry {
        self.imp().entry.borrow().clone()
    }

    pub fn id(&self) -> String {
        self.imp().entry.borrow().id.clone()
    }

    /// (vale neste ambiente, ativado)
    pub fn flags(&self) -> (bool, bool) {
        let e = self.imp().entry.borrow();
        (e.applies, e.enabled)
    }

    pub fn update(&self, e: Entry, package: Option<&str>) {
        set_text!(self, name, "name", e.name.clone());
        let icon_changed = self.imp().entry.borrow().icon != e.icon || self.imp().icon.borrow().is_none();
        if icon_changed {
            self.imp().icon.replace(Some(icon_for(e.icon.as_deref())));
            self.notify("icon");
        }
        set_text!(self, tooltip, "tooltip", e.comment.clone().unwrap_or_else(|| e.name.clone()));
        let (status, class, rank) = match (e.applies, e.enabled) {
            (false, _) => (t!("Não se aplica", "Not applicable"), "dim-label", 2),
            (true, true) => (t!("Ativado", "Enabled"), "", 0),
            (true, false) => (t!("Desativado", "Disabled"), "dim-label", 1),
        };
        set_text!(self, status, "status", status.to_string());
        set_text!(self, status_class, "status-class", class.to_string());
        set_cell!(self, status_rank, "status-rank", rank);
        set_text!(self, package, "package", package.unwrap_or_default().to_string());
        set_text!(self, command, "command", e.exec.clone().unwrap_or_default());
        set_text!(self, origin, "origin", origin_label(&e).to_string());
        set_text!(self, path, "path", e.path().unwrap_or_default().to_string());
        self.imp().search.replace(
            format!("{} {} {} {}", e.name, e.id, e.exec.as_deref().unwrap_or_default(), package.unwrap_or_default()).to_lowercase(),
        );
        self.imp().entry.replace(e);
    }

    pub fn set_package(&self, package: Option<&str>) {
        set_text!(self, package, "package", package.unwrap_or_default().to_string());
        let mut search = self.imp().search.borrow_mut();
        if let Some(p) = package
            && !search.ends_with(&p.to_lowercase())
        {
            search.push(' ');
            search.push_str(&p.to_lowercase());
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.imp().search.borrow().contains(query)
    }
}
