//! O que "veio com o sistema".
//!
//! O instalador do Ubuntu e derivados (Mint, Pop!_OS…) grava no fim da
//! instalação uma cópia do dpkg/status em `initial-status.gz`; o mtime do
//! arquivo marca o fim da instalação.

use std::collections::HashSet;
use std::io::Read;
use std::time::SystemTime;

use flate2::read::GzDecoder;

use super::{Item, Source};
use crate::HostRoot;
use crate::debcontrol::{is_installed, parse_stanzas};

pub const INITIAL_STATUS: &str = "/var/log/installer/initial-status.gz";
pub const MEDIA_INFO: &str = "/var/log/installer/media-info";

/// Limite da descompressão (proteção contra "gzip bomb").
const MAX_UNCOMPRESSED: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct Baseline {
    pub available: bool,
    pub installed_at: Option<SystemTime>,
    pub media: Option<String>,
    packages: HashSet<String>,
    names: HashSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaselineInfo {
    pub available: bool,
    /// Fim da instalação do sistema.
    pub installed_at: Option<SystemTime>,
    /// Ex.: `Linux Mint 22.3 "Zena" - Release amd64 20260108`.
    pub media: Option<String>,
}

impl Baseline {
    pub fn info(&self) -> BaselineInfo {
        BaselineInfo { available: self.available, installed_at: self.installed_at, media: self.media.clone() }
    }
}

pub fn load(host: &HostRoot) -> Baseline {
    let (Some(gz), Some(meta)) = (host.read_bytes(INITIAL_STATUS), host.metadata(INITIAL_STATUS)) else {
        return Baseline::default();
    };
    let mut text = String::new();
    if GzDecoder::new(gz.as_slice()).take(MAX_UNCOMPRESSED).read_to_string(&mut text).is_err() {
        return Baseline::default();
    }

    let mut packages = HashSet::new();
    let mut names = HashSet::new();
    for s in parse_stanzas(&text).filter(is_installed) {
        if let Some(pkg) = s.get("Package") {
            packages.insert(format!("{pkg}:{}", s.get("Architecture").unwrap_or_default()));
            names.insert(pkg.to_string());
        }
    }
    if names.is_empty() {
        return Baseline::default();
    }

    let media = host
        .read_string(MEDIA_INFO)
        .and_then(|t| t.lines().next().map(|l| l.trim().chars().take(200).collect::<String>()))
        .filter(|m| !m.is_empty());

    Baseline { available: true, installed_at: meta.modified().ok(), media, packages, names }
}

/// Preenche `preinstalled`:
///  - APT: o pacote estava no `initial-status`;
///  - Flatpak e local: o diretório do app / o `.desktop` foi criado
///    (birthtime) antes do fim da instalação. Atualizações do Flatpak não
///    mudam a data de criação do diretório do app.
pub fn apply(items: &mut [Item], baseline: &Baseline, host: &HostRoot) {
    let installed_at = baseline.installed_at.filter(|_| baseline.available);
    for item in items {
        item.preinstalled = match (installed_at, item.source) {
            (None, _) => None,
            (Some(_), Source::Apt) => Some(
                baseline.packages.contains(&format!("{}:{}", item.package, item.arch.as_deref().unwrap_or_default()))
                    || baseline.names.contains(&item.package),
            ),
            (Some(limit), _) => {
                let probe = match item.source {
                    Source::Flatpak => item.location.as_deref(),
                    _ => item.details.desktop_file.as_deref(),
                };
                // created() falha quando o kernel/filesystem não informa a data de criação
                probe.and_then(|p| host.metadata(p)).and_then(|m| m.created().ok()).map(|born| born <= limit)
            }
        };
    }
}
