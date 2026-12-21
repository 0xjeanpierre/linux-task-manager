//! Inicialização: programas que abrem junto com a sessão (XDG autostart),
//! como a aba "Inicializar" do Gerenciador de Tarefas do Windows. Ligar e
//! desligar grava só em `~/.config/autostart` (sem senha).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use cp_core::HostRoot;
use cp_core::autostart::{self, Entry};
use cp_core::inventory::Options;
use cp_core::inventory::dpkg::{self, Ownership};
use gtk::{gio, glib, pango};

use super::auto_row::AutoRow;
use super::{Ctx, Page, content_page};
use crate::widgets::columns::{self, ColumnSpec};
use crate::widgets::header;
use crate::widgets::table::{self, OnContext};

const ID: &str = "startup";

pub struct StartupPage {
    inner: Rc<Inner>,
}

struct Inner {
    me: Weak<Inner>,
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    store: gio::ListStore,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    summary: gtk::Label,
    toggle: gtk::Button,
    toggle_label: adw::ButtonContent,
    actions: gio::SimpleActionGroup,
    rows: RefCell<HashMap<String, AutoRow>>,
    /// Arquivo de /etc/xdg/autostart → pacote (lido em segundo plano).
    owners: RefCell<Option<HashMap<String, String>>>,
    owners_loading: Cell<bool>,
    home: Option<String>,
}

fn keep(row: &AutoRow, show: u32, query: &str) -> bool {
    let (applies, enabled) = row.flags();
    let ok = match show {
        0 => applies,
        1 => applies && enabled,
        2 => applies && !enabled,
        _ => true,
    };
    ok && row.matches(query)
}

fn desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

impl StartupPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let inner = Rc::new_cyclic(|weak| Inner::build(ctx, weak));
        inner.connect();
        Self { inner }
    }
}

impl Inner {
    fn status_column(on_ctx: &OnContext) -> gtk::ColumnViewColumn {
        let f = gtk::SignalListItemFactory::new();
        let on_ctx = on_ctx.clone();
        f.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let l = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            cell.set_child(Some(&l));
            table::prop::<AutoRow>(cell, "status").bind(&l, "label", gtk::Widget::NONE);
            table::prop::<AutoRow>(cell, "status-class")
                .chain_closure_with_callback(|args| {
                    let c: String = args[1].get().unwrap_or_default();
                    if c.is_empty() { Vec::<String>::new() } else { vec![c] }
                })
                .bind(&l, "css-classes", gtk::Widget::NONE);
            table::attach(cell, l.upcast_ref(), &on_ctx);
        });
        gtk::ColumnViewColumn::builder().title("Status").factory(&f).resizable(true).fixed_width(120).build()
    }

    fn build(ctx: Rc<Ctx>, weak: &Weak<Inner>) -> Self {
        let store = gio::ListStore::new::<AutoRow>();
        let show: Rc<Cell<u32>> = Rc::default();
        let query: Rc<RefCell<String>> = Rc::default();
        let (sh, q) = (show.clone(), query.clone());
        let filter = gtk::CustomFilter::new(move |o| o.downcast_ref::<AutoRow>().is_some_and(|r| keep(r, sh.get(), &q.borrow())));
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), None::<gtk::Sorter>);
        let selection = gtk::SingleSelection::builder().model(&sorted).autoselect(false).can_unselect(true).build();
        let view = gtk::ColumnView::builder().model(&selection).reorderable(true).build();
        view.add_css_class("data-table");
        sorted.set_sorter(view.sorter().as_ref());

        let menu_model = gio::Menu::new();
        let main = gio::Menu::new();
        main.append(Some(t!("Ativar", "Enable")), Some("auto.enable"));
        main.append(Some(t!("Desativar", "Disable")), Some("auto.disable"));
        menu_model.append_section(None, &main);
        let fix = gio::Menu::new();
        fix.append(Some(t!("Restaurar o padrão do sistema", "Restore system default")), Some("auto.restore"));
        fix.append(Some(t!("Remover da inicialização…", "Remove from startup…")), Some("auto.remove"));
        menu_model.append_section(None, &fix);
        let more = gio::Menu::new();
        more.append(Some(t!("Abrir local do arquivo", "Open file location")), Some("auto.open-file"));
        more.append(Some(t!("Copiar comando", "Copy command")), Some("auto.copy-command"));
        menu_model.append_section(None, &more);
        let on_ctx = table::context_menu(&view, &selection, &menu_model);

        let col = |title: &str, p: &'static str, tip: bool| table::text_column::<AutoRow>(title, p, false, tip, &on_ctx);
        let name = table::icon_column::<AutoRow>(t!("Nome", "Name"), "icon", "name", "tooltip", &on_ctx);
        name.set_expand(false);
        name.set_fixed_width(300);
        let status = Self::status_column(&on_ctx);
        let package = col(t!("Pacote", "Package"), "package", true);
        package.set_fixed_width(200);
        let command = col(t!("Comando", "Command"), "command", true);
        command.set_expand(true);
        let origin = col(t!("Origem", "Origin"), "origin", false);
        origin.set_fixed_width(150);
        let path = col(t!("Arquivo", "File"), "path", true);
        let specs = [
            ("name", t!("Nome", "Name"), &name, true, table::sorter::<AutoRow>("name", false)),
            ("status", "Status", &status, true, table::sorter::<AutoRow>("status-rank", true)),
            ("package", t!("Pacote", "Package"), &package, true, table::sorter::<AutoRow>("package", false)),
            ("command", t!("Comando", "Command"), &command, true, table::sorter::<AutoRow>("command", false)),
            ("origin", t!("Origem", "Origin"), &origin, true, table::sorter::<AutoRow>("origin", false)),
            ("path", t!("Arquivo", "File"), &path, false, table::sorter::<AutoRow>("path", false)),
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
        let show_drop = gtk::DropDown::from_strings(&[t!("Deste ambiente", "This desktop"), t!("Ativados", "Enabled"), t!("Desativados", "Disabled"), t!("Todos (outros ambientes também)", "All (other desktops too)")]);
        show_drop.set_tooltip_text(Some(t!("Itens marcados só para outros ambientes (GNOME, KDE…) não abrem nesta sessão", "Items marked only for other desktops (GNOME, KDE…) don't open in this session")));
        let (sh, f) = (show.clone(), filter.clone());
        show_drop.connect_selected_notify(move |d| {
            sh.set(d.selected());
            f.changed(gtk::FilterChange::Different);
        });
        toolbar.append(&gtk::Label::new(Some(t!("Mostrar:", "Show:"))));
        toolbar.append(&show_drop);
        toolbar.append(&gtk::Box::builder().hexpand(true).build());
        let note = gtk::Label::builder()
            .label(t!("As mudanças valem a partir da próxima sessão", "Changes take effect from the next session"))
            .xalign(1.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        note.add_css_class("dim-label");
        toolbar.append(&note);

        // Cabeçalho
        let search = gtk::SearchEntry::builder()
            .placeholder_text(t!("Pesquisar por nome, comando ou pacote", "Search by name, command or package"))
            .width_chars(10)
            .max_width_chars(36)
            .build();
        let (q, f) = (query.clone(), filter.clone());
        search.connect_search_changed(move |e| {
            q.replace(e.text().trim().to_lowercase());
            f.changed(gtk::FilterChange::Different);
        });
        let reload =
            gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t!("Atualizar a lista", "Refresh the list")).action_name("auto.reload").build();
        let cols = columns::menu_button(ID, &menu_specs, &ctx.settings);
        let toggle_label = adw::ButtonContent::builder().icon_name("media-playback-stop-symbolic").label(t!("Desativar", "Disable")).build();
        let toggle = gtk::Button::builder().child(&toggle_label).action_name("auto.toggle").build();
        let head = header::build(Some(search.upcast_ref()), &[reload.upcast_ref()], &[cols.upcast_ref(), toggle.upcast_ref()]);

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
        let nav = content_page(ID, t!("Inicialização", "Startup"), &head, &body);

        Self {
            me: weak.clone(),
            ctx,
            nav,
            store,
            filtered,
            selection,
            view,
            summary,
            toggle,
            toggle_label,
            actions: gio::SimpleActionGroup::new(),
            rows: RefCell::default(),
            owners: RefCell::default(),
            owners_loading: Cell::new(false),
            home: Options::from_env().home,
        }
    }

    fn connect(&self) {
        let g = &self.actions;
        let w = || self.me.clone();
        table::add_action(g, "reload", w(), Inner::load);
        table::add_action(g, "enable", w(), |i| i.set_enabled(true));
        table::add_action(g, "disable", w(), |i| i.set_enabled(false));
        table::add_action(g, "toggle", w(), |i| {
            if let Some(e) = i.selected() {
                i.set_enabled(!e.enabled);
            }
        });
        table::add_action(g, "restore", w(), |i| i.trash_user_file(false));
        table::add_action(g, "remove", w(), |i| i.trash_user_file(true));
        table::add_action(g, "open-file", w(), |i| {
            let Some(path) = i.selected().and_then(|e| e.path().map(str::to_string)) else { return };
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
        table::add_action(g, "copy-command", w(), |i| {
            if let Some(cmd) = i.selected().and_then(|e| e.exec) {
                i.view.clipboard().set_text(&cmd);
                i.ctx.toast(t!("Comando copiado", "Command copied"));
            }
        });
        self.nav.insert_action_group("auto", Some(&self.actions));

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
        self.update_actions();
    }

    fn selected_row(&self) -> Option<AutoRow> {
        self.selection.selected_item().and_downcast::<AutoRow>()
    }

    fn selected(&self) -> Option<Entry> {
        self.selected_row().map(|r| r.entry())
    }

    fn update_actions(&self) {
        let e = self.selected();
        let writable = self.home.is_some();
        let on = |name: &str, f: &dyn Fn(&Entry) -> bool| table::set_enabled(&self.actions, name, e.as_ref().is_some_and(f));
        on("enable", &|e| writable && !e.enabled);
        on("disable", &|e| writable && e.enabled);
        on("toggle", &|_| writable);
        on("restore", &|e| e.system_path.is_some() && e.user_path.is_some());
        on("remove", &|e| e.user_only());
        on("open-file", &|e| e.path().is_some());
        on("copy-command", &|e| e.exec.is_some());
        let enabled = e.as_ref().is_none_or(|e| e.enabled);
        self.toggle_label.set_label(if enabled { t!("Desativar", "Disable") } else { t!("Ativar", "Enable") });
        self.toggle_label.set_icon_name(if enabled { "media-playback-stop-symbolic" } else { "media-playback-start-symbolic" });
        self.toggle.set_tooltip_text(Some(if enabled { t!("Não abrir este item com a sessão", "Don't open this item with the session") } else { t!("Abrir este item com a sessão", "Open this item with the session") }));
    }

    fn update_summary(&self) {
        let rows = self.rows.borrow();
        let (mut here, mut on) = (0, 0);
        for r in rows.values() {
            let (applies, enabled) = r.flags();
            here += usize::from(applies);
            on += usize::from(applies && enabled);
        }
        let mut text = tf!("{here} itens nesta sessão · {on} ativados", "{here} items in this session · {on} enabled");
        let other = rows.len() - here;
        if other > 0 {
            text.push_str(&tf!(" · {other} de outros ambientes", " · {other} from other desktops"));
        }
        self.summary.set_label(&text);
    }

    fn owner_of(&self, e: &Entry) -> Option<String> {
        let owners = self.owners.borrow();
        e.system_path.as_ref().and_then(|p| owners.as_ref()?.get(p).cloned())
    }

    /// Lê os itens (rápido: poucas dezenas de arquivos) e atualiza a tabela
    /// mantendo a seleção.
    fn load(&self) {
        let locale = Options::from_env().locale;
        let entries = autostart::list(&HostRoot::system(), self.home.as_deref(), &locale, &desktops());
        let seen: HashSet<String> = entries.iter().map(|e| e.id.clone()).collect();
        let mut added = Vec::new();
        let mut gone = false;
        {
            let mut rows = self.rows.borrow_mut();
            for e in entries {
                let owner = self.owner_of(&e);
                match rows.get(&e.id) {
                    Some(r) => r.update(e, owner.as_deref()),
                    None => {
                        let r = AutoRow::new(e, owner.as_deref());
                        rows.insert(r.id(), r.clone());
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
                if let Some(r) = self.store.item(pos).and_downcast::<AutoRow>()
                    && !seen.contains(&r.id())
                {
                    self.store.remove(pos);
                }
            }
        }
        if !added.is_empty() {
            self.store.extend_from_slice(&added);
        }
        // status mudou: refaz filtro e ordem
        if let Some(f) = self.filtered.filter() {
            f.changed(gtk::FilterChange::Different);
        }
        if let Some(s) = self.view.sorter() {
            s.changed(gtk::SorterChange::Different);
        }
        self.update_summary();
        self.update_actions();
        self.load_owners();
    }

    /// Pacote dono de cada arquivo do sistema: exige ler as listas do dpkg,
    /// então vai para uma thread (uma vez só).
    fn load_owners(&self) {
        if self.owners.borrow().is_some() || self.owners_loading.get() {
            return;
        }
        self.owners_loading.set(true);
        let (tx, rx) = async_channel::bounded::<HashMap<String, String>>(1);
        std::thread::spawn(move || {
            let own: Ownership = dpkg::file_ownership(&HostRoot::system());
            let map = own.autostart_files.keys().filter_map(|p| Some((p.clone(), own.autostart_owner(p)?.to_string()))).collect();
            let _ = tx.send_blocking(map);
        });
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let Ok(map) = rx.recv().await else { return };
            let Some(i) = w.upgrade() else { return };
            i.owners.replace(Some(map));
            i.owners_loading.set(false);
            for r in i.rows.borrow().values() {
                r.set_package(i.owner_of(&r.entry()).as_deref());
            }
        });
    }

    fn set_enabled(&self, enabled: bool) {
        let (Some(e), Some(home)) = (self.selected(), self.home.clone()) else { return };
        if e.enabled == enabled {
            return;
        }
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let Some(i) = w.upgrade() else { return };
            if !enabled && autostart::is_critical(&e.id) {
                let d = adw::AlertDialog::builder()
                    .heading(tf!("Desativar “{}”?", "Disable “{}”?", e.name))
                    .body(t!(
                        "Este item faz parte da área de trabalho (configurações, chaveiro de senhas, \
                         autorização ou acessibilidade). Sem ele, partes da sessão podem parar de \
                         funcionar a partir do próximo login.",
                        "This item is part of the desktop (settings, password keyring, \
                         authorization or accessibility). Without it, parts of the session may stop \
                         working from the next login."
                    ))
                    .close_response("cancel")
                    .default_response("cancel")
                    .build();
                d.add_response("cancel", t!("Cancelar", "Cancel"));
                d.add_response("go", t!("Desativar mesmo assim", "Disable anyway"));
                d.set_response_appearance("go", adw::ResponseAppearance::Destructive);
                if d.choose_future(Some(&i.ctx.window)).await != "go" {
                    return;
                }
            }
            match autostart::set_enabled(&HostRoot::system(), &home, &e, enabled) {
                Ok(_) => i.ctx.toast(&tf!("“{}” {} na próxima sessão", "“{}” {} in the next session", e.name, if enabled { t!("vai abrir", "will open") } else { t!("não vai abrir", "will not open") })),
                Err(err) => i.ctx.toast(&tf!("Não foi possível alterar “{}”: {err}", "Could not change “{}”: {err}", e.name)),
            }
            i.load();
        });
    }

    /// `remove`: item criado pelo usuário (some da lista). Senão, apaga só o
    /// arquivo do usuário que altera um item do sistema (volta ao padrão).
    /// Em ambos os casos o arquivo vai para a Lixeira.
    fn trash_user_file(&self, remove: bool) {
        let Some(e) = self.selected() else { return };
        let Some(path) = e.user_path.clone() else { return };
        if remove != e.user_only() {
            return;
        }
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let Some(i) = w.upgrade() else { return };
            if remove {
                let d = adw::AlertDialog::builder()
                    .heading(tf!("Remover “{}” da inicialização?", "Remove “{}” from startup?", e.name))
                    .body(t!("O atalho de inicialização vai para a Lixeira. O programa continua instalado.", "The startup entry goes to the Trash. The program stays installed."))
                    .close_response("cancel")
                    .default_response("cancel")
                    .build();
                d.add_response("cancel", t!("Cancelar", "Cancel"));
                d.add_response("go", t!("Remover", "Remove"));
                d.set_response_appearance("go", adw::ResponseAppearance::Destructive);
                if d.choose_future(Some(&i.ctx.window)).await != "go" {
                    return;
                }
            }
            match gio::File::for_path(&path).trash_future(glib::Priority::DEFAULT).await {
                Ok(()) if remove => i.ctx.toast(&tf!("“{}” removido (está na Lixeira)", "“{}” removed (it is in the Trash)", e.name)),
                Ok(()) => i.ctx.toast(&tf!("“{}” voltou ao padrão do sistema", "“{}” is back to the system default", e.name)),
                Err(err) => i.ctx.toast(&tf!("Não foi possível mover para a Lixeira: {err}", "Could not move to the Trash: {err}")),
            }
            i.load();
        });
    }
}

impl Page for StartupPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Inicialização", "Startup")
    }
    fn icon(&self) -> &'static str {
        "cp-startup-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn shown(&self) {
        self.inner.load();
    }
}
