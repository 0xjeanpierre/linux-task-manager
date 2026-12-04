//! Linha da tabela de programas (um item do inventário).

use std::cell::{Cell, RefCell};

use cp_core::inventory::{Item, Kind, Scope};
use cp_core::protection::{is_core, is_protected};
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};

use crate::format;

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::ProgRow)]
    pub struct ProgRow {
        #[property(get)]
        pub name: RefCell<String>,
        #[property(get, nullable)]
        pub icon: RefCell<Option<gio::Icon>>,
        #[property(get)]
        pub version: RefCell<String>,
        #[property(get)]
        pub source: RefCell<String>,
        #[property(get)]
        pub category: RefCell<String>,
        #[property(get)]
        pub size: Cell<u64>,
        #[property(get)]
        pub size_text: RefCell<String>,
        #[property(get)]
        pub installed: Cell<i64>,
        #[property(get)]
        pub installed_text: RefCell<String>,
        #[property(get)]
        pub system_text: RefCell<String>,
        #[property(get)]
        pub system_rank: Cell<i32>,
        #[property(get)]
        pub package: RefCell<String>,
        #[property(get)]
        pub publisher: RefCell<String>,
        #[property(get)]
        pub description: RefCell<String>,
        #[property(get)]
        pub arch: RefCell<String>,
        #[property(get)]
        pub scope_text: RefCell<String>,
        #[property(get, set)]
        pub checked: Cell<bool>,

        pub index: Cell<usize>,
        pub id: RefCell<String>,
        pub search: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ProgRow {
        const NAME: &'static str = "CpProgRow";
        type Type = super::ProgRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ProgRow {}
}

glib::wrapper! {
    pub struct ProgRow(ObjectSubclass<imp::ProgRow>);
}

/// Categorias principais do freedesktop em português.
pub fn category_label(c: &str) -> String {
    match c {
        "AudioVideo" => t!("Áudio e vídeo", "Audio & video"),
        "Audio" => t!("Áudio", "Audio"),
        "Video" => t!("Vídeo", "Video"),
        "Development" => t!("Desenvolvimento", "Development"),
        "Education" => t!("Educação", "Education"),
        "Game" => t!("Jogos", "Games"),
        "Graphics" => t!("Gráficos", "Graphics"),
        "Network" => "Internet",
        "Office" => t!("Escritório", "Office"),
        "Science" => t!("Ciência", "Science"),
        "Settings" => t!("Configurações", "Settings"),
        "System" => t!("Sistema", "System"),
        "Utility" => t!("Acessórios", "Accessories"),
        other => other,
    }
    .to_string()
}

fn icon_for(item: &Item) -> gio::Icon {
    match item.icon.as_deref() {
        Some(p) if p.starts_with('/') => gio::FileIcon::new(&gio::File::for_path(p)).upcast(),
        Some(name) => gio::ThemedIcon::from_names(&[name, "application-x-executable"]).upcast(),
        None if item.kind == Kind::App => gio::ThemedIcon::new("application-x-executable").upcast(),
        None => gio::ThemedIcon::new("package-x-generic").upcast(),
    }
}

impl ProgRow {
    pub fn new(index: usize, item: &Item) -> Self {
        let row: Self = glib::Object::new();
        let i = row.imp();
        i.index.set(index);
        i.id.replace(item.id.clone());
        i.name.replace(item.name.clone());
        i.icon.replace(Some(icon_for(item)));
        i.version.replace(item.version.clone().unwrap_or_default());
        i.source.replace(item.source.label().to_string());
        i.category.replace(item.category.as_deref().map(category_label).or_else(|| item.section.clone()).unwrap_or_default());
        i.size.set(item.size.unwrap_or(0));
        i.size_text.replace(item.size.map(format::bytes).unwrap_or_default());
        let secs = item.installed_at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        i.installed.set(secs);
        i.installed_text.replace(item.installed_at.map(|t| format::date(t, false)).unwrap_or_default());
        let (text, rank) = match (item.preinstalled, is_core(item)) {
            (_, true) => (t!("Sim · básico", "Yes · essential"), 3),
            (Some(true), _) => (t!("Sim", "Yes"), 2),
            (None, _) => ("—", 1),
            (Some(false), _) => (t!("Não", "No"), 0),
        };
        i.system_text.replace(text.to_string());
        i.system_rank.set(rank);
        i.package.replace(item.package.clone());
        i.publisher.replace(item.publisher.clone().unwrap_or_default());
        i.description.replace(item.description.clone().unwrap_or_default());
        i.arch.replace(item.arch.clone().unwrap_or_default());
        i.scope_text.replace(match item.scope {
            Scope::System => t!("Sistema", "System").into(),
            Scope::User => t!("Usuário", "User").into(),
        });
        i.search.replace(
            [Some(&item.name), Some(&item.package), item.description.as_ref(), item.publisher.as_ref(), item.category.as_ref()]
                .into_iter()
                .flatten()
                .map(|s| s.to_lowercase())
                .collect::<Vec<_>>()
                .join("\n"),
        );
        row
    }

    pub fn index(&self) -> usize {
        self.imp().index.get()
    }

    pub fn id(&self) -> String {
        self.imp().id.borrow().clone()
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.imp().search.borrow().contains(query)
    }
}

/// Item protegido (veio com o sistema ou é básico)?
pub fn protected(item: &Item) -> bool {
    is_protected(item)
}
