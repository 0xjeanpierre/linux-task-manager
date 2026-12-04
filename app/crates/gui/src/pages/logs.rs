//! Logs: registros do journal do systemd, com "últimos N", filtro por
//! nível e busca (no journal inteiro, via `journalctl --grep`).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib, pango};

use super::{Ctx, Page, content_page};
use crate::format;
use crate::journal::{self, Entry, Query, Source};
use crate::widgets::header;

const ID: &str = "logs";
/// Espera depois de digitar antes de buscar (ms).
const DEBOUNCE_MS: u64 = 400;
/// Níveis do filtro: (rótulo, prioridade máxima).
fn levels() -> [(&'static str, u8); 4] {
    [(t!("Todos os níveis", "All levels"), 7), (t!("Info e acima", "Info and above"), 6), (t!("Avisos e erros", "Warnings and errors"), 4), (t!("Só erros", "Errors only"), 3)]
}

pub struct LogsPage {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    store: gio::ListStore,
    search: gtk::SearchEntry,
    limit: gtk::SpinButton,
    level: gtk::DropDown,
    source: gtk::DropDown,
    status: gtk::Label,
    stack: gtk::Stack,
    empty: adw::StatusPage,
    /// Cada leitura recebe um número; respostas antigas são descartadas.
    generation: Cell<u64>,
    pending: RefCell<Option<glib::SourceId>>,
    loaded: Cell<bool>,
    /// Instante do clique em t!("Limpar", "Clear") (µs desde 1970).
    since: Cell<Option<i64>>,
    show_all: gtk::Button,
}

fn entry_of(obj: &glib::Object) -> Option<std::cell::Ref<'_, Entry>> {
    obj.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Entry>())
}

fn time_text(us: i64) -> String {
    glib::DateTime::from_unix_local(us / 1_000_000)
        .ok()
        .and_then(|d| d.format(format::date_pattern(true, true)).ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Coluna de texto; `get` tira o texto da linha, `class` dá a cor.
fn column(title: &str, get: fn(&Entry) -> String, class: fn(&Entry) -> Option<&'static str>, tooltip: bool) -> gtk::ColumnViewColumn {
    let f = gtk::SignalListItemFactory::new();
    f.connect_setup(|_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let l = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        cell.set_child(Some(&l));
    });
    f.connect_bind(move |_, obj| {
        let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
        let (Some(l), Some(item)) = (cell.child().and_downcast::<gtk::Label>(), cell.item()) else { return };
        let Some(e) = entry_of(&item) else { return };
        let text = get(&e);
        l.set_tooltip_text(tooltip.then_some(text.as_str()));
        l.set_label(&text);
        for c in ["error", "warning"] {
            l.remove_css_class(c);
        }
        if let Some(c) = class(&e) {
            l.add_css_class(c);
        }
    });
    gtk::ColumnViewColumn::builder().title(title).factory(&f).resizable(true).build()
}

fn level_class(e: &Entry) -> Option<&'static str> {
    match e.priority {
        0..=3 => Some("error"),
        4 => Some("warning"),
        _ => None,
    }
}

impl LogsPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::NoSelection::new(Some(store.clone()));
        let view = gtk::ColumnView::builder().model(&selection).show_row_separators(false).reorderable(false).build();
        view.add_css_class("data-table");
        let time =
            column(t!("Data e hora", "Date and time"), |e| if e.time_text.is_empty() { time_text(e.time_us) } else { e.time_text.clone() }, |_| None, false);
        time.set_fixed_width(190);
        let level = column(t!("Nível", "Level"), |e| journal::priority_name(e.priority).into(), level_class, false);
        level.set_fixed_width(90);
        let source = column(t!("Origem", "Source"), |e| e.source.clone(), |_| None, true);
        source.set_fixed_width(160);
        let message = column(t!("Mensagem", "Message"), |e| e.message.clone(), level_class, true);
        message.set_expand(true);
        for c in [&time, &level, &source, &message] {
            view.append_column(c);
        }
        let scroll = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();

        let empty = adw::StatusPage::builder().icon_name("cp-logs-symbolic").title(t!("Nenhum registro", "No entries")).build();
        let stack = gtk::Stack::new();
        stack.add_named(&scroll, Some("list"));
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&gtk::Spinner::builder().spinning(true).halign(gtk::Align::Center).build(), Some("loading"));

        let status = gtk::Label::builder().xalign(0.0).margin_start(12).margin_end(12).margin_top(4).margin_bottom(4).build();
        status.add_css_class("dim-label");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let filters = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        filters.set_margin_start(12);
        filters.set_margin_end(12);
        filters.set_margin_top(6);
        filters.set_margin_bottom(6);
        // com a lateral aberta e janela pequena, rola em vez de alargar a janela
        let filters_scroll = gtk::ScrolledWindow::builder()
            .child(&filters)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .build();
        body.append(&filters_scroll);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&stack);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&status);

        let search = gtk::SearchEntry::builder()
            .placeholder_text(t!("Buscar nos logs (programa, unidade ou mensagem)", "Search logs (program, unit or message)"))
            .hexpand(true)
            .max_width_chars(48)
            .build();
        let limit = gtk::SpinButton::with_range(10.0, 100_000.0, 100.0);
        limit.set_value(500.0);
        limit.set_tooltip_text(Some(t!("Quantos registros mais recentes mostrar", "How many recent entries to show")));
        let limit_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        limit_box.append(&gtk::Label::new(Some(t!("Últimos", "Last"))));
        limit_box.append(&limit);
        let level_dd = gtk::DropDown::from_strings(&levels().map(|l| l.0));
        level_dd.set_tooltip_text(Some(t!("Nível mínimo de gravidade", "Minimum severity level")));
        let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t!("Atualizar", "Refresh")).build();
        let source_dd = gtk::DropDown::from_strings(&Source::ALL.map(|s| s.label()));
        source_dd.set_tooltip_text(Some(t!("De onde ler os registros", "Where to read entries from")));
        filters.append(&gtk::Label::new(Some(t!("Fonte:", "Source:"))));
        filters.append(&source_dd);
        filters.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        filters.append(&limit_box);
        let spacer = gtk::Box::builder().hexpand(true).build();
        filters.append(&spacer);
        filters.append(&gtk::Label::new(Some(t!("Nível:", "Level:"))));
        filters.append(&level_dd);
        let clear =
            gtk::Button::builder().label(t!("Limpar", "Clear")).tooltip_text(t!("Mostrar só os registros a partir de agora (não apaga nada)", "Show only entries from now on (deletes nothing)")).build();
        let show_all = gtk::Button::builder().label(t!("Mostrar tudo", "Show all")).tooltip_text(t!("Desfazer o Limpar", "Undo Clear")).visible(false).build();
        show_all.add_css_class("flat");
        let head = header::build(Some(search.upcast_ref()), &[refresh.upcast_ref(), clear.upcast_ref(), show_all.upcast_ref()], &[]);
        let nav = content_page(ID, "Logs", &head, &body);

        let inner = Rc::new(Inner {
            ctx,
            nav,
            store,
            search,
            limit,
            level: level_dd,
            source: source_dd,
            status,
            stack,
            empty,
            generation: Cell::new(0),
            pending: RefCell::default(),
            loaded: Cell::new(false),
            since: Cell::new(None),
            show_all: show_all.clone(),
        });
        let w = Rc::downgrade(&inner);
        refresh.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                i.load();
            }
        });
        let w = Rc::downgrade(&inner);
        clear.connect_clicked(move |_| {
            if let Some(i) = w.upgrade() {
                let now = glib::DateTime::now_local().map(|d| d.to_unix() * 1_000_000).unwrap_or(0);
                i.since.set(Some(now));
                i.show_all.set_visible(true);
                i.load();
            }
        });
        let w = Rc::downgrade(&inner);
        show_all.connect_clicked(move |b| {
            if let Some(i) = w.upgrade() {
                i.since.set(None);
                b.set_visible(false);
                i.load();
            }
        });
        inner.connect(Rc::downgrade(&inner));
        Self { inner }
    }
}

impl Inner {
    fn connect(&self, weak: Weak<Inner>) {
        let w = weak.clone();
        self.search.connect_search_changed(move |_| {
            if let Some(i) = w.upgrade() {
                i.schedule();
            }
        });
        let w = weak.clone();
        self.search.connect_activate(move |_| {
            if let Some(i) = w.upgrade() {
                i.load();
            }
        });
        let w = weak.clone();
        self.limit.connect_value_changed(move |_| {
            if let Some(i) = w.upgrade() {
                i.schedule();
            }
        });
        let w = weak.clone();
        self.source.connect_selected_notify(move |_| {
            if let Some(i) = w.upgrade() {
                i.level.set_sensitive(i.query().source.has_levels());
                i.load();
            }
        });
        self.level.connect_selected_notify(move |_| {
            if let Some(i) = weak.upgrade() {
                i.load();
            }
        });
    }

    fn query(&self) -> Query {
        Query {
            source: Source::ALL.get(self.source.selected() as usize).copied().unwrap_or_default(),
            limit: self.limit.value() as u32,
            max_priority: levels().get(self.level.selected() as usize).map(|l| l.1).unwrap_or(7),
            search: self.search.text().to_string(),
            since_us: self.since.get(),
        }
    }

    /// Recarrega depois de uma pausa na digitação.
    fn schedule(self: &Rc<Self>) {
        if let Some(id) = self.pending.take() {
            id.remove();
        }
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(DEBOUNCE_MS), move || {
            if let Some(i) = w.upgrade() {
                i.pending.take();
                i.load();
            }
        });
        self.pending.replace(Some(id));
    }

    fn load(self: &Rc<Self>) {
        self.loaded.set(true);
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let q = self.query();
        if self.store.n_items() == 0 {
            self.stack.set_visible_child_name("loading");
        }
        self.status.set_label(t!("Carregando…", "Loading…"));
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let qq = q.clone();
            let result = gio::spawn_blocking(move || journal::read(&qq)).await.unwrap_or_else(|_| Err(t!("falha ao ler", "failed to read").into()));
            let Some(i) = w.upgrade() else { return };
            if i.generation.get() != generation {
                return; // chegou uma leitura mais nova
            }
            i.show(&q, result);
        });
    }

    fn show(&self, q: &Query, result: Result<Vec<Entry>, String>) {
        match result {
            Ok(entries) => {
                let items: Vec<glib::BoxedAnyObject> = entries.into_iter().map(glib::BoxedAnyObject::new).collect();
                let n = items.len();
                self.store.splice(0, self.store.n_items(), &items);
                let search = q.search.trim();
                if n == 0 && q.since_us.is_some() && search.is_empty() {
                    self.empty.set_title(t!("Limpo", "Cleared"));
                    self.empty.set_description(Some(t!("Nenhum registro novo desde o Limpar. Use Atualizar para ver os que chegarem.", "No new entries since Clear. Use Refresh to see new ones.")));
                    self.stack.set_visible_child_name("empty");
                } else if n == 0 {
                    self.empty.set_title(t!("Nenhum registro", "No entries"));
                    self.empty.set_description(Some(&if search.is_empty() {
                        tf!("{} não retornou registros. Para ver os do sistema, o usuário precisa estar no grupo \"adm\" ou \"systemd-journal\".", "{} returned no entries. To see system entries, the user must be in the \"adm\" or \"systemd-journal\" group.",
                            q.source.label()
                        )
                    } else {
                        tf!("Nada encontrado para \"{search}\".", "Nothing found for \"{search}\".")
                    }));
                    self.stack.set_visible_child_name("empty");
                } else {
                    self.stack.set_visible_child_name("list");
                }
                let what = if search.is_empty() { String::new() } else { tf!(" contendo \"{search}\"", " containing \"{search}\"") };
                let since = q.since_us.map(|us| tf!(", desde {} (Limpar)", ", since {} (Clear)", time_text(us))).unwrap_or_default();
                self.status.set_label(&tf!("{n} registros mais recentes{what}{since} (pedidos: {})", "{n} most recent entries{what}{since} (requested: {})", q.limit));
            }
            Err(e) => {
                self.store.remove_all();
                self.empty.set_title(t!("Não foi possível ler os logs", "Could not read the logs"));
                self.empty.set_description(Some(&e));
                self.stack.set_visible_child_name("empty");
                self.status.set_label("");
                self.ctx.toast(t!("Falha ao ler o journal", "Failed to read the journal"));
            }
        }
    }
}

impl Page for LogsPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        "Logs"
    }
    fn icon(&self) -> &'static str {
        "cp-logs-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn shown(&self) {
        // lê na primeira vez; depois, só pelo botão Atualizar ou filtros
        if !self.inner.loaded.get() {
            self.inner.load();
        }
    }
}
