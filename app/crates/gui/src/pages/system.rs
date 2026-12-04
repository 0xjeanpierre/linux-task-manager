//! Sistema: informações do computador, discos e data da instalação.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use cp_core::HostRoot;
use cp_core::inventory::baseline;
use cp_core::monitor::Snapshot;
use cp_core::system;

use super::{Ctx, Page, content_page};
use crate::format;
use crate::widgets::header;

const ID: &str = "system";

pub struct SystemPage {
    ctx: Rc<Ctx>,
    nav: adw::NavigationPage,
    uptime: adw::ActionRow,
    memory: adw::ActionRow,
}

fn info_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).subtitle(value).subtitle_selectable(true).build();
    row.add_css_class("property");
    row
}

fn disks_group(host: &HostRoot) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(t!("Armazenamento", "Storage")).build();
    for d in system::read_disks(host) {
        let ratio = d.usage_ratio();
        let row = adw::ActionRow::builder().title(&d.mount_point).subtitle(format!("{} · {}", d.device, d.fs_type)).build();
        let bar = gtk::LevelBar::builder().value(ratio).width_request(160).valign(gtk::Align::Center).build();
        bar.add_offset_value("high", 0.9);
        bar.add_offset_value("full", 1.0);
        let text = gtk::Label::builder()
            .label(tf!("{} livres de {}", "{} free of {}", format::capacity(d.available), format::capacity(d.total)))
            .width_chars(22)
            .xalign(1.0)
            .build();
        text.add_css_class("dim-label");
        text.add_css_class("numeric");
        row.add_suffix(&text);
        row.add_suffix(&bar);
        group.add(&row);
    }
    group
}

impl SystemPage {
    pub fn new(ctx: Rc<Ctx>) -> Self {
        let host = HostRoot::system();
        let os = system::os_info(&host);
        let cpu = system::cpu_info(&host);
        let mem = system::meminfo(&host);

        let page = adw::PreferencesPage::new();
        let pc = adw::PreferencesGroup::builder().title(t!("Este computador", "This computer")).build();
        pc.add(&info_row(t!("Nome do computador", "Computer name"), &system::hostname(&host)));
        pc.add(&info_row(t!("Sistema", "System"), &os.name));
        pc.add(&info_row("Kernel", &system::kernel_release()));
        pc.add(&info_row(t!("Arquitetura", "Architecture"), &system::machine_arch()));
        let uptime = info_row(t!("Tempo de atividade", "Up time"), &system::uptime(&host).map(format::uptime).unwrap_or_default());
        pc.add(&uptime);
        page.add(&pc);

        let hw = adw::PreferencesGroup::builder().title("Hardware").build();
        hw.add(&info_row(t!("Processador", "Processor"), cpu.model.as_deref().unwrap_or("—")));
        let cores = match cpu.physical {
            Some(p) => tf!("{p} núcleos, {} processadores lógicos", "{p} cores, {} logical processors", cpu.logical),
            None => tf!("{} processadores lógicos", "{} logical processors", cpu.logical),
        };
        hw.add(&info_row(t!("Núcleos", "Cores"), &cores));
        let memory = info_row(t!("Memória", "Memory"), "");
        hw.add(&memory);
        page.add(&hw);

        let base = baseline::load(&host);
        if base.available {
            let inst = adw::PreferencesGroup::builder()
                .title(t!("Instalação", "Installation"))
                .description(t!("Lido de /var/log/installer, gravado pelo instalador do sistema", "Read from /var/log/installer, written by the system installer"))
                .build();
            if let Some(t) = base.installed_at {
                inst.add(&info_row(t!("Data da instalação", "Installation date"), &format::date(t, true)));
            }
            if let Some(m) = &base.media {
                inst.add(&info_row(t!("Mídia de instalação", "Installation media"), m));
            }
            page.add(&inst);
        }

        page.add(&disks_group(&host));

        let head = header::build(None, &[], &[]);
        let nav = content_page(ID, t!("Sistema", "System"), &head, &page);
        let this = Self { ctx, nav, uptime, memory };
        this.set_memory(&mem);
        this
    }

    fn set_memory(&self, mem: &system::MemInfo) {
        self.memory.set_subtitle(&tf!("{} ({} em uso)", "{} ({} in use)", format::bytes(mem.total), format::bytes(mem.used())));
    }
}

impl Page for SystemPage {
    fn id(&self) -> &'static str {
        ID
    }
    fn title(&self) -> &'static str {
        t!("Sistema", "System")
    }
    fn icon(&self) -> &'static str {
        "cp-system-symbolic"
    }
    fn nav(&self) -> adw::NavigationPage {
        self.nav.clone()
    }
    fn on_snapshot(&self, snap: &Arc<Snapshot>) {
        if self.ctx.is_current(ID) {
            if let Some(u) = snap.uptime {
                self.uptime.set_subtitle(&format::uptime(u));
            }
            self.set_memory(&snap.mem);
        }
    }
}
