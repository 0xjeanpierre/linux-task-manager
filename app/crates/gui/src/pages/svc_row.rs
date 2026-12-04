//! Linha da tabela de serviços (uma unit `.service` do systemd).

use std::cell::{Cell, RefCell};

use cp_core::services::{self, Service};
use gtk::subclass::prelude::*;
use gtk::{glib, prelude::*};

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::SvcRow)]
    pub struct SvcRow {
        #[property(get)]
        pub name: RefCell<String>,
        #[property(get)]
        pub description: RefCell<String>,
        #[property(get)]
        pub state: RefCell<String>,
        /// `""`, `dim-label` (parado) ou `error` (falhou): classe CSS do Estado.
        #[property(get)]
        pub state_class: RefCell<String>,
        /// Ordem do Estado: em execução primeiro.
        #[property(get)]
        pub state_rank: Cell<i32>,
        #[property(get)]
        pub raw_state: RefCell<String>,
        #[property(get)]
        pub startup: RefCell<String>,
        #[property(get)]
        pub pid: Cell<u32>,
        #[property(get)]
        pub pid_text: RefCell<String>,
        #[property(get)]
        pub unit: RefCell<String>,
        #[property(get)]
        pub path: RefCell<String>,

        pub service: RefCell<Service>,
        pub search: RefCell<String>,
        /// O PID já foi consultado para o estado atual.
        pub pid_known: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SvcRow {
        const NAME: &'static str = "CpSvcRow";
        type Type = super::SvcRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for SvcRow {}
}

glib::wrapper! {
    pub struct SvcRow(ObjectSubclass<imp::SvcRow>);
}

fn rank(s: &Service) -> i32 {
    match s.active_state.as_str() {
        "failed" => 0,
        "active" if s.sub_state == "running" => 1,
        "activating" | "reloading" | "deactivating" => 2,
        "active" => 3,
        _ => 4,
    }
}

impl SvcRow {
    pub fn new(s: Service) -> Self {
        let row: Self = glib::Object::new();
        row.update(s);
        row
    }

    pub fn service(&self) -> Service {
        self.imp().service.borrow().clone()
    }

    pub fn update(&self, s: Service) {
        set_text!(self, name, "name", s.short_name().to_string());
        set_text!(self, unit, "unit", s.name.clone());
        set_text!(self, description, "description", s.description.clone());
        set_text!(self, state, "state", services::state_label(&s.active_state, &s.sub_state));
        let class = match s.active_state.as_str() {
            "failed" => "error",
            "inactive" => "dim-label",
            _ => "",
        };
        set_text!(self, state_class, "state-class", class.to_string());
        set_cell!(self, state_rank, "state-rank", rank(&s));
        let raw = format!("{} ({})", s.active_state, s.sub_state);
        if *self.imp().raw_state.borrow() != raw {
            self.imp().pid_known.set(false);
        }
        set_text!(self, raw_state, "raw-state", raw);
        let startup = match s.file_state.as_deref() {
            Some(f) => services::startup_label(f),
            None if s.is_masked() => services::startup_label("masked"),
            None => "—",
        };
        set_text!(self, startup, "startup", startup.to_string());
        set_text!(self, path, "path", s.path.clone().unwrap_or_default());
        if !s.is_active() {
            self.set_pid(0);
        }
        self.imp().search.replace(format!("{} {}", s.name, s.description).to_lowercase());
        self.imp().service.replace(s);
    }

    /// (ActiveState, SubState).
    pub fn states(&self) -> (String, String) {
        let s = self.imp().service.borrow();
        (s.active_state.clone(), s.sub_state.clone())
    }

    pub fn set_pid(&self, pid: u32) {
        set_cell!(self, pid, "pid", pid);
        set_text!(self, pid_text, "pid-text", if pid == 0 { String::new() } else { pid.to_string() });
    }

    /// Ainda falta consultar o PID principal (serviço ativo, estado novo).
    pub fn needs_pid(&self) -> bool {
        !self.imp().pid_known.get() && self.imp().service.borrow().is_active()
    }

    pub fn mark_pid_known(&self) {
        self.imp().pid_known.set(true);
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.imp().search.borrow().contains(query)
    }
}
