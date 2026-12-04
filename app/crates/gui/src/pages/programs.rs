//! Programas: tudo o que está instalado (APT, Flatpak, locais), com a
//! coluna t!("Veio com o sistema", "Came with the system"), filtros e desinstalação protegida.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use cp_core::HostRoot;
use cp_core::inventory::{self, Inventory, Item, Kind, Options, Source};
use cp_core::protection::native_arch;
use gtk::{gio, glib, pango};

use super::prog_row::{ProgRow, protected};
use super::{Ctx, Page, content_page};
use crate::format;
use crate::widgets::columns::{self, ColumnSpec};
use crate::widgets::header;

const ID: &str = "programs";

#[derive(Clone, Debug, Default)]
struct Filters {
    /// 0 aplicativos, 1 instalados manualmente, 2 todos
    view: u32,
    /// 0 todas, 1 APT, 2 Flatpak, 3 Local
    source: u32,
    /// 0 todos, 1 instalados depois, 2 vieram com o sistema
    origin: u32,
    query: String,
}

fn keep(item: &Item, row: &ProgRow, f: &Filters) -> bool {
    let view = match f.view {
        0 => item.kind == Kind::App,
        1 => item.manual,
        _ => true,
    };
    let source = match f.source {
        1 => item.source == Source::Apt,
        2 => item.source == Source::Flatpak,
        3 => item.source == Source::Local,
        _ => true,
    };
    let origin = match f.origin {
        1 => !protected(item),
        2 => protected(item),
        _ => true,
    };
    view && source && origin && row.matches(&f.query)
}

pub struct ProgramsPage {
    inner: Rc<Inner>,
}

struct Inner {
    me: Weak<Inner>,
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    stack: gtk::Stack,
    error: adw::StatusPage,
    store: gio::ListStore,
    items: Rc<RefCell<Rc<Vec<Item>>>>,
    native: RefCell<Option<String>>,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    checked: RefCell<HashSet<String>>,
    uninstall: gtk::Button,
    uninstall_label: adw::ButtonContent,
    summary: gtk::Label,
    totals: RefCell<String>,
    state: Cell<u8>,
    menu: gtk::PopoverMenu,
    actions: gio::SimpleActionGroup,
}

fn prop(cell: &gtk::ColumnViewCell, p: &str) -> gtk::PropertyExpression {
    cell.property_expression_weak("item").chain_property::<ProgRow>(p)
}

fn sorter(p: &str, numeric: bool) -> gtk::Sorter {
    let e = gtk::PropertyExpression::new(ProgRow::static_type(), None::<&gtk::Expression>, p);
    if numeric {
        let s = gtk::NumericSorter::new(Some(e));
        s.set_sort_order(gtk::SortType::Descending);
        s.upcast()
    } else {
        gtk::StringSorter::new(Some(e)).upcast()
    }
}

impl ProgramsPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let inner = Rc::new_cyclic(|weak| Inner::build(ctx, weak));
        inner.connect();
        Self { inner }
    }
}

impl Inner {
    fn attach_context(&self, cell: &gtk::ColumnViewCell, widget: &gtk::Widget) {
        let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).build();
        let (weak, cell) = (self.me.clone(), cell.downgrade());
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

    fn text_column(weak: &Weak<Inner>, title: &str, p: &'static str, numeric: bool) -> gtk::ColumnViewColumn {
        let f = gtk::SignalListItemFactory::new();
        let weak = weak.clone();
        f.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let l = gtk::Label::builder().xalign(if numeric { 1.0 } else { 0.0 }).ellipsize(pango::EllipsizeMode::End).build();
            if numeric {
                l.add_css_class("numeric");
            }
            cell.set_child(Some(&l));
            prop(cell, p).bind(&l, "label", gtk::Widget::NONE);
            if p == "description" || p == "publisher" {
                prop(cell, p).bind(&l, "tooltip-text", gtk::Widget::NONE);
            }
            if let Some(i) = weak.upgrade() {
                i.attach_context(cell, l.upcast_ref());
            }
        });
        gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).build()
    }

    fn build(ctx: Rc<Ctx>, weak: &Weak<Inner>) -> Self {
        let store = gio::ListStore::new::<ProgRow>();
        let items: Rc<RefCell<Rc<Vec<Item>>>> = Rc::default();
        let filters: Rc<RefCell<Filters>> = Rc::default();
        let (it, fl) = (items.clone(), filters.clone());
        let filter = gtk::CustomFilter::new(move |obj| {
            let Some(row) = obj.downcast_ref::<ProgRow>() else { return false };
            let items = it.borrow();
            items.get(row.index()).is_some_and(|item| keep(item, row, &fl.borrow()))
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let view = gtk::ColumnView::new(None::<gtk::SelectionModel>);
        view.add_css_class("data-table");
        view.set_reorderable(true);
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), view.sorter());
        let selection = gtk::SingleSelection::builder().model(&sorted).autoselect(false).can_unselect(true).build();
        view.set_model(Some(&selection));

        // Caixa de seleção
        let check_factory = gtk::SignalListItemFactory::new();
        let w = weak.clone();
        check_factory.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let check = gtk::CheckButton::new();
            cell.set_child(Some(&check));
            prop(cell, "checked").bind(&check, "active", gtk::Widget::NONE);
            let (w, c) = (w.clone(), cell.downgrade());
            check.connect_toggled(move |b| {
                let (Some(inner), Some(cell)) = (w.upgrade(), c.upgrade()) else { return };
                if let Some(row) = cell.item().and_downcast::<ProgRow>()
                    && row.checked() != b.is_active()
                {
                    row.set_checked(b.is_active());
                    inner.on_check(&row.id(), b.is_active());
                }
            });
        });
        let check_col = gtk::ColumnViewColumn::builder().factory(&check_factory).fixed_width(40).build();

        // Nome com ícone
        let name_factory = gtk::SignalListItemFactory::new();
        let w = weak.clone();
        name_factory.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let image = gtk::Image::builder().pixel_size(20).build();
            let label = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            b.append(&image);
            b.append(&label);
            cell.set_child(Some(&b));
            prop(cell, "name").bind(&label, "label", gtk::Widget::NONE);
            prop(cell, "icon").bind(&image, "gicon", gtk::Widget::NONE);
            prop(cell, "description").bind(&b, "tooltip-text", gtk::Widget::NONE);
            if let Some(i) = w.upgrade() {
                i.attach_context(cell, b.upcast_ref());
            }
        });
        let name_col = gtk::ColumnViewColumn::builder().title(t!("Nome", "Name")).factory(&name_factory).expand(true).resizable(true).build();

        // (id, rótulo no menu, coluna, ordenação, visível por padrão, largura fixa)
        type Spec = (&'static str, &'static str, gtk::ColumnViewColumn, Option<gtk::Sorter>, bool, i32);
        let specs: Vec<Spec> = vec![
            ("select", t!("Seleção", "Selection"), check_col, None, true, 40),
            ("name", t!("Nome", "Name"), name_col, Some(sorter("name", false)), true, -1),
            ("version", t!("Versão", "Version"), Self::text_column(weak, t!("Versão", "Version"), "version", false), Some(sorter("version", false)), true, 130),
            ("source", t!("Origem", "Origin"), Self::text_column(weak, t!("Origem", "Origin"), "source", false), Some(sorter("source", false)), true, 80),
            (
                "system",
                t!("Veio com o sistema", "Came with the system"),
                Self::text_column(weak, t!("Veio com o sistema", "Came with the system"), "system-text", false),
                Some(sorter("system-rank", true)),
                true,
                135,
            ),
            ("category", t!("Categoria", "Category"), Self::text_column(weak, t!("Categoria", "Category"), "category", false), Some(sorter("category", false)), true, 120),
            ("size", t!("Tamanho", "Size"), Self::text_column(weak, t!("Tamanho", "Size"), "size-text", true), Some(sorter("size", true)), true, 90),
            (
                "installed",
                t!("Instalado em", "Installed on"),
                Self::text_column(weak, t!("Instalado em", "Installed on"), "installed-text", true),
                Some(sorter("installed", true)),
                true,
                110,
            ),
            ("package", t!("Pacote", "Package"), Self::text_column(weak, t!("Pacote", "Package"), "package", false), Some(sorter("package", false)), false, 180),
            (
                "publisher",
                t!("Publicador", "Publisher"),
                Self::text_column(weak, t!("Publicador", "Publisher"), "publisher", false),
                Some(sorter("publisher", false)),
                false,
                180,
            ),
            ("arch", t!("Arquitetura", "Architecture"), Self::text_column(weak, t!("Arquitetura", "Architecture"), "arch", false), Some(sorter("arch", false)), false, 100),
            ("scope", t!("Escopo", "Scope"), Self::text_column(weak, t!("Escopo", "Scope"), "scope-text", false), Some(sorter("scope-text", false)), false, 90),
            ("description", t!("Descrição", "Description"), Self::text_column(weak, t!("Descrição", "Description"), "description", false), None, false, 320),
        ];
        let mut menu_specs = Vec::new();
        let mut name_column = None;
        for (id, label, col, s, visible, width) in specs {
            col.set_id(Some(id));
            if let Some(s) = s {
                col.set_sorter(Some(&s));
            }
            if width > 0 {
                col.set_fixed_width(width);
            }
            view.append_column(&col);
            if id == "name" {
                name_column = Some(col.clone());
            }
            if id != "select" {
                menu_specs.push(ColumnSpec { id, label, column: col, default_visible: visible });
            }
        }
        view.sort_by_column(name_column.as_ref(), gtk::SortType::Ascending);

        // Barra de filtros
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        toolbar.set_margin_top(6);
        toolbar.set_margin_bottom(6);
        toolbar.set_margin_start(12);
        toolbar.set_margin_end(12);
        let views = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        views.add_css_class("linked");
        let mut first: Option<gtk::ToggleButton> = None;
        for (i, label) in [t!("Aplicativos", "Apps"), t!("Manuais", "Manual"), t!("Tudo", "Everything")].iter().enumerate() {
            let tips =
                [t!("Programas com atalho no menu", "Programs with a menu shortcut"), t!("Instalados por você (não como dependência)", "Installed by you (not as a dependency)"), t!("Todos os pacotes, bibliotecas e runtimes", "All packages, libraries and runtimes")];
            let b = gtk::ToggleButton::builder().label(*label).active(i == 0).tooltip_text(tips[i]).build();
            if let Some(f) = &first {
                b.set_group(Some(f));
            } else {
                first = Some(b.clone());
            }
            let (fl, f) = (filters.clone(), filter.clone());
            b.connect_toggled(move |b| {
                if b.is_active() {
                    fl.borrow_mut().view = i as u32;
                    f.changed(gtk::FilterChange::Different);
                }
            });
            views.append(&b);
        }
        toolbar.append(&views);
        let source = gtk::DropDown::from_strings(&[t!("Todas", "All"), "APT", "Flatpak", "Local"]);
        source.set_tooltip_text(Some(t!("Origem", "Origin")));
        let (fl, f) = (filters.clone(), filter.clone());
        source.connect_selected_notify(move |d| {
            fl.borrow_mut().source = d.selected();
            f.changed(gtk::FilterChange::Different);
        });
        toolbar.append(&gtk::Label::new(Some(t!("Origem:", "Origin:"))));
        toolbar.append(&source);
        let origin = gtk::DropDown::from_strings(&[t!("Todos", "All"), t!("Instalados depois", "Installed later"), t!("Vieram com o sistema", "Came with the system")]);
        origin.set_tooltip_text(Some(t!("Filtrar pelo que veio com o sistema", "Filter by what came with the system")));
        let (fl, f) = (filters.clone(), filter.clone());
        origin.connect_selected_notify(move |d| {
            fl.borrow_mut().origin = d.selected();
            f.changed(gtk::FilterChange::Different);
        });
        toolbar.append(&gtk::Label::new(Some(t!("Do sistema:", "From the system:"))));
        toolbar.append(&origin);
        toolbar.append(&gtk::Box::builder().hexpand(true).build());
        let summary = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        summary.add_css_class("dim-label");
        let select_visible = gtk::Button::builder().icon_name("edit-select-all-symbolic").tooltip_text(t!("Marcar todos os visíveis", "Check all visible")).build();
        select_visible.add_css_class("flat");
        select_visible.set_action_name(Some("prog.check-visible"));
        let clear = gtk::Button::builder().icon_name("edit-clear-all-symbolic").tooltip_text(t!("Desmarcar todos", "Uncheck all")).build();
        clear.add_css_class("flat");
        clear.set_action_name(Some("prog.uncheck-all"));
        toolbar.append(&select_visible);
        toolbar.append(&clear);

        // Cabeçalho
        let search = gtk::SearchEntry::builder()
            .placeholder_text(t!("Pesquisar por nome, pacote, descrição ou publicador", "Search by name, package, description or publisher"))
            .width_chars(10)
            .max_width_chars(36)
            .build();
        let (fl, f) = (filters.clone(), filter.clone());
        search.connect_search_changed(move |e| {
            fl.borrow_mut().query = e.text().trim().to_lowercase();
            f.changed(gtk::FilterChange::Different);
        });
        let uninstall_label = adw::ButtonContent::builder().icon_name("user-trash-symbolic").label(t!("Desinstalar", "Uninstall")).build();
        let uninstall = gtk::Button::builder().child(&uninstall_label).action_name("prog.uninstall").build();
        uninstall.add_css_class("destructive-action");
        let reload =
            gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t!("Recarregar a lista", "Reload the list")).action_name("prog.reload").build();
        let cols = columns::menu_button(ID, &menu_specs, &ctx.settings);
        let head = header::build(Some(search.upcast_ref()), &[reload.upcast_ref()], &[cols.upcast_ref(), uninstall.upcast_ref()]);

        let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
        table.append(&toolbar);
        table.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        table.append(&gtk::ScrolledWindow::builder().child(&view).vexpand(true).build());
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        footer.add_css_class("toolbar");
        footer.append(&summary);
        table.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        table.append(&footer);
        let loading = adw::StatusPage::builder().title(t!("Lendo programas instalados…", "Reading installed programs…")).build();
        let spinner = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build();
        loading.set_child(Some(&spinner));
        let error = adw::StatusPage::builder().icon_name("dialog-error-symbolic").title(t!("Não foi possível ler os programas", "Could not read the programs")).build();
        let stack = gtk::Stack::new();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&table, Some("table"));
        stack.add_named(&error, Some("error"));
        let nav = content_page(ID, t!("Programas", "Programs"), &head, &stack);

        let menu_model = gio::Menu::new();
        menu_model.append(Some(t!("Desinstalar…", "Uninstall…")), Some("prog.uninstall-one"));
        let more = gio::Menu::new();
        more.append(Some(t!("Abrir local do arquivo", "Open file location")), Some("prog.open-location"));
        more.append(Some(t!("Página do projeto", "Project page")), Some("prog.homepage"));
        more.append(Some(t!("Copiar nome do pacote", "Copy package name")), Some("prog.copy-package"));
        menu_model.append_section(None, &more);
        let menu = gtk::PopoverMenu::from_model(Some(&menu_model));
        menu.set_parent(&view);
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);

        Self {
            me: weak.clone(),
            ctx,
            nav,
            stack,
            error,
            store,
            items,
            native: RefCell::default(),
            filtered,
            selection,
            view,
            checked: RefCell::default(),
            uninstall,
            uninstall_label,
            summary,
            totals: RefCell::default(),
            state: Cell::new(0),
            menu,
            actions: gio::SimpleActionGroup::new(),
        }
    }

    fn connect(&self) {
        let add = |name: &str, f: fn(&Inner)| {
            let a = gio::SimpleAction::new(name, None);
            let w = self.me.clone();
            a.connect_activate(move |_, _| {
                if let Some(i) = w.upgrade() {
                    f(&i);
                }
            });
            self.actions.add_action(&a);
        };
        add("reload", Inner::load);
        add("uninstall", |i| i.uninstall(false));
        add("uninstall-one", |i| i.uninstall(true));
        add("check-visible", |i| {
            for o in i.filtered.iter::<glib::Object>().flatten() {
                if let Ok(r) = o.downcast::<ProgRow>()
                    && !r.checked()
                {
                    r.set_checked(true);
                    i.checked.borrow_mut().insert(r.id());
                }
            }
            i.update_button();
        });
        add("uncheck-all", |i| {
            for o in i.store.iter::<glib::Object>().flatten() {
                if let Ok(r) = o.downcast::<ProgRow>() {
                    r.set_checked(false);
                }
            }
            i.checked.borrow_mut().clear();
            i.update_button();
        });
        add("open-location", |i| {
            let Some(item) = i.selected_item() else { return };
            let path = item.details.desktop_file.clone().filter(|_| item.source == Source::Local).or(item.location.clone());
            let Some(path) = path else {
                i.ctx.toast(t!("Sem local conhecido para este item", "No known location for this item"));
                return;
            };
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
        add("homepage", |i| {
            if let Some(url) = i.selected_item().and_then(|it| it.homepage.clone()) {
                gtk::UriLauncher::new(&url).launch(Some(&i.ctx.window), None::<&gio::Cancellable>, |_| {});
            } else {
                i.ctx.toast(t!("Este item não informa a página do projeto", "This item has no project page"));
            }
        });
        add("copy-package", |i| {
            if let Some(item) = i.selected_item() {
                i.view.clipboard().set_text(&item.package);
                i.ctx.toast(t!("Nome do pacote copiado", "Package name copied"));
            }
        });
        self.nav.insert_action_group("prog", Some(&self.actions));
        let w = self.me.clone();
        self.filtered.connect_items_changed(move |_, _, _, _| {
            if let Some(i) = w.upgrade() {
                i.update_summary();
            }
        });
        self.update_button();
    }

    fn selected_item(&self) -> Option<Item> {
        let row = self.selection.selected_item().and_downcast::<ProgRow>()?;
        self.items.borrow().get(row.index()).cloned()
    }

    fn on_check(&self, id: &str, on: bool) {
        if on {
            self.checked.borrow_mut().insert(id.to_string());
        } else {
            self.checked.borrow_mut().remove(id);
        }
        self.update_button();
    }

    fn update_button(&self) {
        let n = self.checked.borrow().len();
        self.uninstall_label.set_label(&if n == 0 { t!("Desinstalar", "Uninstall").to_string() } else { tf!("Desinstalar ({n})", "Uninstall ({n})") });
        if let Some(a) = self.actions.lookup_action("uninstall").and_downcast::<gio::SimpleAction>() {
            a.set_enabled(n > 0);
        }
        self.uninstall.set_tooltip_text(Some(if n == 0 { t!("Marque os itens a desinstalar", "Check the items to uninstall") } else { t!("Desinstalar os itens marcados", "Uninstall the checked items") }));
    }

    fn update_summary(&self) {
        let shown = self.filtered.n_items() as usize;
        let total = self.store.n_items() as usize;
        let totals = self.totals.borrow();
        let mut text = tf!("Mostrando {} de {}", "Showing {} of {}", format::thousands(shown), format::thousands(total));
        if !totals.is_empty() {
            text.push_str(" · ");
            text.push_str(&totals.replace('\n', " · "));
        }
        self.summary.set_label(&text);
    }

    fn load(&self) {
        if self.state.get() == 1 {
            return;
        }
        self.state.set(1);
        if self.store.n_items() == 0 {
            self.stack.set_visible_child_name("loading");
        }
        let (tx, rx) = async_channel::bounded::<Inventory>(1);
        std::thread::spawn(move || {
            let inv = inventory::load(&HostRoot::system(), &Options::from_env());
            let _ = tx.send_blocking(inv);
        });
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let result = rx.recv().await;
            let Some(i) = w.upgrade() else { return };
            match result {
                Ok(inv) => i.populate(inv),
                Err(_) => {
                    i.error.set_description(Some(t!("A leitura do inventário terminou sem resultado.", "Reading the inventory finished with no result.")));
                    i.stack.set_visible_child_name("error");
                    i.state.set(0);
                }
            }
        });
    }

    fn populate(&self, mut inv: Inventory) {
        let added = inv.added_count();
        let mut items = std::mem::take(&mut inv.items);
        items.sort_by_cached_key(|i| i.name.to_lowercase());
        self.native.replace(native_arch(&items));
        let rows: Vec<ProgRow> = items.iter().enumerate().map(|(i, item)| ProgRow::new(i, item)).collect();
        {
            let mut checked = self.checked.borrow_mut();
            let ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
            checked.retain(|id| ids.contains(id.as_str()));
            for r in &rows {
                if checked.contains(&r.id()) {
                    r.set_checked(true);
                }
            }
        }
        let mut totals = tf!("APT: {} pacotes ({} aplicativos)\nFlatpak: {}\nLocais: {}", "APT: {} packages ({} apps)\nFlatpak: {}\nLocal: {}",
            format::thousands(inv.apt.total),
            inv.apt.apps,
            inv.flatpak.total,
            inv.local.total
        );
        if let Some(added) = added {
            totals.push_str(&tf!("\nInstalados depois do sistema: {}", "\nInstalled after the system: {}", format::thousands(added)));
        }
        if let Some(t) = inv.baseline.installed_at {
            totals.push_str(&tf!("\nSistema instalado em {}", "\nSystem installed on {}", format::date(t, false)));
        }
        self.totals.replace(totals);
        self.items.replace(Rc::new(items));
        self.store.splice(0, self.store.n_items(), &rows);
        self.update_summary();
        self.update_button();
        self.stack.set_visible_child_name("table");
        self.state.set(2);
        self.dev_preselect();
    }

    /// Só em desenvolvimento (CONTROL_PANEL_DEV): CONTROL_PANEL_DEV_UNINSTALL=
    /// "pacote1,pacote2" marca os pacotes e abre o diálogo (para testes
    /// visuais; nada é removido sem clicar em Desinstalar).
    fn dev_preselect(&self) {
        if std::env::var_os("CONTROL_PANEL_DEV").is_none() {
            return;
        }
        let Ok(list) = std::env::var("CONTROL_PANEL_DEV_UNINSTALL") else { return };
        let wanted: Vec<&str> = list.split(',').collect();
        for o in self.store.iter::<glib::Object>().flatten() {
            if let Ok(r) = o.downcast::<ProgRow>()
                && wanted.contains(&r.package().as_str())
            {
                r.set_checked(true);
                self.checked.borrow_mut().insert(r.id());
            }
        }
        self.update_button();
        self.uninstall(false);
    }

    fn uninstall(&self, only_selected_row: bool) {
        let all = self.items.borrow().clone();
        let chosen: Vec<Item> = if only_selected_row {
            self.selected_item().into_iter().collect()
        } else {
            let ids = self.checked.borrow();
            all.iter().filter(|i| ids.contains(&i.id)).cloned().collect()
        };
        if chosen.is_empty() {
            return;
        }
        let w = self.me.clone();
        let on_done: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(i) = w.upgrade() {
                i.state.set(2);
                i.load();
            }
        });
        super::uninstall::start(self.ctx.clone(), chosen, all, self.native.borrow().clone(), on_done);
    }
}

impl Page for ProgramsPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Programas", "Programs")
    }
    fn icon(&self) -> &'static str {
        "cp-programs-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn shown(&self) {
        // carrega só quando a aba é aberta (abertura do app mais rápida)
        if self.inner.state.get() == 0 {
            self.inner.load();
        }
    }
}
