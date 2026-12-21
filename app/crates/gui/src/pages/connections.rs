//! Conexões: sockets TCP e UDP abertos, como o `netstat -tulpan`, com filtros
//! de protocolo, versão do IP e estado da conexão.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use cp_core::HostRoot;
use cp_core::connections::{self, Conn, Proto, StateGroup, addr_text};
use cp_core::monitor::users::Users;
use gtk::{gio, glib, pango};

use super::conn_row::ConnRow;
use super::{Ctx, Page, content_page};
use crate::widgets::columns::{self, ColumnSpec};
use crate::widgets::header;
use crate::widgets::table::{self, OnContext};

const ID: &str = "connections";
const REFRESH_SECS: u32 = 2;

/// Filtros escolhidos na barra (índices dos menus).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Filters {
    /// 0 todos, 1 TCP, 2 UDP
    pub proto: u32,
    /// 0 IPv4 e IPv6, 1 IPv4, 2 IPv6
    pub ip: u32,
    /// 0 todos, 1 escutando, 2 estabelecidas, 3 abrindo, 4 TIME_WAIT,
    /// 5 fechadas pelo outro lado (CLOSE_WAIT), 6 fechando
    pub state: u32,
}

impl Filters {
    pub fn keep(&self, c: &Conn) -> bool {
        let proto = match self.proto {
            1 => c.proto == Proto::Tcp,
            2 => c.proto == Proto::Udp,
            _ => true,
        };
        let ip = match self.ip {
            1 => !c.v6() || is_mapped(c),
            2 => c.v6() && !is_mapped(c),
            _ => true,
        };
        let state = match self.state {
            1 => c.state.group() == StateGroup::Listen,
            2 => c.state.group() == StateGroup::Established,
            3 => c.state.group() == StateGroup::Opening,
            4 => c.state.group() == StateGroup::TimeWait,
            5 => c.state.group() == StateGroup::CloseWait,
            6 => c.state.group() == StateGroup::Closing,
            _ => true,
        };
        proto && ip && state
    }
}

/// Socket IPv6 falando com um IPv4 (`::ffff:a.b.c.d`): conta como IPv4.
fn is_mapped(c: &Conn) -> bool {
    matches!(c.local.ip(), std::net::IpAddr::V6(v) if v.to_ipv4_mapped().is_some())
}

/// Serviço da linha: a porta local quando escuta; numa conexão, a remota se
/// for conhecida (https, ssh…) e não for efêmera, senão a local.
fn service_of<'a>(c: &Conn, names: &'a HashMap<(u16, Proto), String>) -> Option<&'a String> {
    let local = names.get(&(c.local.port(), c.proto));
    if c.state.group() == StateGroup::Listen {
        return local;
    }
    let remote = (c.remote.port() < 32768).then(|| names.get(&(c.remote.port(), c.proto))).flatten();
    remote.or(local)
}

pub struct ConnectionsPage {
    inner: Rc<Inner>,
}

struct Inner {
    me: Weak<Inner>,
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    stack: gtk::Stack,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    summary: gtk::Label,
    actions: gio::SimpleActionGroup,
    filters: Rc<Cell<Filters>>,
    rows: RefCell<HashMap<String, ConnRow>>,
    users: RefCell<Users>,
    services: HashMap<(u16, Proto), String>,
    loading: Cell<bool>,
}

impl ConnectionsPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let inner = Rc::new_cyclic(|weak| Inner::build(ctx, weak));
        inner.connect();
        Self { inner }
    }
}

fn dropdown(items: &[&str], tip: &str) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(items);
    d.set_tooltip_text(Some(tip));
    d
}

impl Inner {
    fn state_column(on_ctx: &OnContext) -> gtk::ColumnViewColumn {
        let f = gtk::SignalListItemFactory::new();
        let on_ctx = on_ctx.clone();
        f.connect_setup(move |_, obj| {
            let Some(cell) = obj.downcast_ref::<gtk::ColumnViewCell>() else { return };
            let l = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            cell.set_child(Some(&l));
            table::prop::<ConnRow>(cell, "state").bind(&l, "label", gtk::Widget::NONE);
            table::prop::<ConnRow>(cell, "raw-state").bind(&l, "tooltip-text", gtk::Widget::NONE);
            table::prop::<ConnRow>(cell, "state-class")
                .chain_closure_with_callback(|args| {
                    let c: String = args[1].get().unwrap_or_default();
                    if c.is_empty() { Vec::<String>::new() } else { vec![c] }
                })
                .bind(&l, "css-classes", gtk::Widget::NONE);
            table::attach(cell, l.upcast_ref(), &on_ctx);
        });
        gtk::ColumnViewColumn::builder().title(t!("Estado", "State")).factory(&f).resizable(true).fixed_width(150).build()
    }

    fn build(ctx: Rc<Ctx>, weak: &Weak<Inner>) -> Self {
        let host = HostRoot::system();
        let store = gio::ListStore::new::<ConnRow>();
        let filters: Rc<Cell<Filters>> = Rc::default();
        let query: Rc<RefCell<String>> = Rc::default();
        let (fl, q) = (filters.clone(), query.clone());
        let filter = gtk::CustomFilter::new(move |o| {
            o.downcast_ref::<ConnRow>().is_some_and(|r| r.matches(&q.borrow()) && r.conn().is_some_and(|c| fl.get().keep(&c)))
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), None::<gtk::Sorter>);
        let selection = gtk::SingleSelection::builder().model(&sorted).autoselect(false).can_unselect(true).build();
        let view = gtk::ColumnView::builder().model(&selection).reorderable(true).build();
        view.add_css_class("data-table");
        sorted.set_sorter(view.sorter().as_ref());

        let menu_model = gio::Menu::new();
        let copy = gio::Menu::new();
        copy.append(Some(t!("Copiar endereço local", "Copy local address")), Some("conn.copy-local"));
        copy.append(Some(t!("Copiar endereço remoto", "Copy remote address")), Some("conn.copy-remote"));
        copy.append(Some(t!("Copiar linha (formato netstat)", "Copy line (netstat format)")), Some("conn.copy-line"));
        menu_model.append_section(None, &copy);
        let more = gio::Menu::new();
        more.append(Some(t!("Copiar tudo o que está na lista", "Copy everything in the list")), Some("conn.copy-all"));
        menu_model.append_section(None, &more);
        let on_ctx = table::context_menu(&view, &selection, &menu_model);

        let col = |title: &str, p: &'static str, numeric: bool, tip: bool| table::text_column::<ConnRow>(title, p, numeric, tip, &on_ctx);
        let proto = col(t!("Protocolo", "Protocol"), "proto", false, false);
        proto.set_fixed_width(90);
        let local = col(t!("Endereço local", "Local address"), "local-addr", false, true);
        local.set_fixed_width(170);
        let lport = col(t!("Porta local", "Local port"), "local-port-text", true, false);
        lport.set_fixed_width(95);
        let remote = col(t!("Endereço remoto", "Remote address"), "remote-addr", false, true);
        remote.set_fixed_width(170);
        let rport = col(t!("Porta remota", "Remote port"), "remote-port-text", true, false);
        rport.set_fixed_width(105);
        let service = col(t!("Serviço", "Service"), "service", false, true);
        service.set_fixed_width(100);
        let state = Self::state_column(&on_ctx);
        let pid = col("PID", "pid-text", true, false);
        pid.set_fixed_width(80);
        let program = col(t!("Programa", "Program"), "program", false, true);
        program.set_expand(true);
        let user = col(t!("Usuário", "User"), "user", false, false);
        user.set_fixed_width(110);
        let rxq = col(t!("Fila de recebimento", "Receive queue"), "rx-queue", true, false);
        let txq = col(t!("Fila de envio", "Send queue"), "tx-queue", true, false);
        let specs = [
            ("proto", t!("Protocolo", "Protocol"), &proto, true, table::sorter::<ConnRow>("proto", false)),
            ("local", t!("Endereço local", "Local address"), &local, true, table::sorter::<ConnRow>("local-addr", false)),
            ("lport", t!("Porta local", "Local port"), &lport, true, table::sorter::<ConnRow>("local-port", true)),
            ("remote", t!("Endereço remoto", "Remote address"), &remote, true, table::sorter::<ConnRow>("remote-addr", false)),
            ("rport", t!("Porta remota", "Remote port"), &rport, true, table::sorter::<ConnRow>("remote-port", true)),
            ("service", t!("Serviço", "Service"), &service, true, table::sorter::<ConnRow>("service", false)),
            ("state", t!("Estado", "State"), &state, true, table::sorter::<ConnRow>("state-rank", true)),
            ("pid", "PID", &pid, true, table::sorter::<ConnRow>("pid", true)),
            ("program", t!("Programa", "Program"), &program, true, table::sorter::<ConnRow>("program", false)),
            ("user", t!("Usuário", "User"), &user, false, table::sorter::<ConnRow>("user", false)),
            ("rxq", t!("Fila de recebimento", "Receive queue"), &rxq, false, table::sorter::<ConnRow>("rx-queue", true)),
            ("txq", t!("Fila de envio", "Send queue"), &txq, false, table::sorter::<ConnRow>("tx-queue", true)),
        ];
        let mut menu_specs = Vec::new();
        for (id, label, c, default_visible, sorter) in specs {
            c.set_id(Some(id));
            c.set_sorter(Some(&sorter));
            view.append_column(c);
            menu_specs.push(ColumnSpec { id, label, column: c.clone(), default_visible });
        }
        view.sort_by_column(Some(&state), gtk::SortType::Ascending);

        // Barra de filtros
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        toolbar.add_css_class("toolbar");
        let proto_drop = dropdown(&[t!("TCP e UDP", "TCP and UDP"), "TCP", "UDP"], t!("Protocolo", "Protocol"));
        let ip_drop = dropdown(&[t!("IPv4 e IPv6", "IPv4 and IPv6"), "IPv4", "IPv6"], t!("Versão do IP", "IP version"));
        let state_drop = dropdown(
            &[
                t!("Todos os estados", "All states"),
                t!("Escutando", "Listening"),
                t!("Estabelecidas", "Established"),
                t!("Abrindo (SYN)", "Opening (SYN)"),
                t!("Aguardando (TIME_WAIT)", "Waiting (TIME_WAIT)"),
                t!("Fechadas pelo outro lado (CLOSE_WAIT)", "Closed by peer (CLOSE_WAIT)"),
                t!("Fechando", "Closing"),
            ],
            t!("Estado da conexão", "Connection state"),
        );
        for (drop, set) in [
            (&proto_drop, (|f: &mut Filters, v| f.proto = v) as fn(&mut Filters, u32)),
            (&ip_drop, |f, v| f.ip = v),
            (&state_drop, |f, v| f.state = v),
        ] {
            let (fl, f) = (filters.clone(), filter.clone());
            drop.connect_selected_notify(move |d| {
                let mut v = fl.get();
                set(&mut v, d.selected());
                fl.set(v);
                f.changed(gtk::FilterChange::Different);
            });
        }
        toolbar.append(&gtk::Label::new(Some(t!("Mostrar:", "Show:"))));
        toolbar.append(&proto_drop);
        toolbar.append(&ip_drop);
        toolbar.append(&state_drop);

        // Cabeçalho
        let search = gtk::SearchEntry::builder()
            .placeholder_text(t!("Pesquisar endereço, porta ou programa", "Search address, port or program"))
            .width_chars(10)
            .max_width_chars(36)
            .build();
        let (q, f) = (query.clone(), filter.clone());
        search.connect_search_changed(move |e| {
            q.replace(e.text().trim().to_lowercase());
            f.changed(gtk::FilterChange::Different);
        });
        let reload =
            gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t!("Atualizar a lista", "Refresh the list")).action_name("conn.reload").build();
        let cols = columns::menu_button(ID, &menu_specs, &ctx.settings);
        let head = header::build(Some(search.upcast_ref()), &[reload.upcast_ref()], &[cols.upcast_ref()]);

        let summary = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).hexpand(true).build();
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

        let loading = adw::StatusPage::builder().title(t!("Lendo conexões…", "Reading connections…")).build();
        loading.set_child(Some(&gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build()));
        let stack = gtk::Stack::new();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&body, Some("table"));
        let nav = content_page(ID, t!("Conexões", "Connections"), &head, &stack);

        Self {
            me: weak.clone(),
            ctx,
            nav,
            stack,
            store,
            filter,
            filtered,
            selection,
            view,
            summary,
            actions: gio::SimpleActionGroup::new(),
            filters,
            rows: RefCell::default(),
            users: RefCell::new(Users::load(&host)),
            services: connections::services(&host),
            loading: Cell::new(false),
        }
    }

    fn connect(&self) {
        let g = &self.actions;
        let w = || self.me.clone();
        table::add_action(g, "reload", w(), |i| i.refresh());
        table::add_action(g, "copy-local", w(), |i| {
            if let Some(c) = i.selected() {
                i.copy(&addr_text(&c.local), t!("Endereço local copiado", "Local address copied"));
            }
        });
        table::add_action(g, "copy-remote", w(), |i| {
            if let Some(c) = i.selected() {
                i.copy(&addr_text(&c.remote), t!("Endereço remoto copiado", "Remote address copied"));
            }
        });
        table::add_action(g, "copy-line", w(), |i| {
            if let Some(c) = i.selected() {
                i.copy(&c.netstat_line(), t!("Linha copiada", "Line copied"));
            }
        });
        table::add_action(g, "copy-all", w(), |i| {
            // na ordem e com os filtros da tela
            let lines: Vec<String> = (0..i.selection.n_items())
                .filter_map(|p| i.selection.item(p).and_downcast::<ConnRow>().and_then(|r| r.conn()))
                .map(|c| c.netstat_line())
                .collect();
            let text = format!("Proto Recv-Q Send-Q Local Address           Foreign Address         State       PID/Program name\n{}", lines.join("\n"));
            i.copy(&text, &tf!("{} linhas copiadas", "{} lines copied", lines.len()));
        });
        self.nav.insert_action_group("conn", Some(&self.actions));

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
            if i.ctx.is_current(ID) && i.ctx.window.is_visible() {
                i.refresh();
            }
            glib::ControlFlow::Continue
        });
        self.update_actions();
    }

    fn copy(&self, text: &str, done: &str) {
        self.view.clipboard().set_text(text);
        self.ctx.toast(done);
    }

    fn selected(&self) -> Option<Conn> {
        self.selection.selected_item().and_downcast::<ConnRow>().and_then(|r| r.conn())
    }

    fn update_actions(&self) {
        let has = self.selected().is_some();
        for a in ["copy-local", "copy-remote", "copy-line"] {
            table::set_enabled(&self.actions, a, has);
        }
    }

    fn update_summary(&self) {
        let rows = self.rows.borrow();
        let total = rows.len();
        let (mut listen, mut est, mut hidden) = (0, 0, 0);
        for r in rows.values() {
            let Some(c) = r.conn() else { continue };
            listen += usize::from(c.state.group() == StateGroup::Listen);
            est += usize::from(c.state.group() == StateGroup::Established);
            hidden += usize::from(c.inode != 0 && c.pid.is_none());
        }
        let mut text = tf!("{total} conexões · {listen} escutando · {est} estabelecidas", "{total} connections · {listen} listening · {est} established");
        let shown = self.filtered.n_items() as usize;
        if shown != total {
            text.push_str(&tf!(" · mostrando {shown}", " · showing {shown}"));
        }
        self.summary.set_label(&text);
        let tip = (hidden > 0).then(|| {
            tf!(
                "{hidden} sem programa: são de outros usuários (root, systemd…). Só root vê o dono delas, como no netstat -p.",
                "{hidden} without program: they belong to other users (root, systemd…). Only root can see their owner, as with netstat -p."
            )
        });
        self.summary.set_tooltip_text(tip.as_deref());
    }

    fn refresh(&self) {
        if self.loading.get() {
            return;
        }
        self.loading.set(true);
        let w = self.me.clone();
        glib::spawn_future_local(async move {
            let conns = gio::spawn_blocking(|| connections::read(&HostRoot::system())).await.unwrap_or_default();
            let Some(i) = w.upgrade() else { return };
            i.loading.set(false);
            i.apply(conns);
        });
    }

    fn apply(&self, conns: Vec<Conn>) {
        let mut changed = false;
        let mut added = Vec::new();
        let seen: HashSet<String> = conns.iter().map(Conn::key).collect();
        let mut gone = false;
        {
            let mut rows = self.rows.borrow_mut();
            for c in conns {
                let key = c.key();
                match rows.get(&key) {
                    Some(r) => {
                        changed |= r.conn().is_none_or(|old| old.state != c.state || old.pid != c.pid);
                        r.update(c);
                    }
                    None => {
                        let user = self.users.borrow().name(c.uid);
                        let r = ConnRow::new(c.clone(), user, service_of(&c, &self.services));
                        rows.insert(key, r.clone());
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
                if let Some(r) = self.store.item(pos).and_downcast::<ConnRow>()
                    && !r.conn().is_some_and(|c| seen.contains(&c.key()))
                {
                    self.store.remove(pos);
                }
            }
        }
        if !added.is_empty() {
            // usuário novo (ex.: serviço criado agora): relê o /etc/passwd
            if added.iter().any(|r| r.user().parse::<u32>().is_ok()) {
                self.users.replace(Users::load(&HostRoot::system()));
            }
            self.store.extend_from_slice(&added);
        }
        if changed {
            if self.filters.get().state != 0 {
                self.filter.changed(gtk::FilterChange::Different);
            }
            if let Some(s) = self.view.sorter() {
                s.changed(gtk::SorterChange::Different);
            }
        }
        self.stack.set_visible_child_name("table");
        self.update_summary();
        self.update_actions();
        // sonda dos testes (tests/connections.sh): a porta está na lista?
        if let Some(port) = std::env::var("CONTROL_PANEL_CONN_PROBE").ok().and_then(|p| p.parse::<u32>().ok()) {
            let present = (0..self.store.n_items())
                .filter_map(|p| self.store.item(p).and_downcast::<ConnRow>())
                .any(|r| r.local_port() == port && r.state_rank() == 0);
            println!("conn rows={} port={port} present={present}", self.store.n_items());
        }
    }
}

impl Page for ConnectionsPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Conexões", "Connections")
    }
    fn icon(&self) -> &'static str {
        "cp-connections-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn shown(&self) {
        if self.inner.store.n_items() == 0 {
            self.inner.stack.set_visible_child_name("loading");
        }
        self.inner.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cp_core::connections::parse_table;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 3500007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   991        0 21885 1
   1: 0F02000A:A2D4 5DB8D822:01BB 01 00000000:00000000 02:00000A7B 00000000  1000        0 98765 2
   2: 0F02000A:0016 0A02000A:D431 01 00000000:00000000 02:00000A7B 00000000     0        0 98766 2
   3: 0F02000A:A2D6 5DB8D822:01BB 06 00000000:00000000 03:00001538 00000000     0        0 0 3
";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:0277 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 30001 1
   1: 0000000000000000FFFF00000100007F:1F90 0000000000000000FFFF00000100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 30002 1
";
    const UDP: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  110: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000   104        0 22001 2 0000000000000000 0
";

    fn all() -> Vec<Conn> {
        let mut v = parse_table(TCP, Proto::Tcp);
        v.extend(parse_table(TCP6, Proto::Tcp));
        v.extend(parse_table(UDP, Proto::Udp));
        v
    }

    fn ports(f: Filters) -> Vec<u16> {
        all().iter().filter(|c| f.keep(c)).map(|c| c.local.port()).collect()
    }

    #[test]
    fn filtros_de_protocolo_ip_e_estado() {
        assert_eq!(ports(Filters::default()).len(), 7);
        assert_eq!(ports(Filters { proto: 2, ..Default::default() }), [5353]);
        assert_eq!(ports(Filters { proto: 1, ..Default::default() }).len(), 6);
        // IPv4 inclui o IPv6 mapeado (::ffff:127.0.0.1)
        assert_eq!(ports(Filters { ip: 1, ..Default::default() }), [53, 41684, 22, 41686, 8080, 5353]);
        assert_eq!(ports(Filters { ip: 2, ..Default::default() }), [631]);
        assert_eq!(ports(Filters { state: 1, ..Default::default() }), [53, 631, 5353]);
        assert_eq!(ports(Filters { state: 2, ..Default::default() }), [41684, 22, 8080]);
        assert_eq!(ports(Filters { state: 4, ..Default::default() }), [41686]);
        assert_eq!(ports(Filters { proto: 1, ip: 1, state: 1 }), [53]);
    }

    #[test]
    fn servico_da_porta_certa() {
        let names: HashMap<(u16, Proto), String> =
            [((53, Proto::Tcp), "domain"), ((443, Proto::Tcp), "https"), ((22, Proto::Tcp), "ssh"), ((631, Proto::Tcp), "ipp")]
                .into_iter()
                .map(|(k, v)| (k, v.to_string()))
                .collect();
        let got: Vec<Option<&str>> = all().iter().map(|c| service_of(c, &names).map(String::as_str)).collect();
        // escutando: a porta local; saindo para 443: https; entrando no ssh (porta
        // remota efêmera): a local
        assert_eq!(got, [Some("domain"), Some("https"), Some("ssh"), Some("https"), Some("ipp"), None, None]);
    }
}
