//! Linha da tabela de processos: um app (com os processos filhos) ou um
//! processo avulso. As células ligam-se às propriedades por expressões; os
//! setters só notificam quando o valor muda, para não redesenhar à toa.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use cp_core::monitor::Process;
use cp_core::monitor::process::state_label;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, prelude::*};

use crate::format;

/// (pid, start_time, é app). O start_time distingue PIDs reaproveitados.
pub type Key = (i32, u64, bool);

pub const GROUP_APPS: u32 = 0;
pub const GROUP_BACKGROUND: u32 = 1;
pub const GROUP_SYSTEM: u32 = 2;

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::ProcRow)]
    pub struct ProcRow {
        #[property(get)]
        pub name: RefCell<String>,
        #[property(get, nullable)]
        pub icon: RefCell<Option<gio::Icon>>,
        #[property(get)]
        pub pid: Cell<i32>,
        #[property(get)]
        pub pid_text: RefCell<String>,
        #[property(get)]
        pub status: RefCell<String>,
        #[property(get)]
        pub user: RefCell<String>,
        #[property(get)]
        pub cpu: Cell<f64>,
        #[property(get)]
        pub cpu_text: RefCell<String>,
        #[property(get)]
        pub cpu_heat: RefCell<String>,
        #[property(get)]
        pub mem: Cell<u64>,
        #[property(get)]
        pub mem_text: RefCell<String>,
        #[property(get)]
        pub mem_heat: RefCell<String>,
        #[property(get)]
        pub disk: Cell<f64>,
        #[property(get)]
        pub disk_text: RefCell<String>,
        #[property(get)]
        pub threads: Cell<u32>,
        #[property(get)]
        pub threads_text: RefCell<String>,
        #[property(get)]
        pub nice: Cell<i32>,
        #[property(get)]
        pub nice_text: RefCell<String>,
        #[property(get)]
        pub cmdline: RefCell<String>,
        #[property(get)]
        pub group: Cell<u32>,
        #[property(get)]
        pub group_label: RefCell<String>,

        pub key: Cell<Key>,
        pub uid: Cell<u32>,
        pub ppid: Cell<i32>,
        pub exe: RefCell<Option<String>>,
        pub kernel_thread: Cell<bool>,
        /// App: todos os PIDs do grupo.
        pub pids: RefCell<Vec<i32>>,
        pub children: RefCell<Option<gio::ListStore>>,
        pub child_rows: RefCell<HashMap<(i32, u64), super::ProcRow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ProcRow {
        const NAME: &'static str = "CpProcRow";
        type Type = super::ProcRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ProcRow {}
}

glib::wrapper! {
    pub struct ProcRow(ObjectSubclass<imp::ProcRow>);
}

macro_rules! set_cell {
    ($self:ident, $field:ident, $value:expr) => {{
        let v = $value;
        let imp = $self.imp();
        if imp.$field.get() != v {
            imp.$field.set(v);
            $self.notify(stringify!($field));
        }
    }};
}

macro_rules! set_text {
    ($self:ident, $field:ident, $prop:literal, $value:expr) => {{
        let v: String = $value;
        let imp = $self.imp();
        if *imp.$field.borrow() != v {
            imp.$field.replace(v);
            $self.notify($prop);
        }
    }};
}

fn cpu_heat(cpu: f64) -> String {
    match cpu {
        c if c >= 50.0 => "heat-4",
        c if c >= 20.0 => "heat-3",
        c if c >= 5.0 => "heat-2",
        c if c >= 0.5 => "heat-1",
        _ => "",
    }
    .into()
}

fn mem_heat(mem: u64, total: u64) -> String {
    let pct = if total == 0 { 0.0 } else { mem as f64 / total as f64 * 100.0 };
    match pct {
        p if p >= 25.0 => "heat-4",
        p if p >= 10.0 => "heat-3",
        p if p >= 5.0 => "heat-2",
        p if p >= 1.0 => "heat-1",
        _ => "",
    }
    .into()
}

/// Valores somados de um grupo (app) ou de um processo.
pub struct Usage {
    pub cpu: f64,
    pub mem: u64,
    /// `None` = o kernel não deixa ler (processo de outro usuário).
    pub disk: Option<f64>,
}

impl Usage {
    pub fn of(procs: &[&Process]) -> Self {
        let disk: Vec<f64> = procs.iter().filter_map(|p| Some(p.disk_read? + p.disk_write?)).collect();
        Self {
            cpu: procs.iter().map(|p| f64::from(p.cpu)).sum(),
            mem: procs.iter().map(|p| p.mem).sum(),
            disk: (!disk.is_empty()).then(|| disk.iter().sum()),
        }
    }
}

impl Default for ProcRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ProcRow {
    pub fn key(&self) -> Key {
        self.imp().key.get()
    }
    pub fn is_app(&self) -> bool {
        self.key().2
    }
    pub fn uid(&self) -> u32 {
        self.imp().uid.get()
    }
    pub fn start_time(&self) -> u64 {
        self.key().1
    }
    pub fn exe(&self) -> Option<String> {
        self.imp().exe.borrow().clone()
    }
    pub fn kernel_thread(&self) -> bool {
        self.imp().kernel_thread.get()
    }
    /// PIDs afetados por "Finalizar tarefa": o app inteiro ou o processo.
    pub fn pids(&self) -> Vec<i32> {
        if self.is_app() { self.imp().pids.borrow().clone() } else { vec![self.pid()] }
    }

    pub fn children_model(&self) -> Option<gio::ListModel> {
        self.imp().children.borrow().as_ref().map(|s| s.clone().upcast())
    }

    pub fn set_group(&self, group: u32, label: &str) {
        set_cell!(self, group, group);
        set_text!(self, group_label, "group-label", label.to_string());
    }

    pub fn set_icon(&self, icon: Option<&gio::Icon>) {
        let imp = self.imp();
        if imp.icon.borrow().as_ref() != icon {
            imp.icon.replace(icon.cloned());
            self.notify("icon");
        }
    }

    fn set_usage(&self, u: &Usage, mem_total: u64) {
        set_cell!(self, cpu, u.cpu);
        set_text!(self, cpu_text, "cpu-text", format::percent(u.cpu));
        set_text!(self, cpu_heat, "cpu-heat", cpu_heat(u.cpu));
        set_cell!(self, mem, u.mem);
        set_text!(self, mem_text, "mem-text", format::bytes(u.mem));
        set_text!(self, mem_heat, "mem-heat", mem_heat(u.mem, mem_total));
        set_cell!(self, disk, u.disk.unwrap_or(0.0));
        set_text!(self, disk_text, "disk-text", u.disk.map(format::disk_rate).unwrap_or_else(|| "—".into()));
    }

    fn set_process_fields(&self, p: &Process) {
        let imp = self.imp();
        imp.uid.set(p.uid);
        imp.ppid.set(p.ppid);
        imp.kernel_thread.set(p.kernel_thread);
        if imp.exe.borrow().as_deref() != p.exe.as_deref() {
            imp.exe.replace(p.exe.as_deref().map(str::to_string));
        }
        set_cell!(self, pid, p.pid);
        set_text!(self, pid_text, "pid-text", p.pid.to_string());
        // "Em espera"/"Ocioso" é o normal: em branco, como no Windows
        let status = if matches!(p.state, 'S' | 'I') { String::new() } else { state_label(p.state).to_string() };
        set_text!(self, status, "status", status);
        set_text!(self, user, "user", p.user.to_string());
        set_cell!(self, threads, p.threads);
        set_text!(self, threads_text, "threads-text", p.threads.to_string());
        set_cell!(self, nice, p.nice);
        set_text!(self, nice_text, "nice-text", nice_label(p.nice));
        set_text!(self, cmdline, "cmdline", p.cmdline.to_string());
    }

    pub fn new_process(p: &Process) -> Self {
        let row = Self::default();
        row.imp().key.set((p.pid, p.start_time, false));
        row
    }

    pub fn new_app(root: &Process) -> Self {
        let row = Self::default();
        row.imp().key.set((root.pid, root.start_time, true));
        row.imp().children.replace(Some(gio::ListStore::new::<ProcRow>()));
        row
    }

    pub fn update_process(&self, p: &Process, mem_total: u64) {
        self.set_process_fields(p);
        set_text!(self, name, "name", p.name.to_string());
        self.set_usage(&Usage::of(&[p]), mem_total);
    }

    /// App: nome do .desktop + quantidade, valores somados, filhos atualizados.
    pub fn update_app(
        &self,
        name: &str,
        root: &Process,
        procs: &[&Process],
        mem_total: u64,
        child_icon: &dyn Fn(&Process) -> Option<gio::Icon>,
    ) {
        self.set_process_fields(root);
        let label = if procs.len() > 1 { format!("{name} ({})", procs.len()) } else { name.to_string() };
        set_text!(self, name, "name", label);
        self.set_usage(&Usage::of(procs), mem_total);
        self.imp().pids.replace(procs.iter().map(|p| p.pid).collect());

        let imp = self.imp();
        let Some(store) = imp.children.borrow().clone() else { return };
        let mut rows = imp.child_rows.borrow_mut();
        let keep: HashSet<(i32, u64)> = procs.iter().map(|p| (p.pid, p.start_time)).collect();
        let mut added = Vec::new();
        for p in procs {
            let row = rows.entry((p.pid, p.start_time)).or_insert_with(|| {
                let r = ProcRow::new_process(p);
                r.set_icon(child_icon(p).as_ref());
                added.push(r.clone());
                r
            });
            row.update_process(p, mem_total);
            row.set_group(GROUP_APPS, "");
        }
        rows.retain(|k, _| keep.contains(k));
        store.retain(|o| o.downcast_ref::<ProcRow>().is_some_and(|r| keep.contains(&(r.pid(), r.start_time()))));
        if !added.is_empty() {
            store.extend_from_slice(&added);
        }
    }

    /// Texto usado pela busca (nome, PID, usuário, linha de comando).
    pub fn matches(&self, query: &str) -> bool {
        let imp = self.imp();
        imp.name.borrow().to_lowercase().contains(query)
            || imp.pid_text.borrow().starts_with(query)
            || imp.user.borrow().to_lowercase() == query
            || imp.cmdline.borrow().to_lowercase().contains(query)
            || imp.child_rows.borrow().values().any(|c| c.matches(query))
    }
}

/// Nome das prioridades como no Windows.
pub fn nice_label(nice: i32) -> String {
    let name = match nice {
        n if n <= -15 => t!("Muito alta", "Very high"),
        n if n <= -10 => t!("Alta", "High"),
        n if n < 0 => t!("Acima do normal", "Above normal"),
        0 => t!("Normal", "Normal"),
        n if n < 10 => t!("Abaixo do normal", "Below normal"),
        _ => t!("Baixa", "Low"),
    };
    format!("{name} ({nice})")
}
