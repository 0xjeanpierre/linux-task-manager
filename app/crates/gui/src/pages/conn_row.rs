//! Linha da tabela de conexões (um socket TCP ou UDP).

use std::cell::{Cell, RefCell};

use cp_core::connections::{Conn, State, addr_text, ip_text};
use gtk::subclass::prelude::*;
use gtk::{glib, prelude::*};

mod imp {
    use super::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::ConnRow)]
    pub struct ConnRow {
        /// "tcp", "tcp6", "udp", "udp6".
        #[property(get)]
        pub proto: RefCell<String>,
        #[property(get)]
        pub local_addr: RefCell<String>,
        #[property(get)]
        pub local_port: Cell<u32>,
        #[property(get)]
        pub local_port_text: RefCell<String>,
        #[property(get)]
        pub remote_addr: RefCell<String>,
        #[property(get)]
        pub remote_port: Cell<u32>,
        #[property(get)]
        pub remote_port_text: RefCell<String>,
        /// Nome da porta em /etc/services (da local se escutando, senão da remota).
        #[property(get)]
        pub service: RefCell<String>,
        #[property(get)]
        pub state: RefCell<String>,
        /// Nome do netstat (LISTEN, ESTABLISHED…), na dica do Estado.
        #[property(get)]
        pub raw_state: RefCell<String>,
        /// Ordem do Estado: escutando, estabelecida, abrindo, o resto.
        #[property(get)]
        pub state_rank: Cell<i32>,
        /// `""`, `accent` (escutando) ou `dim-label` (fechando).
        #[property(get)]
        pub state_class: RefCell<String>,
        #[property(get)]
        pub pid: Cell<u32>,
        #[property(get)]
        pub pid_text: RefCell<String>,
        #[property(get)]
        pub program: RefCell<String>,
        #[property(get)]
        pub user: RefCell<String>,
        #[property(get)]
        pub rx_queue: Cell<u64>,
        #[property(get)]
        pub tx_queue: Cell<u64>,

        pub conn: RefCell<Option<Conn>>,
        pub search: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConnRow {
        const NAME: &'static str = "CpConnRow";
        type Type = super::ConnRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ConnRow {}
}

glib::wrapper! {
    pub struct ConnRow(ObjectSubclass<imp::ConnRow>);
}

fn rank(s: State) -> i32 {
    match s {
        State::Listen => 0,
        State::Established => 1,
        State::SynSent | State::SynRecv | State::NewSynRecv => 2,
        State::CloseWait => 3,
        State::TimeWait => 5,
        _ => 4,
    }
}

fn port_text(p: u16) -> String {
    if p == 0 { "*".into() } else { p.to_string() }
}

impl ConnRow {
    pub fn new(c: Conn, user: String, service: Option<&String>) -> Self {
        let row: Self = glib::Object::new();
        set_text!(row, proto, "proto", c.proto_name());
        set_text!(row, local_addr, "local-addr", ip_text(&c.local.ip()));
        set_cell!(row, local_port, "local-port", u32::from(c.local.port()));
        set_text!(row, local_port_text, "local-port-text", port_text(c.local.port()));
        set_text!(row, remote_addr, "remote-addr", ip_text(&c.remote.ip()));
        set_cell!(row, remote_port, "remote-port", u32::from(c.remote.port()));
        set_text!(row, remote_port_text, "remote-port-text", port_text(c.remote.port()));
        set_text!(row, service, "service", service.cloned().unwrap_or_default());
        set_text!(row, user, "user", user);
        row.update(c);
        row
    }

    /// O que muda num socket que continua aberto: estado, filas e dono.
    pub fn update(&self, c: Conn) {
        set_text!(self, state, "state", c.state.label().to_string());
        set_text!(self, raw_state, "raw-state", c.state.netstat(c.proto));
        set_cell!(self, state_rank, "state-rank", rank(c.state));
        let class = match c.state {
            State::Listen => "accent",
            State::TimeWait | State::FinWait1 | State::FinWait2 | State::LastAck | State::Closing | State::Close => "dim-label",
            _ => "",
        };
        set_text!(self, state_class, "state-class", class.to_string());
        set_cell!(self, pid, "pid", c.pid.unwrap_or(0));
        set_text!(self, pid_text, "pid-text", c.pid.map(|p| p.to_string()).unwrap_or_default());
        set_text!(self, program, "program", c.program.clone().unwrap_or_default());
        set_cell!(self, rx_queue, "rx-queue", c.rx_queue);
        set_cell!(self, tx_queue, "tx-queue", c.tx_queue);
        let imp = self.imp();
        imp.search.replace(
            format!(
                "{} {} {} {} {} {} {}",
                imp.proto.borrow(),
                addr_text(&c.local),
                addr_text(&c.remote),
                imp.service.borrow(),
                c.state.netstat(c.proto),
                imp.pid_text.borrow(),
                imp.program.borrow()
            )
            .to_lowercase(),
        );
        imp.conn.replace(Some(c));
    }

    pub fn conn(&self) -> Option<Conn> {
        self.imp().conn.borrow().clone()
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.imp().search.borrow().contains(query)
    }
}
