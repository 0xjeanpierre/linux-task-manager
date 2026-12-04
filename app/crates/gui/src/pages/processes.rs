//! Processos: tabela agrupada como no Gerenciador de Tarefas do Windows
//! (Aplicativos / Processos em segundo plano / Processos do sistema), com
//! os processos de cada app agrupados embaixo dele.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use cp_core::monitor::process::{is_critical, parse_stat_line};
use cp_core::monitor::{Process, Snapshot};
use gtk::{gio, glib, pango};

use super::app_index::AppIndex;
use super::proc_row::{GROUP_APPS, GROUP_BACKGROUND, GROUP_SYSTEM, Key, ProcRow};
use super::{Ctx, Page, content_page};
use crate::format;
use crate::privileged::{self, Signal};
use crate::widgets::columns::{self, ColumnSpec};
use crate::widgets::header;

const ID: &str = "processes";
/// Colunas cujo valor muda a cada amostra: reordenar quando forem a chave.
const DYNAMIC: [&str; 5] = ["cpu", "mem", "disk", "status", "threads"];

pub struct ProcessesPage {
    inner: Rc<Inner>,
}

struct Inner {
    me: Weak<Inner>,
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    root: gio::ListStore,
    rows: RefCell<HashMap<Key, ProcRow>>,
    view: gtk::ColumnView,
    selection: gtk::SingleSelection,
    last: RefCell<Option<Arc<Snapshot>>>,
    apps: AppIndex,
    generic_icon: gio::Icon,
    cols: HashMap<&'static str, gtk::ColumnViewColumn>,
    actions: gio::SimpleActionGroup,
    menu: gtk::PopoverMenu,
    my_uid: u32,
}

fn row_prop(obj: &impl IsA<glib::Object>, prop: &str) -> gtk::PropertyExpression {
    obj.property_expression_weak("item").chain_property::<gtk::TreeListRow>("item").chain_property::<ProcRow>(prop)
}

fn proc_row(obj: &glib::Object) -> Option<ProcRow> {
    obj.downcast_ref::<gtk::TreeListRow>().and_then(|r| r.item()).and_downcast::<ProcRow>()
}

fn num_sorter(prop: &str) -> gtk::Sorter {
    let s = gtk::NumericSorter::new(Some(gtk::PropertyExpression::new(ProcRow::static_type(), None::<&gtk::Expression>, prop)));
    // primeiro clique: maior em cima, como no Windows
    s.set_sort_order(gtk::SortType::Descending);
    s.upcast()
}

fn str_sorter(prop: &str) -> gtk::Sorter {
    gtk::StringSorter::new(Some(gtk::PropertyExpression::new(ProcRow::static_type(), None::<&gtk::Expression>, prop))).upcast()
}

/// Botão direito numa célula: seleciona a linha e abre o menu de contexto.
fn attach_context(cell: &gtk::ColumnViewCell, widget: &gtk::Widget, weak: Weak<Inner>) {
    let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).build();
    let cell = cell.downgrade();
    click.connect_pressed(move |g, _, x, y| {
        let (Some(inner), Some(cell)) = (weak.upgrade(), cell.upgrade()) else { return };
        inner.selection.set_selected(cell.position());
        if let Some(p) = g.widget().and_then(|w| w.compute_point(&inner.view, &gtk::graphene::Point::new(x as f32, y as f32))) {
            inner.menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(p.x() as i32, p.y() as i32, 1, 1)));
            inner.menu.popup();
        }
    });
    widget.add_controller(click);
}

fn text_column(title: &str, prop: &'static str, numeric: bool, heat: Option<&'static str>, weak: &Weak<Inner>) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let weak = weak.clone();
    factory.connect_setup(move |_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let label = gtk::Label::builder().xalign(if numeric { 1.0 } else { 0.0 }).ellipsize(pango::EllipsizeMode::End).build();
        cell.set_child(Some(&label));
        row_prop(cell, prop).bind(&label, "label", gtk::Widget::NONE);
        if let Some(h) = heat {
            row_prop(cell, h)
                .chain_closure_with_callback(|args| {
                    let heat: String = args[1].get().unwrap_or_default();
                    let mut classes = vec!["numeric".to_string()];
                    if !heat.is_empty() {
                        classes.push(heat);
                    }
                    classes
                })
                .bind(&label, "css-classes", gtk::Widget::NONE);
        } else if numeric {
            label.add_css_class("numeric");
        }
        if prop == "cmdline" {
            label.add_css_class("mono");
            row_prop(cell, prop).bind(&label, "tooltip-text", gtk::Widget::NONE);
        }
        attach_context(cell, label.upcast_ref(), weak.clone());
    });
    gtk::ColumnViewColumn::builder().title(title).factory(&factory).resizable(true).build()
}

fn name_column(weak: &Weak<Inner>) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let weak = weak.clone();
    factory.connect_setup(move |_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let image = gtk::Image::builder().pixel_size(16).build();
        let label = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        hbox.append(&image);
        hbox.append(&label);
        let expander = gtk::TreeExpander::builder().child(&hbox).indent_for_icon(true).build();
        cell.set_child(Some(&expander));
        row_prop(cell, "name").bind(&label, "label", gtk::Widget::NONE);
        row_prop(cell, "icon").bind(&image, "gicon", gtk::Widget::NONE);
        row_prop(cell, "cmdline").bind(&hbox, "tooltip-text", gtk::Widget::NONE);
        attach_context(cell, expander.upcast_ref(), weak.clone());
    });
    factory.connect_bind(|_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        if let Some(exp) = cell.child().and_downcast::<gtk::TreeExpander>() {
            exp.set_list_row(cell.item().and_downcast_ref::<gtk::TreeListRow>());
        }
    });
    factory.connect_unbind(|_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        if let Some(exp) = cell.child().and_downcast::<gtk::TreeExpander>() {
            exp.set_list_row(None);
        }
    });
    gtk::ColumnViewColumn::builder().title(t!("Nome", "Name")).factory(&factory).resizable(true).expand(true).build()
}

fn context_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let end = gio::Menu::new();
    end.append(Some(t!("Finalizar tarefa", "End task")), Some("proc.end"));
    end.append(Some(t!("Finalizar árvore de processos", "End process tree")), Some("proc.end-tree"));
    end.append(Some(t!("Forçar finalização", "Force end")), Some("proc.kill"));
    menu.append_section(None, &end);
    let control = gio::Menu::new();
    let prio = gio::Menu::new();
    for (label, nice) in [(t!("Alta", "High"), -10), (t!("Acima do normal", "Above normal"), -5), ("Normal", 0), (t!("Abaixo do normal", "Below normal"), 5), (t!("Baixa", "Low"), 19)] {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("proc.priority"), Some(&nice.to_variant()));
        prio.append_item(&item);
    }
    control.append_submenu(Some(t!("Definir prioridade", "Set priority")), &prio);
    control.append(Some(t!("Pausar", "Pause")), Some("proc.stop"));
    control.append(Some(t!("Retomar", "Resume")), Some("proc.cont"));
    menu.append_section(None, &control);
    let info = gio::Menu::new();
    info.append(Some(t!("Abrir local do arquivo", "Open file location")), Some("proc.open-location"));
    info.append(Some(t!("Copiar linha de comando", "Copy command line")), Some("proc.copy-cmdline"));
    menu.append_section(None, &info);
    menu
}

impl ProcessesPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let inner = Rc::new_cyclic(|weak: &Weak<Inner>| Inner::build(ctx, weak));
        inner.connect(&inner);
        Self { inner }
    }
}

impl Inner {
    fn build(ctx: Rc<Ctx>, weak: &Weak<Inner>) -> Self {
        let root = gio::ListStore::new::<ProcRow>();
        let query: Rc<RefCell<String>> = Rc::default();
        let q = query.clone();
        let filter = gtk::CustomFilter::new(move |obj| {
            let q = q.borrow();
            q.is_empty() || obj.downcast_ref::<ProcRow>().is_some_and(|r| r.matches(&q))
        });
        let filtered = gtk::FilterListModel::new(Some(root.clone()), Some(filter.clone()));
        let tree = gtk::TreeListModel::new(filtered, false, false, |obj| obj.downcast_ref::<ProcRow>().and_then(ProcRow::children_model));

        let view = gtk::ColumnView::new(None::<gtk::SelectionModel>);
        view.add_css_class("data-table");
        view.set_reorderable(true);
        let sort_model = gtk::SortListModel::new(Some(tree), Some(gtk::TreeListRowSorter::new(view.sorter())));
        let section_sorter = gtk::CustomSorter::new(|a, b| {
            let g = |o: &glib::Object| proc_row(o).map_or(9, |r| r.group());
            g(a).cmp(&g(b)).into()
        });
        sort_model.set_section_sorter(Some(&section_sorter));
        let selection = gtk::SingleSelection::builder().model(&sort_model).autoselect(false).can_unselect(true).build();
        view.set_model(Some(&selection));

        // Cabeçalhos de seção: "Aplicativos (4)", ...
        let header_factory = gtk::SignalListItemFactory::new();
        header_factory.connect_setup(|_, obj| {
            let Some(h) = obj.downcast_ref::<gtk::ListHeader>() else { return };
            let label = gtk::Label::builder().xalign(0.0).build();
            label.add_css_class("section-header");
            h.set_child(Some(&label));
            row_prop(h, "group-label").bind(&label, "label", gtk::Widget::NONE);
        });
        view.set_header_factory(Some(&header_factory));

        // Colunas
        let specs: Vec<(&'static str, &'static str, gtk::ColumnViewColumn, gtk::Sorter, bool, i32)> = vec![
            ("name", t!("Nome", "Name"), name_column(weak), str_sorter("name"), true, -1),
            ("pid", "PID", text_column("PID", "pid-text", true, None, weak), num_sorter("pid"), true, 80),
            ("status", "Status", text_column("Status", "status", false, None, weak), str_sorter("status"), true, 120),
            ("user", t!("Usuário", "User"), text_column(t!("Usuário", "User"), "user", false, None, weak), str_sorter("user"), true, 100),
            ("cpu", "CPU", text_column("CPU", "cpu-text", true, Some("cpu-heat"), weak), num_sorter("cpu"), true, 80),
            ("mem", t!("Memória", "Memory"), text_column(t!("Memória", "Memory"), "mem-text", true, Some("mem-heat"), weak), num_sorter("mem"), true, 105),
            ("disk", t!("Disco", "Disk"), text_column(t!("Disco", "Disk"), "disk-text", true, None, weak), num_sorter("disk"), true, 95),
            ("threads", "Threads", text_column("Threads", "threads-text", true, None, weak), num_sorter("threads"), false, 80),
            ("nice", t!("Prioridade", "Priority"), text_column(t!("Prioridade", "Priority"), "nice-text", false, None, weak), num_sorter("nice"), false, 160),
            (
                "cmdline",
                t!("Linha de comando", "Command line"),
                text_column(t!("Linha de comando", "Command line"), "cmdline", false, None, weak),
                str_sorter("cmdline"),
                false,
                320,
            ),
        ];
        let mut cols = HashMap::new();
        let mut menu_specs = Vec::new();
        for (id, label, col, sorter, visible, width) in specs {
            col.set_sorter(Some(&sorter));
            col.set_id(Some(id));
            if width > 0 {
                col.set_fixed_width(width);
            }
            view.append_column(&col);
            menu_specs.push(ColumnSpec { id, label, column: col.clone(), default_visible: visible });
            cols.insert(id, col);
        }
        view.sort_by_column(Some(&cols["name"]), gtk::SortType::Ascending);

        // Cabeçalho da página
        let search = gtk::SearchEntry::builder()
            .placeholder_text(t!("Pesquisar por nome, PID, usuário ou comando", "Search by name, PID, user or command"))
            .width_chars(10)
            .max_width_chars(36)
            .build();
        let (f, q) = (filter.clone(), query.clone());
        search.connect_search_changed(move |e| {
            q.replace(e.text().trim().to_lowercase());
            f.changed(gtk::FilterChange::Different);
        });
        let end_button = gtk::Button::builder()
            .child(&adw::ButtonContent::builder().icon_name("process-stop-symbolic").label(t!("Finalizar tarefa", "End task")).build())
            .action_name("proc.end")
            .tooltip_text(t!("Finalizar o processo selecionado (Delete)", "End the selected process (Delete)"))
            .build();
        let columns_button = columns::menu_button(ID, &menu_specs, &ctx.settings);
        let head = header::build(Some(search.upcast_ref()), &[], &[columns_button.upcast_ref(), end_button.upcast_ref()]);

        let scroller = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();
        let nav = content_page(ID, t!("Processos", "Processes"), &head, &scroller);

        // Atalhos: Delete finaliza, Ctrl+F busca
        let keys = gtk::ShortcutController::new();
        keys.set_scope(gtk::ShortcutScope::Managed);
        keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Delete"), Some(gtk::NamedAction::new("proc.end"))));
        let s = search.clone();
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>f"),
            Some(gtk::CallbackAction::new(move |_, _| {
                s.grab_focus();
                glib::Propagation::Stop
            })),
        ));
        nav.add_controller(keys);

        let menu = gtk::PopoverMenu::from_model(Some(&context_menu()));
        menu.set_parent(&view);
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);

        Self {
            me: weak.clone(),
            my_uid: cp_core::monitor::Sampler::current_uid(),
            ctx,
            nav,
            root,
            rows: RefCell::default(),
            view,
            selection,
            last: RefCell::default(),
            apps: AppIndex::load(),
            generic_icon: gio::ThemedIcon::new("application-x-executable").upcast(),
            cols,
            actions: gio::SimpleActionGroup::new(),
            menu,
        }
    }

    fn connect(&self, rc: &Rc<Inner>) {
        let weak = Rc::downgrade(rc);
        let add = |name: &str, f: fn(&Inner)| {
            let action = gio::SimpleAction::new(name, None);
            let w = weak.clone();
            action.connect_activate(move |_, _| {
                if let Some(i) = w.upgrade() {
                    f(&i);
                }
            });
            self.actions.add_action(&action);
        };
        add("end", |i| i.end(Signal::Term, false));
        add("kill", |i| i.end(Signal::Kill, false));
        add("end-tree", |i| i.end(Signal::Term, true));
        add("stop", |i| i.end(Signal::Stop, false));
        add("cont", |i| i.end(Signal::Cont, false));
        add("open-location", Inner::open_location);
        add("copy-cmdline", |i| {
            if let Some(r) = i.selected() {
                i.view.clipboard().set_text(&r.cmdline());
                i.ctx.toast(t!("Linha de comando copiada", "Command line copied"));
            }
        });
        let prio = gio::SimpleAction::new_stateful("priority", Some(glib::VariantTy::INT32), &0.to_variant());
        let w = weak.clone();
        prio.connect_activate(move |_, param| {
            if let (Some(i), Some(nice)) = (w.upgrade(), param.and_then(|p| p.get::<i32>())) {
                i.set_priority(nice);
            }
        });
        self.actions.add_action(&prio);
        // t!("Forçar finalização", "Force end") no aviso: alvo "pid:start,pid:start"
        let force = gio::SimpleAction::new("force", Some(glib::VariantTy::STRING));
        let w = weak.clone();
        force.connect_activate(move |_, param| {
            let (Some(i), Some(list)) = (w.upgrade(), param.and_then(|p| p.get::<String>())) else { return };
            let targets: Vec<(i32, u64)> = list
                .split(',')
                .filter_map(|t| t.split_once(':'))
                .filter_map(|(p, s)| Some((p.parse().ok()?, s.parse().ok()?)))
                .filter(|(p, s)| still_running(*p, *s))
                .collect();
            i.send(targets.into_iter().map(|t| t.0).collect(), Signal::Kill);
        });
        self.actions.add_action(&force);
        self.nav.insert_action_group("proc", Some(&self.actions));

        let w = weak.clone();
        self.selection.connect_selected_item_notify(move |_| {
            if let Some(i) = w.upgrade() {
                i.update_actions();
            }
        });
        self.update_actions();
    }

    fn selected(&self) -> Option<ProcRow> {
        self.selection.selected_item().as_ref().and_then(proc_row)
    }

    fn update_actions(&self) {
        let row = self.selected();
        let protected = row.as_ref().is_none_or(|r| r.pid() <= 1 || r.kernel_thread());
        for name in ["end", "kill", "end-tree", "stop", "cont"] {
            self.set_enabled(name, !protected);
        }
        self.set_enabled("priority", !protected);
        self.set_enabled("copy-cmdline", row.is_some());
        self.set_enabled("open-location", row.as_ref().is_some_and(|r| r.exe().is_some()));
        if let (Some(r), Some(a)) = (row, self.actions.lookup_action("priority")) {
            a.change_state(&r.nice().to_variant());
        }
    }

    fn set_enabled(&self, name: &str, enabled: bool) {
        if let Some(a) = self.actions.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(enabled);
        }
    }

    fn icon_for(&self, p: &Process) -> gio::Icon {
        self.apps.for_process(p.exe.as_deref(), &p.name).and_then(|a| a.icon.clone()).unwrap_or_else(|| self.generic_icon.clone())
    }

    fn apply(&self, snap: &Snapshot) {
        let by_pid: HashMap<i32, &Process> = snap.processes.iter().map(|p| (p.pid, p)).collect();
        let total = snap.mem.total;
        let g = &snap.grouping;
        let labels = [
            tf!("Aplicativos ({})", "Apps ({})", g.apps.len()),
            tf!("Processos em segundo plano ({})", "Background processes ({})", g.background.len()),
            tf!("Processos do sistema ({})", "System processes ({})", g.system.len()),
        ];

        let mut rows = self.rows.borrow_mut();
        let mut keep: HashSet<Key> = HashSet::new();
        let mut added = Vec::new();
        for app in &g.apps {
            let Some(root) = by_pid.get(&app.root_pid).copied() else { continue };
            let key = (root.pid, root.start_time, true);
            keep.insert(key);
            let procs: Vec<&Process> = app.pids.iter().filter_map(|p| by_pid.get(p).copied()).collect();
            let info = self.apps.for_window(app.wm_class.as_deref(), app.wm_instance.as_deref(), root.exe.as_deref(), &root.name);
            let name = info.map(|i| i.name.clone()).or_else(|| app.wm_class.clone()).unwrap_or_else(|| root.name.to_string());
            let row = rows.entry(key).or_insert_with(|| {
                let r = ProcRow::new_app(root);
                added.push(r.clone());
                r
            });
            row.set_icon(Some(info.and_then(|i| i.icon.as_ref()).unwrap_or(&self.generic_icon)));
            row.update_app(&name, root, &procs, total, &|p| Some(self.icon_for(p)));
            row.set_group(GROUP_APPS, &labels[0]);
        }
        for (group, pids) in [(GROUP_BACKGROUND, &g.background), (GROUP_SYSTEM, &g.system)] {
            for pid in pids {
                let Some(p) = by_pid.get(pid).copied() else { continue };
                let key = (p.pid, p.start_time, false);
                keep.insert(key);
                let row = rows.entry(key).or_insert_with(|| {
                    let r = ProcRow::new_process(p);
                    r.set_icon(Some(&self.icon_for(p)));
                    added.push(r.clone());
                    r
                });
                row.update_process(p, total);
                row.set_group(group, &labels[group as usize]);
            }
        }
        rows.retain(|k, _| keep.contains(k));
        drop(rows);
        self.root.retain(|o| o.downcast_ref::<ProcRow>().is_some_and(|r| keep.contains(&r.key())));
        if !added.is_empty() {
            self.root.extend_from_slice(&added);
        }
        // A lista se ancora no primeiro item e deixa o cabeçalho da primeira
        // seção ("Aplicativos") logo acima da área visível: enquanto o usuário
        // estiver no topo, mantém a rolagem em 0.
        if let Some(adj) = self.view.vadjustment()
            && adj.value() > 0.0
            && adj.value() < 90.0
        {
            adj.set_value(0.0);
        }

        // Totais no título das colunas, como no Windows
        let mem_pct = if total == 0 { 0.0 } else { snap.mem.used() as f64 / total as f64 * 100.0 };
        let disk_pct = snap.disks.iter().map(|d| f64::from(d.active)).fold(0.0, f64::max);
        self.cols["cpu"].set_title(Some(&format!("{}\nCPU", format::percent(f64::from(snap.cpu.total)))));
        self.cols["mem"].set_title(Some(&tf!("{}\nMemória", "{}\nMemory", format::percent(mem_pct))));
        self.cols["disk"].set_title(Some(&tf!("{}\nDisco", "{}\nDisk", format::percent(disk_pct))));

        let sorted_by_dynamic = self
            .view
            .sorter()
            .and_downcast::<gtk::ColumnViewSorter>()
            .and_then(|s| s.primary_sort_column())
            .and_then(|c| c.id())
            .is_some_and(|id| DYNAMIC.contains(&id.as_str()));
        if sorted_by_dynamic && let Some(s) = self.view.sorter() {
            s.changed(gtk::SorterChange::Different);
        }
        self.update_actions();
    }

    /// PID + descendentes, pela última amostra.
    fn tree_of(&self, pid: i32) -> Vec<i32> {
        let Some(snap) = self.last.borrow().clone() else { return vec![pid] };
        let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
        for p in &snap.processes {
            children.entry(p.ppid).or_default().push(p.pid);
        }
        let mut out = vec![pid];
        let mut i = 0;
        while i < out.len() && out.len() < 10_000 {
            out.extend(children.get(&out[i]).into_iter().flatten().copied());
            i += 1;
        }
        out
    }

    fn end(&self, sig: Signal, tree: bool) {
        let Some(row) = self.selected() else { return };
        let pids = if tree { self.tree_of(row.pid()) } else { row.pids() };
        let snap = self.last.borrow().clone();
        let procs: Vec<Process> =
            snap.as_ref().map(|s| s.processes.iter().filter(|p| pids.contains(&p.pid)).cloned().collect()).unwrap_or_default();
        if procs.iter().any(|p| p.pid <= 1 || p.kernel_thread) {
            self.ctx.toast(t!("Processo protegido: o PID 1 e as threads do kernel não podem ser finalizados.", "Protected process: PID 1 and kernel threads cannot be ended."));
            return;
        }
        let critical: Vec<String> = procs.iter().filter(|p| is_critical(&p.name)).map(|p| p.name.to_string()).collect();
        let foreign = procs.iter().any(|p| p.uid != self.my_uid);
        let name = row.name();
        let pids: Vec<i32> = procs.iter().map(|p| p.pid).collect();

        let verb = match sig {
            Signal::Term => t!("Finalizar", "End"),
            Signal::Kill => t!("Forçar a finalização de", "Force end"),
            Signal::Stop => t!("Pausar", "Pause"),
            Signal::Cont => t!("Retomar", "Resume"),
        };
        let needs_confirm = !critical.is_empty() || (foreign && sig != Signal::Cont) || tree || sig == Signal::Kill;
        if !needs_confirm {
            self.send(pids, sig);
            return;
        }
        let mut body = String::new();
        if !critical.is_empty() {
            body.push_str(&tf!("Atenção: {} é essencial para a sessão ou para o sistema. Finalizar pode encerrar sua sessão, o som ou a rede.\n\n", "Warning: {} is essential for the session or the system. Ending it may close your session, sound or network.\n\n",
                critical.join(", ")
            ));
        }
        if foreign {
            body.push_str(t!("O processo pertence a outro usuário: será pedida a senha de administrador.\n\n", "The process belongs to another user: the administrator password will be requested.\n\n"));
        }
        if tree || pids.len() > 1 {
            body.push_str(&tf!("{} processos serão afetados.", "{} processes will be affected.", pids.len()));
        }
        if sig == Signal::Kill {
            body.push_str(t!("\nForçar a finalização não deixa o programa salvar o que estiver aberto.", "\nForcing it to end doesn't let the program save what is open."));
        }
        let dialog = adw::AlertDialog::new(Some(&format!("{verb} “{name}”?")), Some(body.trim()));
        dialog.add_responses(&[("cancel", t!("Cancelar", "Cancel")), ("ok", verb)]);
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let ctx = self.ctx.clone();
        let weak = self.me.clone();
        dialog.connect_response(None, move |_, resp| {
            if resp == "ok"
                && let Some(i) = weak.upgrade()
            {
                i.send(pids.clone(), sig);
            }
        });
        dialog.present(Some(&ctx.window));
    }

    fn send(&self, pids: Vec<i32>, sig: Signal) {
        let ctx = self.ctx.clone();
        let starts: Vec<(i32, u64)> = self
            .last
            .borrow()
            .as_ref()
            .map(|s| s.processes.iter().filter(|p| pids.contains(&p.pid)).map(|p| (p.pid, p.start_time)).collect())
            .unwrap_or_default();
        glib::spawn_future_local(async move {
            for pid in &pids {
                if let Err(e) = privileged::signal(*pid, sig).await {
                    ctx.toast(&tf!("Não foi possível: {e}", "Could not: {e}"));
                    return;
                }
            }
            ctx.sampler.refresh();
            if sig != Signal::Term {
                return;
            }
            // Se não saiu em 3 s, oferece forçar
            glib::timeout_future_seconds(3).await;
            let alive: Vec<String> = starts.iter().filter(|(p, s)| still_running(*p, *s)).map(|(p, s)| format!("{p}:{s}")).collect();
            if !alive.is_empty() {
                let toast = adw::Toast::builder()
                    .title(t!("O processo ainda não foi encerrado", "The process has not ended yet"))
                    .button_label(t!("Forçar finalização", "Force end"))
                    .action_name("proc.force")
                    .action_target(&alive.join(",").to_variant())
                    .timeout(10)
                    .build();
                ctx.toasts.add_toast(toast);
            }
        });
    }

    fn set_priority(&self, nice: i32) {
        let Some(row) = self.selected() else { return };
        let ctx = self.ctx.clone();
        let pids = row.pids();
        glib::spawn_future_local(async move {
            for pid in pids {
                if let Err(e) = privileged::renice(pid, nice).await {
                    ctx.toast(&tf!("Não foi possível mudar a prioridade: {e}", "Could not change the priority: {e}"));
                    return;
                }
            }
            ctx.sampler.refresh();
        });
    }

    fn open_location(&self) {
        let Some(exe) = self.selected().and_then(|r| r.exe()) else { return };
        let ctx = self.ctx.clone();
        gtk::FileLauncher::new(Some(&gio::File::for_path(&exe))).open_containing_folder(
            Some(&self.ctx.window),
            None::<&gio::Cancellable>,
            move |r| {
                if let Err(e) = r {
                    ctx.toast(&tf!("Não foi possível abrir a pasta: {e}", "Could not open the folder: {e}"));
                }
            },
        );
    }
}

/// O processo `pid` ainda é o mesmo (mesmo start_time) e está vivo?
fn still_running(pid: i32, start: u64) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|t| parse_stat_line(&t))
        .is_some_and(|s| s.start_time == start && s.state != 'Z')
}

impl Page for ProcessesPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Processos", "Processes")
    }
    fn icon(&self) -> &'static str {
        "cp-processes-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn on_snapshot(&self, snap: &Arc<Snapshot>) {
        self.inner.last.replace(Some(snap.clone()));
        if self.inner.ctx.is_current(ID) && self.inner.nav.is_mapped() {
            self.inner.apply(snap);
        }
    }
    fn shown(&self) {
        let last = self.inner.last.borrow().clone();
        if let Some(s) = last {
            self.inner.apply(&s);
        }
    }
}
