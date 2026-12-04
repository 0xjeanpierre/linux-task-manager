//! Inventário de software do host: pacotes APT/dpkg, Flatpak (sistema e
//! usuário) e programas locais (AppImage, /opt, ~/.local), com a marcação de
//! quais vieram com o sistema.

pub mod baseline;
pub mod dpkg;
pub mod flatpak;
pub mod local;

use std::time::{Duration, Instant, SystemTime};

use crate::HostRoot;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Apt,
    Flatpak,
    Local,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Apt => "APT",
            Source::Flatpak => "Flatpak",
            Source::Local => "Local",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Tem atalho no menu.
    App,
    /// Pacote sem atalho (biblioteca, ferramenta de linha de comando…).
    Package,
    /// Runtime do Flatpak.
    Runtime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    System,
    User,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    // apt
    pub priority: Option<String>,
    pub source_package: Option<String>,
    pub essential: bool,
    pub launchers: Vec<String>,
    pub summary: Option<String>,
    // flatpak
    pub branch: Option<String>,
    pub runtime: Option<String>,
    pub sdk: Option<String>,
    pub license: Option<String>,
    pub release_date: Option<String>,
    // local
    pub desktop_file: Option<String>,
    pub executable: Option<String>,
    pub format: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Único no inventário: `apt:pkg:arch`, `flatpak:scope:kind/id/arch/branch`, `local:<.desktop>`.
    pub id: String,
    pub source: Source,
    pub kind: Kind,
    pub name: String,
    /// Nome do pacote, ID do Flatpak ou nome do .desktop.
    pub package: String,
    pub version: Option<String>,
    pub arch: Option<String>,
    pub size: Option<u64>,
    pub installed_at: Option<SystemTime>,
    pub section: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    pub publisher: Option<String>,
    pub homepage: Option<String>,
    /// Instalado de propósito (e não como dependência).
    pub manual: bool,
    pub scope: Scope,
    /// Valor do `Icon=` (nome do tema ou caminho absoluto).
    pub icon: Option<String>,
    pub location: Option<String>,
    /// Veio com o sistema? `None` quando não dá para saber.
    pub preinstalled: Option<bool>,
    pub details: Details,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Ex.: "pt_BR.UTF-8" (nomes traduzidos dos atalhos).
    pub locale: String,
    /// Home do usuário (Flatpak --user, atalhos e autostart do usuário).
    pub home: Option<String>,
}

impl Options {
    pub fn from_env() -> Self {
        let locale =
            ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
        Self { locale, home: std::env::var("HOME").ok().filter(|h| h.starts_with('/')) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceStats {
    pub available: bool,
    pub total: usize,
    pub apps: usize,
}

impl SourceStats {
    fn of(available: bool, items: &[Item]) -> Self {
        Self { available, total: items.len(), apps: items.iter().filter(|i| i.kind == Kind::App).count() }
    }
}

#[derive(Clone, Debug)]
pub struct Inventory {
    pub items: Vec<Item>,
    pub baseline: baseline::BaselineInfo,
    pub apt: SourceStats,
    pub flatpak: SourceStats,
    pub local: SourceStats,
    /// Quem instalou cada arquivo (para "Publicador" na aba Inicialização).
    pub ownership: dpkg::Ownership,
    pub build_time: Duration,
}

impl Inventory {
    /// Itens instalados de propósito depois da instalação do sistema.
    pub fn added_count(&self) -> Option<usize> {
        self.baseline.available.then(|| self.items.iter().filter(|i| i.manual && i.preinstalled == Some(false)).count())
    }
}

pub fn load(host: &HostRoot, opts: &Options) -> Inventory {
    let started = Instant::now();

    let (dpkg, baseline) = std::thread::scope(|s| {
        let baseline = s.spawn(|| baseline::load(host));
        (dpkg::load(host, opts), baseline.join().unwrap_or_default())
    });
    let flatpak = flatpak::load(host, opts);
    let local = local::load(host, opts, &dpkg.ownership);

    let apt = SourceStats::of(dpkg.available, &dpkg.items);
    let flatpak_stats = SourceStats::of(flatpak.available, &flatpak.items);
    let local_stats = SourceStats::of(local.available, &local.items);

    let mut items = dpkg.items;
    items.extend(flatpak.items);
    items.extend(local.items);
    baseline::apply(&mut items, &baseline, host);

    Inventory {
        items,
        baseline: baseline.info(),
        apt,
        flatpak: flatpak_stats,
        local: local_stats,
        ownership: dpkg.ownership,
        build_time: started.elapsed(),
    }
}

/// Resultado de um provider.
pub struct Loaded {
    pub available: bool,
    pub items: Vec<Item>,
}
