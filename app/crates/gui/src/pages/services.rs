//! Serviços: units `.service` do systemd (do sistema e do usuário), com
//! iniciar, parar, reiniciar e tipo de inicialização, como o services.msc.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use cp_core::services::{self, Service, Unit, merge, unit_description};
use gtk::{gio, glib, pango};

use super::svc_row::SvcRow;
use super::{Ctx, Page, content_page};
use crate::systemd::{self, Action, Scope};
use crate::widgets::columns::{self, ColumnSpec};
use crate::widgets::header;
use crate::widgets::table::{self, OnContext};

const ID: &str = "services";
const REFRESH_SECS: u32 = 3;
/// Os arquivos de unit são relidos a cada N atualizações (o systemd varre
/// os diretórios a cada chamada).
const FILES_EVERY: u32 = 10;

pub struct ServicesPage {
    inner: Rc<Inner>,
}

struct Inner {
    me: Weak<Inner>,
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    stack: gtk::Stack,
    error: adw::StatusPage,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    summary: gtk::Label,
    actions: gio::SimpleActionGroup,
    /// 0 todos, 1 em execução, 2 parados, 3 com falha
    show: Rc<Cell<u32>>,
    scope: Cell<Scope>,
    rows: RefCell<HashMap<String, SvcRow>>,
    files: RefCell<Vec<(String, String)>>,
    descriptions: RefCell<HashMap<String, Option<String>>>,
    loading: Cell<bool>,
    ticks: Cell<u32>,
    /// Muda ao trocar Sistema/Usuário: invalida leituras em andamento.
    generation: Cell<u64>,
}

fn keep(row: &SvcRow, show: u32, query: &str) -> bool {
    let (active, _) = row.states();
    let ok = match show {
        1 => matches!(active.as_str(), "active" | "activating" | "reloading"),
        2 => active == "inactive",
        3 => active == "failed",
        _ => true,
    };
    ok && row.matches(query)
}

impl ServicesPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let inner = Rc::new_cyclic(|weak| Inner::build(ctx, weak));
        inner.connect();
        Self { inner }
    }
}

impl Inner {
    fn state_column(on_ctx: &OnContext) -> gtk::ColumnViewColumn {
        let f = gtk::SignalListItemFactory::new();
        let on_ctx = on_ctx.clone();
        f.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let l = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            cell.set_child(Some(&l));
            table::prop::<SvcRow>(cell, "state").bind(&l, "label", gtk::Widget::NONE);
            table::prop::<SvcRow>(cell, "raw-state").bind(&l, "tooltip-text", gtk::Widget::NONE);
            table::prop::<SvcRow>(cell, "state-class")
                .chain_closure_with_callback(|args| {
                    let c: String = args[1].get().unwrap_or_default();
                    if c.is_empty() { Vec::<String>::new() } else { vec![c] }
                })
                .bind(&l, "css-classes", gtk::Widget::NONE);
            table::attach(cell, l.upcast_ref(), &on_ctx);
        });
        gtk::ColumnViewColumn::builder().title(t!("Estado", "State")).factory(&f).resizable(true).fixed_width(130).build()
    }

    fn build(ctx: Rc<Ctx>, weak: &Weak<Inner>) -> Self {
        let store = gio::ListStore::new::<SvcRow>();
        let show: Rc<Cell<u32>> = Rc::default();
        let query: Rc<RefCell<String>> = Rc::default();
        let (sh, q) = (show.clone(), query.clone());
        let filter = gtk::CustomFilter::new(move |o| o.downcast_ref::<SvcRow>().is_some_and(|r| keep(r, sh.get(), &q.borrow())));
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), None::<gtk::Sorter>);
        let selection = gtk::SingleSelection::builder().model(&sorted).autoselect(false).can_unselect(true).build();
        let view = gtk::ColumnView::builder().model(&selection).reorderable(true).build();
        view.add_css_class("data-table");
        sorted.set_sorter(view.sorter().as_ref());

        let menu_model = gio::Menu::new();
        let run = gio::Menu::new();
        run.append(Some(t!("Iniciar", "Start")), Some("svc.start"));
        run.append(Some(t!("Parar", "Stop")), Some("svc.stop"));
        run.append(Some(t!("Reiniciar", "Restart")), Some("svc.restart"));
        menu_model.append_section(None, &run);
        let boot = gio::Menu::new();
        boot.append(Some(t!("Iniciar automaticamente", "Start automatically")), Some("svc.enable"));
        boot.append(Some(t!("Iniciar só manualmente", "Start manually only")), Some("svc.disable"));
        menu_model.append_section(None, &boot);
        let more = gio::Menu::new();
        more.append(Some(t!("Abrir local do arquivo", "Open file location")), Some("svc.open-file"));
        more.append(Some(t!("Copiar nome", "Copy name")), Some("svc.copy-name"));
        more.append(Some(t!("Copiar comando do log", "Copy log command")), Some("svc.copy-log"));
        menu_model.append_section(None, &more);
        let on_ctx = table::context_menu(&view, &selection, &menu_model);

        let col = |title: &str, p: &'static str, numeric: bool, tip: bool| table::text_column::<SvcRow>(title, p, numeric, tip, &on_ctx);
        let name = col(t!("Nome", "Name"), "name", false, true);
        name.set_fixed_width(220);
        let description = col(t!("Descrição", "Description"), "description", false, true);
        description.set_expand(true);
        let state = Self::state_column(&on_ctx);
        let startup = col(t!("Inicialização", "Startup type"), "startup", false, false);
        startup.set_fixed_width(130);
        let pid = col("PID", "pid-text", true, false);
        pid.set_fixed_width(80);
        let unit = col(t!("Unidade", "Unit"), "unit", false, true);
        let raw = col(t!("Estado (systemd)", "State (systemd)"), "raw-state", false, false);
        let path = col(t!("Arquivo", "File"), "path", false, true);
        let specs = [
            ("name", t!("Nome", "Name"), &name, true, table::sorter::<SvcRow>("name", false)),
            ("description", t!("Descrição", "Description"), &description, true, table::sorter::<SvcRow>("description", false)),
            ("state", t!("Estado", "State"), &state, true, table::sorter::<SvcRow>("state-rank", true)),
            ("startup", t!("Inicialização", "Startup type"), &startup, true, table::sorter::<SvcRow>("startup", false)),
            ("pid", "PID", &pid, true, table::sorter::<SvcRow>("pid", true)),
            ("unit", t!("Unidade", "Unit"), &unit, false, table::sorter::<SvcRow>("unit", false)),
            ("raw", t!("Estado (systemd)", "State (systemd)"), &raw, false, table::sorter::<SvcRow>("raw-state", false)),
            ("path", t!("Arquivo", "File"), &path, false, table::sorter::<SvcRow>("path", false)),
        ];
        let mut menu_specs = Vec::new();
        for (id, label, c, default_visible, sorter) in specs {
            c.set_id(Some(id));
            c.set_sorter(Some(&sorter));
            view.append_column(c);
            menu_specs.push(ColumnSpec { id, label, column: c.clone(), default_visible });
        }
        view.sort_by_column(Some(&name), gtk::SortType::Ascending);

        // Barra de ferramentas
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        toolbar.add_css_class("toolbar");
        let system = gtk::ToggleButton::builder()
            .label(t!("Sistema", "System"))
            .active(true)
            .tooltip_text(t!("Serviços do sistema (pedem senha de administrador)", "System services (ask for the administrator password)"))
            .build();
        let user =
            gtk::ToggleButton::builder().label(t!("Usuário", "User")).group(&system).tooltip_text(t!("Serviços da sua sessão (systemd --user)", "Services of your session (systemd --user)")).build();
        let scope_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        scope_box.add_css_class("linked");
        scope_box.append(&system);
        scope_box.append(&user);
        toolbar.append(&scope_box);
        let show_drop = gtk::DropDown::from_strings(&[t!("Todos", "All"), t!("Em execução", "Running"), t!("Parados", "Stopped"), t!("Com falha", "Failed")]);
        let (sh, f) = (show.clone(), filter.clone());
        show_drop.connect_selected_notify(move |d| {
            sh.set(d.selected());
            f.changed(gtk::FilterChange::Different);
        });
        toolbar.append(&gtk::Label::new(Some(t!("Mostrar:", "Show:"))));
        toolbar.append(&show_drop);
        toolbar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        for (icon, tip, action) in [
            ("media-playback-start-symbolic", t!("Iniciar o serviço", "Start the service"), "svc.start"),
            ("media-playback-stop-symbolic", t!("Parar o serviço", "Stop the service"), "svc.stop"),
            ("media-playlist-repeat-symbolic", t!("Reiniciar o serviço", "Restart the service"), "svc.restart"),
        ] {
            let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).action_name(action).build();
            b.add_css_class("flat");
            toolbar.append(&b);
        }
        let boot_menu = gio::Menu::new();
        boot_menu.append(Some(t!("Automática (inicia com o sistema)", "Automatic (starts with the system)")), Some("svc.enable"));
        boot_menu.append(Some(t!("Manual (só quando pedido)", "Manual (only when requested)")), Some("svc.disable"));
        let boot_button =
            gtk::MenuButton::builder().label(t!("Inicialização", "Startup type")).menu_model(&boot_menu).tooltip_text(t!("Mudar o tipo de inicialização", "Change the startup type")).build();
        boot_button.add_css_class("flat");
        toolbar.append(&boot_button);

        // Cabeçalho
        let search =
            gtk::SearchEntry::builder().placeholder_text(t!("Pesquisar por nome ou descrição", "Search by name or description")).width_chars(10).max_width_chars(36).build();
        let (q, f) = (query.clone(), filter.clone());
        search.connect_search_changed(move |e| {
            q.replace(e.text().trim().to_lowercase());
            f.changed(gtk::FilterChange::Different);
        });
        let reload =
            gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t!("Atualizar a lista", "Refresh the list")).action_name("svc.reload").build();
        let cols = columns::menu_button(ID, &menu_specs, &ctx.settings);
        let head = header::build(Some(search.upcast_ref()), &[reload.upcast_ref()], &[cols.upcast_ref()]);

        let summary = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        summary.add_css_class("dim-label");
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        footer.add_css_class("toolbar");
        footer.append(&summary);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&toolbar);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&gtk::ScrolledWindow::builder().child(&view).vexpand(true).build());
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&footer);

        let loading = adw::StatusPage::builder().title(t!("Lendo serviços…", "Reading services…")).build();
        loading.set_child(Some(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build()));
        let retry = gtk::Button::builder().label(t!("Tentar de novo", "Try again")).halign(gtk::Align::Center).action_name("svc.reload").build();
        retry.add_css_class("pill");
        let error = adw::StatusPage::builder()
            .icon_name("dialog-error-symbolic")
            .title(t!("Não foi possível falar com o systemd", "Could not talk to systemd"))
            .child(&retry)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&body, Some("table"));
        stack.add_named(&error, Some("error"));
        let nav = content_page(ID, t!("Serviços", "Services"), &head, &stack);

        let w = weak.clone();
        user.connect_toggled(move |b| {
            if let Some(i) = w.upgrade() {
                i.set_scope(if b.is_active() { Scope::User } else { Scope::System });
            }
        });

        Self {
            me: weak.clone(),
            ctx,
            nav,
            stack,
            error,
            store,
            filter,
            filtered,
            selection,
            view,
            summary,
            actions: gio::SimpleActionGroup::new(),
            show,
            scope: Cell::new(Scope::System),
            rows: RefCell::default(),
            files: RefCell::default(),
            descriptions: RefCell::default(),
            loading: Cell::new(false),
            ticks: Cell::new(0),
            generation: Cell::new(0),
        }
    }

    fn connect(&self) {
        let g = &self.actions;
        let w = || self.me.clone();
        table::add_action(g, "reload", w(), |i| i.refresh(true));
        table::add_action(g, "start", w(), |i| i.act(Action::Start));
        table::add_action(g, "stop", w(), |i| i.act(Action::Stop));
        table::add_action(g, "restart", w(), |i| i.act(Action::Restart));
        table::add_action(g, "enable", w(), |i| i.act(Action::Enable));
        table::add_action(g, "disable", w(), |i| i.act(Action::Disable));
        table::add_action(g, "open-file", w(), |i| {
            let Some(path) = i.selected().and_then(|s| s.path) else { return };
            let ctx = i.ctx.clone();
            gtk::FileLauncher::new(Some(&gio::File::for_path(&path))).open_containing_folder(
                Some(&i.ctx.window),
                None::<&gio::Cancellable>,
                move |r| {
                    if let Err(e) = r {
                        ctx.toast(&tf!("Não foi possível abrir: {e}", "Could not open: {e}"));
                    }
                },
            );
        });
        table::add_action(g, "copy-name", w(), |i| {
            if let Some(s) = i.selected() {
                i.view.clipboard().set_text(&s.name);
                i.ctx.toast(t!("Nome do serviço copiado", "Service name copied"));
            }
        });
        table::add_action(g, "copy-log", w(), |i| {
            if let Some(s) = i.selected() {
                let user = if i.scope.get() == Scope::User { "--user " } else { "" };
                i.view.clipboard().set_text(&format!("journalctl {user}-b -u {}", s.name));
                i.ctx.toast(t!("Comando copiado: cole no terminal para ver o log", "Command copied: paste it in a terminal to see the log"));
            }
        });
        self.nav.insert_action_group("svc", Some(&self.actions));

        let w = self.me.clone();
        self.selection.connect_selected_notify(move |_| {
            if let Some(i) = w.upgrade() {
                i.update_actions();
            }
        });
        let w = self.me.clone();
        self.filtered.connect_items_changed(move |_, _, _, _| {
            if let Some(i) = w.upgrade() {
                i.update_summary();
            }
        });
        let w = self.me.clone();
        glib::timeout_add_seconds_local(REFRESH_SECS, move || {
            let Some(i) = w.upgrade() else { return glib::ControlFlow::Break };
            if i.ctx.is_current(ID) && i.ctx.window.is_visible() && i.store.n_items() > 0 {
                i.refresh(false);
            }
            glib::ControlFlow::Continue
        });
        self.update_actions();
    }

    fn selected_row(&self) -> Option<SvcRow> {
        self.selection.selected_item().and_downcast::<SvcRow>()
    }

    fn selected(&self) -> Option<Service> {
        self.selected_row().map(|r| r.service())
    }

    fn update_actions(&self) {
        let s = self.selected();
        let on = |name: &str, f: &dyn Fn(&Service) -> bool| table::set_enabled(&self.actions, name, s.as_ref().is_some_and(f));
        on("start", &|s| !s.is_active() && !s.is_masked());
        on("stop", &|s| s.is_active());
        on("restart", &|s| s.is_active());
        on("enable", &|s| s.can_enable());
        on("disable", &|s| s.can_disable());
        on("open-file", &|s| s.path.is_some());
        on("copy-name", &|_| true);
        on("copy-log", &|_| true);
    }

    fn update_summary(&self) {
        let rows = self.rows.borrow();
        let total = rows.len();
        let (mut running, mut failed) = (0, 0);
        for r in rows.values() {
            let (active, sub) = r.states();
            running += usize::from(active == "active" && sub == "running");
            failed += usize::from(active == "failed");
        }
        let mut text = tf!("{total} serviços · {running} em execução", "{total} services · {running} running");
        if failed > 0 {
            text.push_str(&tf!(" · {failed} com falha", " · {failed} failed"));
        }
        let shown = self.filtered.n_items() as usize;
        if shown != total {
            text.push_str(&tf!(" · mostrando {shown}", " · showing {shown}"));
        }
        self.summary.set_label(&text);
    }

    fn set_scope(&self, scope: Scope) {
        if self.scope.get() == scope {
            return;
        }
        self.scope.set(scope);
        self.generation.set(self.generation.get() + 1);
        self.rows.borrow_mut().clear();
        self.files.borrow_mut().clear();
        self.store.remove_all();
        self.stack.set_visible_child_name("loading");
        self.refresh(true);
    }

    fn refresh(&self, full: bool) {
        if self.loading.get() {
            return;
        }
        self.loading.set(true);
        let need_files = full || self.files.borrow().is_empty() || self.ticks.get().is_multiple_of(FILES_EVERY);
        self.ticks.set(self.ticks.get().wrapping_add(1));
        let (w, scope, generation) = (self.me.clone(), self.scope.get(), self.generation.get());
        glib::spawn_future_local(async move {
            let units = systemd::units(scope).await;
            let files = if need_files { Some(systemd::unit_files(scope).await) } else { None };
            let Some(i) = w.upgrade() else { return };
            i.loading.set(false);
            if i.generation.get() != generation {
                i.refresh(true);
                return;
            }
            match (units, files) {
                (Err(e), _) | (_, Some(Err(e))) => i.fail(&e),
                (Ok(units), files) => {
                    if let Some(Ok(f)) = files {
                        i.files.replace(f);
                    }
                    i.apply(units);
                }
            }
        });
    }

    fn fail(&self, msg: &str) {
        if self.store.n_items() == 0 {
            self.error.set_description(Some(msg));
            self.stack.set_visible_child_name("error");
        }
    }

    fn apply(&self, units: Vec<Unit>) {
        let services = {
            let mut cache = self.descriptions.borrow_mut();
            merge(units, self.files.borrow().clone(), |p| {
                cache.entry(p.to_string()).or_insert_with(|| std::fs::read_to_string(p).ok().and_then(|t| unit_description(&t))).clone()
            })
        };
        let mut changed_state = false;
        let mut added = Vec::new();
        let seen: HashSet<String> = services.iter().map(|s| s.name.clone()).collect();
        let mut gone = false;
        {
            let mut rows = self.rows.borrow_mut();
            for s in services {
                match rows.get(&s.name) {
                    Some(r) => {
                        let before = r.raw_state();
                        r.update(s);
                        changed_state |= before != r.raw_state();
                    }
                    None => {
                        let r = SvcRow::new(s);
                        rows.insert(r.unit(), r.clone());
                        added.push(r);
                    }
                }
            }
            if rows.len() != seen.len() {
                rows.retain(|k, _| seen.contains(k));
                gone = true;
            }
        }
        // fora do borrow: remover do store avisa o rodapé, que lê `rows`
        if gone {
            for pos in (0..self.store.n_items()).rev() {
                if let Some(r) = self.store.item(pos).and_downcast::<SvcRow>()
                    && !seen.contains(&r.unit())
                {
                    self.store.remove(pos);
                }
            }
        }
        if !added.is_empty() {
            self.store.extend_from_slice(&added);
        }
        if changed_state {
            if self.show.get() != 0 {
                self.filter.changed(gtk::FilterChange::Different);
            }
            let primary =
                self.view.sorter().and_downcast::<gtk::ColumnViewSorter>().and_then(|s| s.primary_sort_column()).and_then(|c| c.id());
            if primary.is_some_and(|id| id == "state" || id == "pid" || id == "raw")
                && let Some(s) = self.view.sorter()
            {
                s.changed(gtk::SorterChange::Different);
            }
        }
        self.stack.set_visible_child_name("table");
        self.update_summary();
        self.update_actions();
        self.fetch_pids();
    }

    fn fetch_pids(&self) {
        let todo: Vec<SvcRow> = self.rows.borrow().values().filter(|r| r.needs_pid()).cloned().collect();
        if todo.is_empty() {
            return;
        }
        for r in &todo {
            r.mark_pid_known();
        }
        let scope = self.scope.get();
        glib::spawn_future_local(async move {
            for r in todo {
                let pid = systemd::main_pid(scope, &r.unit()).await;
                r.set_pid(pid);
            }
        });
    }

    fn act(&self, action: Action) {
        let Some(s) = self.selected() else { return };
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let Some(i) = w.upgrade() else { return };
            let risky = matches!(action, Action::Stop | Action::Restart | Action::Disable);
            if risky && services::is_critical(&s.name) && !i.confirm_critical(&s, action).await {
                return;
            }
            let scope = i.scope.get();
            drop(i);
            let result = systemd::run(scope, action, &s.name).await;
            let Some(i) = w.upgrade() else { return };
            let name = s.short_name();
            match result {
                Ok(()) => i.ctx.toast(&format!("“{name}” {}", action.done())),
                Err(e) if e == systemd::denied() => i.ctx.toast(&tf!("Não foi possível {} “{name}”: {e}", "Could not {} “{name}”: {e}", action.verb())),
                Err(e) => {
                    let body = if e.ends_with("journalctl -u") { format!("{e} {}", s.name) } else { e };
                    let d = adw::AlertDialog::builder().heading(tf!("Não foi possível {} “{name}”", "Could not {} “{name}”", action.verb())).body(body).build();
                    d.add_response("ok", t!("Fechar", "Close"));
                    d.present(Some(&i.ctx.window));
                }
            }
            if i.scope.get() == scope {
                i.refresh(matches!(action, Action::Enable | Action::Disable));
            }
        });
    }

    async fn confirm_critical(&self, s: &Service, action: Action) -> bool {
        let dialog = adw::AlertDialog::builder()
            .heading(format!("{} “{}”?", capitalize(action.verb()), s.short_name()))
            .body(t!(
                "Este serviço é essencial para o sistema ou para a sessão. \
                 Mexer nele pode derrubar a rede, o som, a tela de login ou a própria sessão.",
                "This service is essential for the system or the session. \
                 Changing it may bring down the network, sound, the login screen or the session itself."
            ))
            .close_response("cancel")
            .default_response("cancel")
            .build();
        dialog.add_response("cancel", t!("Cancelar", "Cancel"));
        dialog.add_response("go", &tf!("{} mesmo assim", "{} anyway", capitalize(action.verb())));
        dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
        dialog.choose_future(Some(&self.ctx.window)).await == "go"
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl Page for ServicesPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Serviços", "Services")
    }
    fn icon(&self) -> &'static str {
        "cp-services-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn shown(&self) {
        if self.inner.store.n_items() == 0 {
            self.inner.stack.set_visible_child_name("loading");
            self.inner.refresh(true);
        } else {
            self.inner.refresh(false);
        }
    }
}
