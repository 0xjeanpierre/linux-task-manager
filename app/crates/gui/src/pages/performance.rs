//! Desempenho: lista de recursos com mini-gráficos à esquerda; à direita o
//! gráfico dos últimos 60 s e os detalhes do recurso escolhido.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::net::IpAddr;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use cp_core::HostRoot;
use cp_core::monitor::power::{self, Access, Power};
use cp_core::monitor::{Snapshot, cpu, disk, net};
use cp_core::system::{self, CpuInfo};
use gtk::{gdk, gio, pango};

use super::{Ctx, Page, content_page};
use crate::format;
use crate::widgets::chart::{Chart, History, PALETTE};
use crate::widgets::header;

const ID: &str = "performance";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Cpu,
    Mem,
    Disk(String),
    Net(String),
    /// Placa de vídeo (cardN).
    Gpu(String),
    /// Temperaturas; o número é a quantidade de chips (séries do gráfico).
    Temp(usize),
}

impl Kind {
    fn css(&self) -> &'static str {
        match self {
            Kind::Cpu => "cpu",
            Kind::Mem => "mem",
            Kind::Disk(_) => "disk",
            Kind::Net(_) => "net",
            Kind::Gpu(_) => "gpu",
            Kind::Temp(_) => "temp",
        }
    }

    /// Chave salva nas preferências (recurso mostrado na bandeja).
    fn key(&self) -> String {
        match self {
            Kind::Disk(n) => format!("disk:{n}"),
            Kind::Net(n) => format!("net:{n}"),
            Kind::Gpu(n) => format!("gpu:{n}"),
            k => k.css().into(),
        }
    }
}

/// Seção de um chip na Temperatura.
struct TempChart {
    title: String,
    header: gtk::Label,
    chart: Chart,
    hist: Rc<RefCell<History>>,
    /// Um valor por sensor, na legenda.
    values: Vec<gtk::Label>,
}

struct Resource {
    kind: Kind,
    row: gtk::ListBoxRow,
    mini: Chart,
    hist: Rc<RefCell<History>>,
    title: gtk::Label,
    detail: gtk::Label,
}

pub struct PerformancePage {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    list: gtk::ListBox,
    resources: RefCell<Vec<Resource>>,
    selected: Cell<usize>,
    big: Chart,
    cores_box: gtk::Grid,
    cores: RefCell<Vec<(Chart, Rc<RefCell<History>>)>>,
    /// Um gráfico por dispositivo na Temperatura: (título do chip, rótulo, gráfico, histórico).
    temps: RefCell<Vec<TempChart>>,
    temps_box: gtk::Box,
    /// Ação `perf.per-core` (bool): um gráfico por processador lógico.
    per_core: gio::SimpleAction,
    chart_stack: gtk::Stack,
    title: gtk::Label,
    subtitle: gtk::Label,
    caption: gtk::Label,
    scale: gtk::Label,
    live: gtk::FlowBox,
    facts: gtk::Grid,
    live_values: RefCell<Vec<gtk::Label>>,
    fact_values: RefCell<Vec<gtk::Label>>,
    shape: RefCell<(Option<Kind>, Vec<&'static str>, Vec<&'static str>)>,
    cpu_info: CpuInfo,
    max_mhz: Option<u32>,
    mounts: RefCell<HashMap<String, Vec<String>>>,
    /// SMART de cada disco (UDisks2), relido no máximo a cada minuto.
    smart: RefCell<HashMap<String, (std::time::Instant, Option<crate::smart::Smart>)>>,
    addrs: RefCell<HashMap<String, Vec<IpAddr>>>,
    count: Cell<u64>,
    last: RefCell<Option<Arc<Snapshot>>>,
    /// Por que o consumo da CPU não pode ser lido (calculado uma vez).
    power_access: Cell<Option<Access>>,
}

fn label(class: &str) -> gtk::Label {
    let l = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l
}

impl PerformancePage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let host = HostRoot::system();
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
        list.add_css_class("navigation-sidebar");
        list.add_css_class("perf-list");
        let list_scroll = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).width_request(290).build();

        let title = label("perf-title");
        let subtitle = label("perf-subtitle");
        subtitle.set_xalign(1.0);
        subtitle.set_hexpand(true);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        top.append(&title);
        top.append(&subtitle);

        let caption = label("stat-caption");
        let scale = label("stat-caption");
        scale.set_xalign(1.0);
        scale.set_hexpand(true);
        let axis = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        axis.append(&caption);
        axis.append(&scale);

        let big = Chart::new("cpu", false);
        big.area.set_content_height(60);
        big.area.set_vexpand(true);
        // grade que divide a altura disponível (sem rolagem)
        let cores_box = gtk::Grid::builder().row_homogeneous(true).column_homogeneous(true).row_spacing(6).column_spacing(6).build();
        let chart_stack = gtk::Stack::new();
        chart_stack.add_named(&big.area, Some("total"));
        chart_stack.add_named(&cores_box, Some("cores"));
        let temps_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        chart_stack.add_named(&temps_box, Some("temps"));
        chart_stack.set_vexpand(true);
        // cada tela com a própria altura mínima (a da Temperatura é a maior)
        chart_stack.set_vhomogeneous(false);
        chart_stack.set_hhomogeneous(false);

        let under = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let left = label("stat-caption");
        left.set_label(t!("60 segundos", "60 seconds"));
        left.set_hexpand(true);
        let zero = label("stat-caption");
        zero.set_label("0");
        under.append(&left);
        under.append(&zero);

        // dois cartões de mesma largura: valores ao vivo | detalhes fixos
        let live = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(2)
            .max_children_per_line(3)
            .column_spacing(16)
            .row_spacing(14)
            .valign(gtk::Align::Start)
            .hexpand(true)
            .build();
        let facts = gtk::Grid::builder().column_spacing(16).row_spacing(6).valign(gtk::Align::Start).hexpand(true).build();
        let card = |title: &str, child: &gtk::Widget| {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
            b.add_css_class("card");
            b.add_css_class("stats-card");
            let t = label("stats-card-title");
            t.set_label(title);
            b.append(&t);
            b.append(child);
            b
        };
        let details = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        details.set_homogeneous(true);
        details.append(&card(t!("Agora", "Now"), live.upcast_ref()));
        details.append(&card(t!("Detalhes", "Details"), facts.upcast_ref()));

        let right = gtk::Box::new(gtk::Orientation::Vertical, 6);
        right.set_margin_top(18);
        right.set_margin_bottom(18);
        right.set_margin_start(18);
        right.set_margin_end(18);
        right.append(&top);
        right.append(&axis);
        right.append(&chart_stack);
        right.append(&under);
        details.set_margin_top(18);
        right.append(&details);
        // sem rolagem: os gráficos encolhem e o texto de baixo fica sempre visível
        right.set_hexpand(true);
        let right_scroll = right;

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&list_scroll);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        body.append(&right_scroll);

        let head = header::build(None, &[], &[]);
        let nav = content_page(ID, t!("Desempenho", "Performance"), &head, &body);
        // t!("Por núcleo", "Per core") fica no menu do botão direito sobre o gráfico da CPU
        let per_core = gio::SimpleAction::new_stateful("per-core", None, &false.to_variant());
        let group = gio::SimpleActionGroup::new();
        group.add_action(&per_core);
        nav.insert_action_group("perf", Some(&group));

        let cpu_info = system::cpu_info(&host);
        let inner = Rc::new(Inner {
            ctx,
            nav,
            list,
            resources: RefCell::default(),
            selected: Cell::new(0),
            big,
            cores_box,
            cores: RefCell::default(),
            temps: RefCell::default(),
            temps_box,
            per_core,
            chart_stack,
            title,
            subtitle,
            caption,
            scale,
            live,
            facts,
            live_values: RefCell::default(),
            fact_values: RefCell::default(),
            shape: RefCell::default(),
            max_mhz: cpu::max_freq_mhz(&host),
            cpu_info,
            mounts: RefCell::new(disk::mounts_by_disk(&host, &system::read_disks(&host))),
            smart: RefCell::default(),
            addrs: RefCell::new(net::addresses()),
            count: Cell::new(0),
            last: RefCell::default(),
            power_access: Cell::new(None),
        });
        inner.connect(Rc::downgrade(&inner));
        Self { inner }
    }
}

impl Inner {
    fn connect(&self, weak: Weak<Inner>) {
        let w = weak.clone();
        self.list.connect_row_selected(move |_, row| {
            if let (Some(i), Some(row)) = (w.upgrade(), row) {
                i.selected.set(row.index().max(0) as usize);
                // clique do usuário (página visível): vira o recurso da bandeja
                if i.ctx.is_current(ID) {
                    let key = i.resources.borrow().get(i.selected.get()).map(|r| r.kind.key());
                    if let Some(key) = key {
                        let mut s = i.ctx.settings.borrow_mut();
                        if s.tray_resource != key {
                            s.tray_resource = key;
                            s.save();
                        }
                    }
                }
                i.select();
            }
        });
        let w = weak.clone();
        self.per_core.connect_change_state(move |a, value| {
            if let Some(v) = value {
                a.set_state(v);
            }
            if let Some(i) = w.upgrade() {
                i.select();
            }
        });

        // botão direito no gráfico (só na CPU): menu com t!("Por núcleo", "Per core")
        let menu = gio::Menu::new();
        menu.append(Some(t!("Por núcleo", "Per core")), Some("perf.per-core"));
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_parent(&self.chart_stack);
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        click.connect_pressed(move |g, _, x, y| {
            let Some(i) = weak.upgrade() else { return };
            let is_cpu = i.resources.borrow().get(i.selected.get()).is_some_and(|r| r.kind == Kind::Cpu);
            if is_cpu {
                g.set_state(gtk::EventSequenceState::Claimed);
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        });
        self.chart_stack.add_controller(click);
    }

    fn add_resource(&self, kind: Kind, position: usize) {
        let mini = Chart::new(kind.css(), true);
        mini.area.set_content_width(64);
        mini.area.set_content_height(40);
        let hist = match kind {
            Kind::Net(_) => History::new(2, None),
            Kind::Temp(n) => History::new(n.max(1), Some(100.0)),
            Kind::Mem => History::new(2, Some(100.0)),
            _ => History::new(1, Some(100.0)),
        };
        mini.set_history(&hist);
        let title = label("resource-title");
        let detail = label("resource-detail");
        detail.set_lines(2);
        detail.set_wrap(true);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 4);
        texts.set_valign(gtk::Align::Center);
        texts.append(&title);
        texts.append(&detail);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        content.append(&mini.area);
        content.append(&texts);
        let row = gtk::ListBoxRow::builder().child(&content).build();
        self.list.insert(&row, position as i32);
        self.resources.borrow_mut().insert(position, Resource { kind, row, mini, hist, title, detail });
    }

    /// Lista de recursos segue os dispositivos presentes (pendrive, cabo…).
    fn sync_resources(&self, snap: &Snapshot) {
        let mut wanted = vec![Kind::Cpu, Kind::Mem];
        wanted.extend(snap.disks.iter().map(|d| Kind::Disk(d.device.name.clone())));
        wanted.extend(snap.nets.iter().map(|n| Kind::Net(n.iface.name.clone())));
        wanted.extend(snap.gpus.iter().map(|g| Kind::Gpu(g.card.clone())));
        if !snap.temps.is_empty() {
            wanted.push(Kind::Temp(snap.temps.len()));
        }
        let current: Vec<Kind> = self.resources.borrow().iter().map(|r| r.kind.clone()).collect();
        if current == wanted {
            return;
        }
        let selected_kind = current.get(self.selected.get()).cloned();
        {
            let mut res = self.resources.borrow_mut();
            res.retain(|r| {
                let keep = wanted.contains(&r.kind);
                if !keep {
                    self.list.remove(&r.row);
                }
                keep
            });
        }
        for (i, k) in wanted.iter().enumerate() {
            if !self.resources.borrow().iter().any(|r| &r.kind == k) {
                self.add_resource(k.clone(), i);
            }
        }
        let index = selected_kind.and_then(|k| wanted.iter().position(|w| *w == k)).unwrap_or(0);
        self.selected.set(index);
        if let Some(row) = self.list.row_at_index(index as i32) {
            self.list.select_row(Some(&row));
        }
    }

    fn select(&self) {
        let res = self.resources.borrow();
        let Some(r) = res.get(self.selected.get()) else { return };
        self.big.set_kind(r.kind.css());
        self.big.set_history(&r.hist);
        let cores = r.kind == Kind::Cpu && self.per_core.state().and_then(|v| v.get::<bool>()).unwrap_or(false);
        let view = if cores {
            "cores"
        } else if matches!(r.kind, Kind::Temp(_)) {
            "temps"
        } else {
            "total"
        };
        self.chart_stack.set_visible_child_name(view);
        drop(res);
        if let Some(s) = self.last.borrow().clone() {
            self.render(&s);
        }
    }

    /// Temperatura: uma seção recolhível por chip (CPU, SSD NVMe, placa…),
    /// com uma linha colorida por sensor e a legenda com os valores.
    fn update_temps(&self, snap: &Snapshot) {
        let shape: Vec<(String, usize)> = snap.temps.iter().map(|c| (c.title.clone(), c.sensors.len())).collect();
        let same = self.temps.borrow().iter().map(|t| (t.title.clone(), t.values.len())).eq(shape.iter().cloned());
        if !same {
            while let Some(c) = self.temps_box.first_child() {
                self.temps_box.remove(&c);
            }
            let mut v = Vec::new();
            for chip in &snap.temps {
                let chart = Chart::new("temp", false);
                chart.area.set_content_height(24);
                chart.area.set_vexpand(true);
                chart.area.set_hexpand(true);
                let h = History::new(chip.sensors.len().max(1), Some(100.0));
                h.borrow_mut().multicolor = true;
                chart.set_history(&h);
                let legend = gtk::FlowBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    .homogeneous(true)
                    .min_children_per_line(3)
                    .max_children_per_line(6)
                    .column_spacing(12)
                    .row_spacing(2)
                    .build();
                let mut values = Vec::new();
                for (i, s) in chip.sensors.iter().enumerate() {
                    let (r, g, b) = PALETTE[i % PALETTE.len()];
                    let swatch = gtk::DrawingArea::builder().content_width(22).content_height(12).valign(gtk::Align::Center).build();
                    swatch.set_draw_func(move |_, cr, w, h| {
                        cr.set_source_rgb(r, g, b);
                        cr.rectangle(0.0, 0.0, f64::from(w), f64::from(h));
                        let _ = cr.fill();
                    });
                    let name = label("stat-caption");
                    name.set_label(&s.label);
                    let value = label("");
                    value.add_css_class("numeric");
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    row.append(&swatch);
                    row.append(&name);
                    row.append(&value);
                    legend.append(&row);
                    values.push(value);
                }
                let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                body.set_margin_start(18);
                body.set_margin_top(4);
                body.set_margin_bottom(8);
                body.append(&chart.area);
                body.append(&legend);
                let header = gtk::Label::builder().xalign(0.0).build();
                header.add_css_class("heading");
                body.set_vexpand(true);
                let expander = gtk::Expander::builder().label_widget(&header).child(&body).expanded(true).vexpand(true).build();
                // recolhida, a seção não disputa altura com as abertas
                expander.connect_expanded_notify(|e| e.set_vexpand(e.is_expanded()));
                self.temps_box.append(&expander);
                v.push(TempChart { title: chip.title.clone(), header, chart, hist: h, values });
            }
            self.temps.replace(v);
        }
        for (i, (t, chip)) in self.temps.borrow().iter().zip(&snap.temps).enumerate() {
            let now: Vec<f64> = chip.sensors.iter().map(|s| s.celsius).collect();
            t.hist.borrow_mut().push(&now);
            let crit = chip.crit.map(|c| tf!("  ·  crítica {}", "  ·  critical {}", celsius(c))).unwrap_or_default();
            // a ventoinha junto do processador (a 1ª seção é a CPU)
            let fan = snap.fans.first().filter(|_| i == 0).map(|f| tf!("  ·  ventoinha {}", "  ·  fan {}", rpm(f.rpm))).unwrap_or_default();
            t.header.set_label(&format!("{}   {}{crit}{fan}", chip.title, celsius(chip.main)));
            for (l, s) in t.values.iter().zip(&chip.sensors) {
                l.set_label(&celsius(s.celsius));
            }
        }
    }

    fn ensure_cores(&self, n: usize) {
        let mut cores = self.cores.borrow_mut();
        while cores.len() < n {
            let c = Chart::new("cpu", true);
            c.area.set_content_height(20);
            c.area.add_css_class("core");
            c.area.set_vexpand(true);
            c.area.set_hexpand(true);
            let h = History::new(1, Some(100.0));
            c.set_history(&h);
            cores.push((c, h));
        }
        // mesma quantidade de núcleos em cada linha (8 → 4×2, 12 → 4×3)
        let cols = grid_columns(n).max(1);
        let attached = std::iter::successors(self.cores_box.first_child(), |w| w.next_sibling()).count();
        if attached != cores.len() {
            while let Some(c) = self.cores_box.first_child() {
                self.cores_box.remove(&c);
            }
            for (i, (c, _)) in cores.iter().enumerate() {
                self.cores_box.attach(&c.area, (i % cols) as i32, (i / cols) as i32, 1, 1);
            }
        }
    }

    fn disk_title(&self, index: usize, name: &str) -> String {
        tf!("Disco {index} ({name})", "Disk {index} ({name})")
    }

    fn net_title(snap: &Snapshot, name: &str) -> &'static str {
        match snap.nets.iter().find(|n| n.iface.name == name) {
            Some(n) if n.iface.vpn => "VPN",
            Some(n) if n.iface.wireless => "Wi-Fi",
            _ => "Ethernet",
        }
    }

    fn on_snapshot(&self, snap: &Arc<Snapshot>) {
        self.last.replace(Some(snap.clone()));
        let n = self.count.get();
        self.count.set(n + 1);
        if n % 10 == 9 {
            self.addrs.replace(net::addresses());
        }
        if n % 30 == 29 {
            let host = HostRoot::system();
            self.mounts.replace(disk::mounts_by_disk(&host, &system::read_disks(&host)));
        }
        self.sync_resources(snap);
        self.ensure_cores(snap.cpu.cores.len());
        self.update_temps(snap);
        for (i, (_, h)) in self.cores.borrow().iter().enumerate() {
            h.borrow_mut().push(&[f64::from(snap.cpu.cores.get(i).copied().unwrap_or(0.0))]);
        }

        let mem_pct = if snap.mem.total == 0 { 0.0 } else { snap.mem.used() as f64 / snap.mem.total as f64 * 100.0 };
        let mut disk_index = 0;
        for r in self.resources.borrow().iter() {
            match &r.kind {
                Kind::Cpu => {
                    let cpu = f64::from(snap.cpu.total);
                    r.hist.borrow_mut().push(&[cpu]);
                    r.title.set_label("CPU");
                    let freq = snap.cpu.freq_mhz.map(|m| format!("  {}", format::ghz(m))).unwrap_or_default();
                    let power = match snap.cpu_power {
                        Power::Watts(w) => format!("\n{}", watts(w)),
                        _ => String::new(),
                    };
                    r.detail.set_label(&format!("{}{freq}{power}", format::percent(cpu)));
                }
                Kind::Mem => {
                    let m = &snap.mem;
                    let swap_pct = if m.swap_total == 0 { 0.0 } else { m.swap_used() as f64 / m.swap_total as f64 * 100.0 };
                    r.hist.borrow_mut().push(&[mem_pct, swap_pct]);
                    r.title.set_label(t!("Memória", "Memory"));
                    let swap = if m.swap_total > 0 {
                        format!("\nSwap {}/{}", format::bytes(m.swap_used()), format::bytes(m.swap_total))
                    } else {
                        String::new()
                    };
                    r.detail.set_label(&format!(
                        "{}/{} ({}){swap}",
                        format::bytes(m.used()),
                        format::bytes(m.total),
                        format::percent(mem_pct)
                    ));
                }
                Kind::Disk(name) => {
                    let Some(d) = snap.disks.iter().find(|d| &d.device.name == name) else { continue };
                    r.hist.borrow_mut().push(&[f64::from(d.active)]);
                    r.title.set_label(&self.disk_title(disk_index, name));
                    disk_index += 1;
                    let kind = if d.device.removable {
                        t!("Removível", "Removable")
                    } else if d.device.rotational {
                        t!("HD", "HDD")
                    } else {
                        "SSD"
                    };
                    r.detail.set_label(&format!("{kind}\n{}", format::percent(f64::from(d.active))));
                }
                Kind::Net(name) => {
                    let Some(nt) = snap.nets.iter().find(|n| &n.iface.name == name) else { continue };
                    r.hist.borrow_mut().push(&[nt.rx_bps, nt.tx_bps]);
                    r.title.set_label(Self::net_title(snap, name));
                    r.detail.set_label(&tf!("{name}\nE: {}  R: {}", "{name}\nS: {}  R: {}",
                        format::net_rate(nt.tx_bps).trim_end_matches(" Kbps"),
                        format::net_rate(nt.rx_bps)
                    ));
                }
                Kind::Gpu(card) => {
                    let Some(g) = snap.gpus.iter().find(|g| &g.card == card) else { continue };
                    r.hist.borrow_mut().push(&[f64::from(g.busy.unwrap_or(0.0))]);
                    r.title.set_label(&gpu_title(snap, card));
                    let busy = g.busy.map(|b| format::percent(f64::from(b))).unwrap_or_else(|| "—".into());
                    r.detail.set_label(&format!("{}\n{busy}", g.name));
                }
                Kind::Temp(_) => {
                    let mains: Vec<f64> = snap.temps.iter().map(|c| c.main).collect();
                    r.hist.borrow_mut().push(&mains);
                    r.title.set_label(t!("Temperatura", "Temperature"));
                    r.detail.set_label(&temp_summary(snap));
                }
            }
            r.mini.redraw();
        }
        self.update_tray_feed(snap);
        if self.ctx.is_current(ID) {
            self.render(snap);
        }
    }

    /// Miniatura da bandeja: último recurso clicado; sem nenhum, a
    /// temperatura; sem sensores, a CPU.
    fn update_tray_feed(&self, snap: &Snapshot) {
        let key = self.ctx.settings.borrow().tray_resource.clone();
        let res = self.resources.borrow();
        let r = res
            .iter()
            .find(|r| !key.is_empty() && r.kind.key() == key)
            .or_else(|| res.iter().find(|r| matches!(r.kind, Kind::Temp(_))))
            .or_else(|| res.iter().find(|r| r.kind == Kind::Cpu));
        let Some(r) = r else { return };
        let h = r.hist.borrow();
        let values: Vec<f64> = h.series.first().map(|s| s.iter().copied().collect()).unwrap_or_default();
        let now = values.last().copied().unwrap_or(0.0);
        let label = match &r.kind {
            Kind::Cpu => format!("CPU {}", format::percent(now)),
            Kind::Mem => tf!("Memória {}", "Memory {}", format::percent(now)),
            Kind::Disk(n) => tf!("Disco {n} {}", "Disk {n} {}", format::percent(now)),
            Kind::Net(n) => {
                let rx = snap.nets.iter().find(|x| &x.iface.name == n).map(|x| x.rx_bps).unwrap_or(0.0);
                tf!("Rede {n} ↓ {}", "Network {n} ↓ {}", format::net_rate(rx))
            }
            Kind::Gpu(card) => format!("{} {}", gpu_title(snap, card), format::percent(now)),
            Kind::Temp(_) => snap.temps.first().map(|c| format!("{} {}", c.title, celsius(c.main))).unwrap_or_default(),
        };
        let max = if matches!(r.kind, Kind::Temp(_)) { 100.0 } else { h.scale() };
        self.ctx.tray_feed.replace(Some(crate::tray::Feed { kind: r.kind.css(), values, max, label }));
    }

    /// Painel da direita para o recurso selecionado.
    fn render(&self, snap: &Snapshot) {
        let res = self.resources.borrow();
        let Some(r) = res.get(self.selected.get()) else { return };
        let disk_index = res[..self.selected.get()].iter().filter(|r| matches!(r.kind, Kind::Disk(_))).count();
        let (title, subtitle, caption, scale, live, facts) = self.describe(&r.kind, snap, disk_index, &r.hist.borrow());
        drop(res);
        self.title.set_label(&title);
        self.subtitle.set_label(&subtitle);
        self.caption.set_label(caption);
        self.scale.set_label(&scale);

        let live_caps: Vec<&'static str> = live.iter().map(|(c, _)| *c).collect();
        let fact_caps: Vec<&'static str> = facts.iter().map(|(c, _)| *c).collect();
        let kind = self.resources.borrow().get(self.selected.get()).map(|r| r.kind.clone());
        let same = *self.shape.borrow() == (kind.clone(), live_caps.clone(), fact_caps.clone());
        if !same {
            self.rebuild_details(&live_caps, &fact_caps);
            self.shape.replace((kind, live_caps, fact_caps));
        }
        for (l, (_, v)) in self.live_values.borrow().iter().zip(&live) {
            l.set_label(v);
        }
        for (l, (_, v)) in self.fact_values.borrow().iter().zip(&facts) {
            // 1ª linha no cartão; o resto (detalhes) só na dica do mouse
            let first = v.lines().next().unwrap_or_default();
            if l.label() != first {
                l.set_label(first);
                l.set_tooltip_text(Some(&v.replace('\n', " · ")));
            }
        }
        self.big.redraw();
        for (c, _) in self.cores.borrow().iter() {
            c.redraw();
        }
        for t in self.temps.borrow().iter() {
            t.chart.redraw();
        }
    }

    /// SMART do disco, do cache (D-Bus no máximo uma vez por minuto).
    fn smart_of(&self, name: &str) -> Option<crate::smart::Smart> {
        let fresh = |t: &std::time::Instant| t.elapsed() < std::time::Duration::from_secs(60);
        if let Some((t, s)) = self.smart.borrow().get(name)
            && fresh(t)
        {
            return s.clone();
        }
        let s = crate::smart::read(name);
        self.smart.borrow_mut().insert(name.to_string(), (std::time::Instant::now(), s.clone()));
        s
    }

    fn rebuild_details(&self, live: &[&str], facts: &[&str]) {
        while let Some(c) = self.live.first_child() {
            self.live.remove(&c);
        }
        while let Some(c) = self.facts.first_child() {
            self.facts.remove(&c);
        }
        let mut lv = Vec::new();
        for cap in live {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let c = label("stat-caption");
            c.set_label(cap);
            let v = label("stat-value");
            v.add_css_class("numeric");
            b.append(&c);
            b.append(&v);
            self.live.append(&b);
            lv.push(v);
        }
        let mut fv = Vec::new();
        for (i, cap) in facts.iter().enumerate() {
            let c = label("stat-caption");
            c.set_label(cap);
            c.set_ellipsize(pango::EllipsizeMode::None);
            c.set_valign(gtk::Align::Baseline);
            let v = label("");
            // uma linha só (o texto completo fica na dica): a altura não cresce
            v.set_ellipsize(pango::EllipsizeMode::End);
            v.set_hexpand(true);
            v.set_xalign(1.0);
            v.set_valign(gtk::Align::Baseline);
            self.facts.attach(&c, 0, i as i32, 1, 1);
            self.facts.attach(&v, 1, i as i32, 1, 1);
            fv.push(v);
        }
        self.live_values.replace(lv);
        self.fact_values.replace(fv);
    }

    #[allow(clippy::type_complexity)]
    fn describe(
        &self,
        kind: &Kind,
        snap: &Snapshot,
        disk_index: usize,
        hist: &History,
    ) -> (String, String, &'static str, String, Vec<(&'static str, String)>, Vec<(&'static str, String)>) {
        let na = || "—".to_string();
        match kind {
            Kind::Cpu => {
                let procs = snap.processes.iter().filter(|p| !p.kernel_thread).count();
                let mut live = vec![
                    (t!("Utilização", "Utilization"), format::percent(f64::from(snap.cpu.total))),
                    (t!("Velocidade", "Speed"), snap.cpu.freq_mhz.map(format::ghz).unwrap_or_else(na)),
                ];
                if snap.cpu_power != Power::Unsupported {
                    let w = if let Power::Watts(w) = snap.cpu_power { watts(w) } else { na() };
                    live.push((t!("Consumo", "Power"), w));
                }
                live.extend([
                    (t!("Processos", "Processes"), procs.to_string()),
                    (t!("Threads", "Threads"), snap.thread_count.to_string()),
                    (t!("Tempo de atividade", "Up time"), snap.uptime.map(format::uptime).unwrap_or_else(na)),
                ]);
                let mut facts = vec![
                    (t!("Velocidade máxima:", "Maximum speed:"), self.max_mhz.map(format::ghz).unwrap_or_else(na)),
                    (t!("Núcleos:", "Cores:"), self.cpu_info.physical.map(|n| n.to_string()).unwrap_or_else(na)),
                    (t!("Processadores lógicos:", "Logical processors:"), self.cpu_info.logical.to_string()),
                ];
                if snap.cpu_power == Power::Denied {
                    facts.push((t!("Consumo:", "Power:"), power_hint(self.power_access())));
                }
                ("CPU".into(), self.cpu_info.model.clone().unwrap_or_default(), t!("% de utilização", "% utilization"), "100%".into(), live, facts)
            }
            Kind::Mem => {
                let m = &snap.mem;
                let sw = &snap.swap;
                let mut live = vec![
                    (t!("Em uso", "In use"), format::bytes(m.used())),
                    (t!("Disponível", "Available"), format::bytes(m.available)),
                    (t!("Em cache", "Cached"), format::bytes(m.cached)),
                    (t!("Swap em uso", "Swap in use"), format::bytes(m.swap_used())),
                ];
                let (_, ram): (u64, u64) = sw.zram.iter().fold((0, 0), |(o, r), z| (o + z.original, r + z.mem_used));
                if !sw.zram.is_empty() {
                    live.push((t!("Zram (RAM usada)", "Zram (RAM used)"), format::bytes(ram)));
                }
                if let Some(z) = sw.zswap.as_ref().filter(|z| z.enabled) {
                    live.push((t!("Zswap (RAM usada)", "Zswap (RAM used)"), format::bytes(z.pool)));
                }
                let mut facts = vec![
                    (t!("Livre (sem cache):", "Free (not cached):"), format::bytes(m.free)),
                    ("Buffers:", format::bytes(m.buffers)),
                    (t!("Swap total:", "Total swap:"), format::bytes(m.swap_total)),
                ];
                for d in &sw.devices {
                    let kind = if d.name.contains("zram") {
                        "zram"
                    } else if d.kind == "file" {
                        "arquivo"
                    } else {
                        t!("partição", "partition")
                    };
                    facts.push((
                        intern(&format!("Swap {}:", d.name.rsplit('/').next().unwrap_or(&d.name))),
                        tf!("{} de {}\n{kind}, prioridade {}", "{} of {}\n{kind}, priority {}", format::bytes(d.used), format::bytes(d.size), d.priority),
                    ));
                }
                if sw.devices.is_empty() {
                    facts.push(("Swap:", t!("nenhuma", "none").into()));
                }
                for z in &sw.zram {
                    let ratio = z.ratio().map(|r| tf!(", taxa {}×", ", ratio {}×", format::decimal(r, 1))).unwrap_or_default();
                    facts.push((
                        intern(&format!("{}:", z.name)),
                        tf!("{} → {} de RAM\nmáx. {}, {}{ratio}", "{} → {} of RAM\nmax. {}, {}{ratio}",
                            format::bytes(z.original),
                            format::bytes(z.mem_used),
                            format::bytes(z.disksize),
                            z.algorithm.as_deref().unwrap_or("—")
                        ),
                    ));
                }
                if let Some(z) = &sw.zswap {
                    let c = z.compressor.as_deref().unwrap_or("—");
                    facts.push(("Zswap:", if z.enabled { tf!("ativo ({c})", "active ({c})") } else { t!("desativado", "disabled").into() }));
                }
                (
                    t!("Memória", "Memory").into(),
                    tf!("{} no total", "{} total", format::bytes(m.total)),
                    t!("Uso de memória (tracejado: swap)", "Memory usage (dashed: swap)"),
                    format::bytes(m.total),
                    live,
                    facts,
                )
            }
            Kind::Disk(name) => {
                let d = snap.disks.iter().find(|d| &d.device.name == name);
                let dev = d.map(|d| d.device.clone());
                let kind = dev.as_ref().map_or("—", |d| {
                    if d.removable {
                        t!("Removível", "Removable")
                    } else if d.rotational {
                        t!("HD", "HDD")
                    } else {
                        "SSD"
                    }
                });
                let mounts = self.mounts.borrow().get(name).map(|m| m.join(", ")).filter(|m| !m.is_empty()).unwrap_or_else(na);
                let smart = self.smart_of(name);
                (
                    self.disk_title(disk_index, name),
                    dev.as_ref().and_then(|d| d.model.clone()).unwrap_or_default(),
                    t!("Tempo ativo", "Active time"),
                    "100%".into(),
                    vec![
                        (t!("Tempo ativo", "Active time"), d.map(|d| format::percent(f64::from(d.active))).unwrap_or_else(na)),
                        (t!("Leitura", "Read"), d.map(|d| format::disk_rate(d.read_bps)).unwrap_or_else(na)),
                        (t!("Gravação", "Write"), d.map(|d| format::disk_rate(d.write_bps)).unwrap_or_else(na)),
                    ],
                    vec![
                        (t!("Capacidade:", "Capacity:"), dev.as_ref().map(|d| format::capacity(d.size)).unwrap_or_else(na)),
                        (t!("Tipo:", "Type:"), kind.into()),
                        (t!("Dispositivo:", "Device:"), format!("/dev/{name}")),
                        (t!("Montagens:", "Mount points:"), mounts),
                        (t!("Nº de série:", "Serial number:"), smart.as_ref().and_then(|s| s.serial.clone()).unwrap_or_else(na)),
                        ("Firmware:", smart.as_ref().and_then(|s| s.firmware.clone()).unwrap_or_else(na)),
                        (t!("Modo de transferência:", "Transfer mode:"), smart.as_ref().and_then(|s| s.transfer_mode.clone()).unwrap_or_else(na)),
                        (t!("Horas ligado:", "Power-on hours:"), smart.as_ref().and_then(|s| s.power_on_hours).map(power_on).unwrap_or_else(na)),
                        (t!("Vezes ligado:", "Power-on count:"), smart.as_ref().and_then(|s| s.power_cycles).map(|n| format::thousands(n as usize)).unwrap_or_else(na)),
                    ],
                )
            }
            Kind::Net(name) => {
                let n = snap.nets.iter().find(|n| &n.iface.name == name);
                let addrs = self.addrs.borrow().get(name).cloned().unwrap_or_default();
                let v4: Vec<String> = addrs.iter().filter(|a| a.is_ipv4()).map(ToString::to_string).collect();
                let v6: Vec<String> = addrs.iter().filter(|a| a.is_ipv6()).map(ToString::to_string).collect();
                let join = |v: Vec<String>| if v.is_empty() { na() } else { v.join("\n") };
                (
                    Self::net_title(snap, name).into(),
                    name.clone(),
                    t!("Vazão (linha: recebimento; tracejado: envio)", "Throughput (line: receive; dashed: send)"),
                    format::net_rate(hist.scale()),
                    vec![
                        (t!("Enviar", "Send"), n.map(|n| format::net_rate(n.tx_bps)).unwrap_or_else(na)),
                        (t!("Receber", "Receive"), n.map(|n| format::net_rate(n.rx_bps)).unwrap_or_else(na)),
                    ],
                    vec![
                        ("Interface:", name.clone()),
                        (t!("Velocidade do link:", "Link speed:"), n.and_then(|n| n.iface.speed_mbps).map(|s| format!("{s} Mbps")).unwrap_or_else(na)),
                        (t!("Endereço IPv4:", "IPv4 address:"), join(v4)),
                        (t!("Endereço IPv6:", "IPv6 address:"), join(v6)),
                    ],
                )
            }
            Kind::Gpu(card) => {
                let g = snap.gpus.iter().find(|g| &g.card == card);
                let mhz = |v: Option<u32>| v.map(|f| tf!("{} MHz", "{} MHz", f)).unwrap_or_else(na);
                let mut live = vec![
                    (t!("Utilização", "Utilization"), g.and_then(|g| g.busy).map(|b| format::percent(f64::from(b))).unwrap_or_else(na)),
                    (t!("Frequência", "Frequency"), mhz(g.and_then(|g| g.freq_mhz))),
                ];
                if let Some((used, total)) = g.and_then(|g| Some((g.vram_used?, g.vram_total?))) {
                    live.push((t!("Memória dedicada", "Dedicated memory"), tf!("{} de {}", "{} of {}", format::bytes(used), format::bytes(total))));
                }
                (
                    gpu_title(snap, card),
                    g.map(|g| g.name.clone()).unwrap_or_default(),
                    t!("% de utilização", "% utilization"),
                    "100%".into(),
                    live,
                    vec![
                        (t!("Frequência máxima:", "Maximum frequency:"), mhz(g.and_then(|g| g.max_freq_mhz))),
                        ("Driver:", g.map(|g| g.driver.clone()).filter(|d| !d.is_empty()).unwrap_or_else(na)),
                        (t!("ID PCI:", "PCI ID:"), g.map(|g| g.pci_id.clone()).unwrap_or_else(na)),
                        (t!("Dispositivo:", "Device:"), format!("/sys/class/drm/{card}")),
                    ],
                )
            }
            Kind::Temp(_) => {
                let t = &snap.temps;
                let legend = match t.len() {
                    0 | 1 => "°C".to_string(),
                    _ => t!("°C por dispositivo", "°C per device").to_string(),
                };
                // o título de cada seção já mostra a temperatura: sem números
                // repetidos; o cartão "Agora" fica com as ventoinhas
                let live: Vec<(&'static str, String)> = snap.fans.iter().map(|f| (intern(&fan_caption(f, &snap.fans)), rpm(f.rpm))).collect();
                // cada sensor já aparece na legenda da sua seção
                let facts = Vec::new();
                (t!("Temperatura", "Temperature").into(), t!("Sensores do kernel (hwmon)", "Kernel sensors (hwmon)").into(), intern(&legend), "100 °C".into(), live, facts)
            }
        }
    }
}

impl Inner {
    fn power_access(&self) -> Access {
        if let Some(a) = self.power_access.get() {
            return a;
        }
        let user = std::env::var("USER").unwrap_or_default();
        let a = power::access(&HostRoot::system(), &user);
        self.power_access.set(Some(a));
        a
    }
}

/// Valor do "Consumo:" sem permissão: 1ª linha no cartão, o resto na dica.
fn power_hint(a: Access) -> String {
    let g = power::GROUP;
    match a {
        Access::Relogin => tf!(
            "saia e entre na sessão\nVocê já está no grupo {g}: a leitura do consumo vale a partir da próxima sessão.",
            "log out and back in\nYou are already in the {g} group: power readings work from the next session on."
        ),
        Access::NotMember => tf!(
            "sem permissão\nEntre no grupo {g} (sudo adduser $USER {g}) e depois saia e entre na sessão.",
            "no permission\nJoin the {g} group (sudo adduser $USER {g}), then log out and back in."
        ),
        Access::NoGroup => tf!(
            "sem permissão\nO kernel só deixa root ler o contador de energia (RAPL). O pacote .deb libera a leitura para o grupo {g}.",
            "no permission\nThe kernel only lets root read the energy counter (RAPL). The .deb package allows the {g} group to read it."
        ),
    }
}

fn watts(w: f64) -> String {
    format!("{} W", format::decimal(w, 1))
}

fn rpm(v: u32) -> String {
    format!("{} RPM", format::thousands(v as usize))
}

/// Nome da ventoinha no cartão; com rótulos repetidos entre chips, o chip junto.
fn fan_caption(f: &cp_core::monitor::fan::Fan, all: &[cp_core::monitor::fan::Fan]) -> String {
    if all.iter().filter(|o| o.label == f.label).count() > 1 { format!("{} ({})", f.label, f.chip) } else { f.label.clone() }
}

/// Texto da Temperatura na lista: dois chips, com a ventoinha ao lado da CPU.
fn temp_summary(snap: &Snapshot) -> String {
    let fan = snap.fans.first().map(|f| format!(" · {}", rpm(f.rpm))).unwrap_or_default();
    snap.temps
        .iter()
        .take(2)
        .enumerate()
        .map(|(i, c)| format!("{} {}{}", c.title, celsius(c.main), if i == 0 { fan.as_str() } else { "" }))
        .collect::<Vec<_>>()
        .join("\n")
}

fn celsius(v: f64) -> String {
    format!("{} °C", format::decimal(v, 0))
}

/// Rótulos dinâmicos (nomes de sensores) como `&'static str`: o conjunto é
/// pequeno e fixo enquanto o hardware não muda.
fn intern(s: &str) -> &'static str {
    use std::collections::HashSet;
    thread_local! {
        static SEEN: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if let Some(v) = seen.get(s) {
            return *v;
        }
        let v: &'static str = Box::leak(s.to_string().into_boxed_str());
        seen.insert(v);
        v
    })
}

impl Page for PerformancePage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Desempenho", "Performance")
    }
    fn icon(&self) -> &'static str {
        "cp-performance-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.inner.nav.clone()
    }
    fn on_snapshot(&self, snap: &Arc<Snapshot>) {
        self.inner.on_snapshot(snap);
    }
    fn shown(&self) {
        self.inner.select();
    }
}

/// Colunas da grade por núcleo: o menor divisor de `n` que não seja menor que
/// √n, para todas as linhas ficarem completas (até 8 colunas).
fn grid_columns(n: usize) -> usize {
    if n <= 1 {
        return 1;
    }
    let root = (n as f64).sqrt().ceil() as usize;
    (root..=n.min(8)).find(|d| n.is_multiple_of(*d)).unwrap_or(root)
}

/// Horas ligado: "5.390 h (224 dias)".
fn power_on(hours: u64) -> String {
    let h = format::thousands(hours as usize);
    match hours / 24 {
        0 => format!("{h} h"),
        1 => tf!("{h} h (1 dia)", "{h} h (1 day)"),
        d => tf!("{h} h ({} dias)", "{h} h ({} days)", format::thousands(d as usize)),
    }
}

/// "GPU" com uma placa; "GPU 0", "GPU 1"… com várias.
fn gpu_title(snap: &Snapshot, card: &str) -> String {
    if snap.gpus.len() <= 1 {
        return "GPU".into();
    }
    let i = snap.gpus.iter().position(|g| g.card == card).unwrap_or(0);
    format!("GPU {i}")
}

#[cfg(test)]
mod grid_tests {
    #[test]
    fn linhas_iguais() {
        let c = super::grid_columns;
        assert_eq!((c(2), c(4), c(6), c(8), c(12), c(16), c(32)), (2, 2, 3, 4, 4, 4, 8));
    }
}


#[cfg(test)]
mod kind_tests {
    use super::Kind;
    use crate::widgets::chart::KINDS;

    /// Toda classe de cor usada pela página precisa estar em `KINDS`: antes a
    /// "gpu" ficava de fora, não era removida e pintava os outros recursos.
    #[test]
    fn classes_de_cor_conhecidas() {
        let all = [
            Kind::Cpu,
            Kind::Mem,
            Kind::Disk(String::new()),
            Kind::Net(String::new()),
            Kind::Gpu(String::new()),
            Kind::Temp(0),
        ];
        for k in all {
            assert!(KINDS.contains(&k.css()), "{k:?} usa classe fora de KINDS");
        }
    }
}

#[cfg(test)]
mod fan_power_tests {
    use super::*;
    use cp_core::monitor::fan::Fan;
    use cp_core::monitor::temp::Chip;

    fn chip(title: &str, main: f64) -> Chip {
        Chip { name: String::new(), title: title.into(), main, crit: None, sensors: Vec::new() }
    }

    fn fan(chip: &str, label: &str, rpm: u32) -> Fan {
        Fan { id: format!("{chip}{label}"), chip: chip.into(), label: label.into(), rpm }
    }

    #[test]
    fn ventoinha_ao_lado_da_temperatura_da_cpu() {
        let mut snap = Snapshot { temps: vec![chip("CPU", 52.0), chip("SSD NVMe", 35.0), chip("Wi-Fi", 40.0)], ..Default::default() };
        assert_eq!(temp_summary(&snap), "CPU 52 °C\nSSD NVMe 35 °C");
        snap.fans = vec![fan("Notebook", "Ventoinha 1", 2300)];
        assert_eq!(temp_summary(&snap), "CPU 52 °C · 2.300 RPM\nSSD NVMe 35 °C");
    }

    #[test]
    fn nomes_das_ventoinhas_e_unidades() {
        let a = [fan("Placa-mãe", "Ventoinha 1", 800), fan("Notebook", "Ventoinha 1", 2000), fan("Placa-mãe", "CPU Fan", 900)];
        assert_eq!(fan_caption(&a[0], &a), "Ventoinha 1 (Placa-mãe)");
        assert_eq!(fan_caption(&a[2], &a), "CPU Fan");
        assert_eq!(watts(4.26), "4,3 W");
        assert_eq!(rpm(0), "0 RPM");
    }

    #[test]
    fn dica_do_consumo_sem_permissao() {
        // 1ª linha no cartão, o resto (como resolver) na dica
        assert_eq!(power_hint(Access::Relogin).lines().next(), Some("saia e entre na sessão"));
        assert!(power_hint(Access::NotMember).contains("sudo adduser $USER cpu-power"));
        assert!(power_hint(Access::NoGroup).starts_with("sem permissão\n"));
    }
}
