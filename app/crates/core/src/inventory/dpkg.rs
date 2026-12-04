//! Pacotes .deb instalados (dpkg).

use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

use super::{Details, Item, Kind, Options, Scope, Source};
use crate::HostRoot;
use crate::debcontrol::{is_installed, parse_auto_installed, parse_stanzas, synopsis};
use crate::keyfile::{DesktopEntry, parse_desktop_entry};

const INFO_DIR: &str = "/var/lib/dpkg/info";
const DESKTOP_PREFIX: &str = "/usr/share/applications/";
const AUTOSTART_PREFIX: &str = "/etc/xdg/autostart/";
pub const BIN_DIRS: [&str; 5] = ["/usr/bin/", "/bin/", "/usr/sbin/", "/sbin/", "/usr/games/"];

/// Arquivos que pertencem a algum pacote (de `info/*.list`).
#[derive(Clone, Debug, Default)]
pub struct Ownership {
    /// `.desktop` em /usr/share/applications → pacote ("pkg" ou "pkg:arch").
    pub desktop_files: HashMap<String, String>,
    /// `.desktop` em /etc/xdg/autostart → pacote.
    pub autostart_files: HashMap<String, String>,
    /// Executáveis em /usr/bin, /bin, /usr/sbin, /sbin, /usr/games.
    pub bins: HashSet<String>,
    /// Diretórios de 1º nível em /opt (ex.: /opt/google).
    pub opt_dirs: HashSet<String>,
}

impl Ownership {
    fn merge(&mut self, other: Ownership) {
        self.desktop_files.extend(other.desktop_files);
        self.autostart_files.extend(other.autostart_files);
        self.bins.extend(other.bins);
        self.opt_dirs.extend(other.opt_dirs);
    }

    /// Nome do pacote dono de um arquivo de autostart, sem o sufixo ":arch".
    pub fn autostart_owner(&self, path: &str) -> Option<&str> {
        self.autostart_files.get(path).map(|k| k.split(':').next().unwrap_or(k))
    }
}

struct ListInfo {
    mtime: Option<SystemTime>,
    desktop_files: Vec<String>,
}

fn read_chunk(host: &HostRoot, names: &[String]) -> (Vec<(String, ListInfo)>, Ownership) {
    let mut lists = Vec::with_capacity(names.len());
    let mut own = Ownership::default();
    for name in names {
        let key = name.trim_end_matches(".list").to_string();
        let path = format!("{INFO_DIR}/{name}");
        let mtime = host.metadata(&path).and_then(|m| m.modified().ok());
        let mut desktop_files = Vec::new();
        if let Some(text) = host.read_string(&path) {
            for line in text.lines() {
                if line.starts_with(DESKTOP_PREFIX) && line.ends_with(".desktop") {
                    desktop_files.push(line.to_string());
                    own.desktop_files.insert(line.to_string(), key.clone());
                } else if line.starts_with(AUTOSTART_PREFIX) && line.ends_with(".desktop") {
                    own.autostart_files.insert(line.to_string(), key.clone());
                } else if let Some(rest) = line.strip_prefix("/opt/") {
                    if !rest.is_empty() && !rest.contains('/') {
                        own.opt_dirs.insert(line.to_string());
                    }
                } else if BIN_DIRS.iter().any(|d| line.starts_with(d)) {
                    own.bins.insert(line.to_string());
                }
            }
        }
        lists.push((key, ListInfo { mtime, desktop_files }));
    }
    (lists, own)
}

/// Lê os `info/*.list` (um por pacote, com todos os caminhos instalados) em
/// paralelo: são milhares de arquivos.
fn read_file_lists(host: &HostRoot) -> (HashMap<String, ListInfo>, Ownership) {
    let names: Vec<String> = host.read_dir(INFO_DIR).into_iter().map(|e| e.name).filter(|n| n.ends_with(".list")).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = names.len().div_ceil(threads).max(1);

    let parts: Vec<_> = std::thread::scope(|s| {
        let handles: Vec<_> = names.chunks(chunk).map(|c| s.spawn(move || read_chunk(host, c))).collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    let mut lists = HashMap::with_capacity(names.len());
    let mut ownership = Ownership::default();
    for (part_lists, part_own) in parts {
        lists.extend(part_lists);
        ownership.merge(part_own);
    }
    (lists, ownership)
}

/// Só a tabela de "quem instalou cada arquivo" (sem montar o inventário).
pub fn file_ownership(host: &HostRoot) -> Ownership {
    read_file_lists(host).1
}

fn basename_stem(path: &str) -> &str {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.strip_suffix(".desktop").unwrap_or(base)
}

/// Atalho principal de um pacote com vários: o de mesmo nome, ou o que
/// termina com o nome, ou o primeiro.
fn pick_primary<'a>(pkg: &str, entries: &[(&'a str, &'a DesktopEntry)]) -> Option<(&'a str, &'a DesktopEntry)> {
    entries
        .iter()
        .find(|(p, _)| basename_stem(p) == pkg)
        .or_else(|| entries.iter().find(|(p, _)| basename_stem(p).ends_with(pkg)))
        .or_else(|| entries.first())
        .copied()
}

pub struct DpkgLoaded {
    pub available: bool,
    pub items: Vec<Item>,
    pub ownership: Ownership,
}

pub fn load(host: &HostRoot, opts: &Options) -> DpkgLoaded {
    let Some(status) = host.read_string("/var/lib/dpkg/status") else {
        return DpkgLoaded { available: false, items: Vec::new(), ownership: Ownership::default() };
    };
    let auto = host.read_string("/var/lib/apt/extended_states").map(|t| parse_auto_installed(&t)).unwrap_or_default();
    let (lists, ownership) = read_file_lists(host);

    let installed: Vec<_> = parse_stanzas(&status)
        .filter(|s| s.get("Package").is_some() && is_installed(s))
        .map(|s| {
            let pkg = s.get("Package").unwrap_or_default().to_string();
            let arch = s.get("Architecture").unwrap_or_default().to_string();
            let list = lists.get(&format!("{pkg}:{arch}")).or_else(|| lists.get(&pkg));
            (s, pkg, arch, list)
        })
        .collect();

    // .desktop dos pacotes que têm algum (poucas centenas)
    let mut desktop: HashMap<&str, DesktopEntry> = HashMap::new();
    for (_, _, _, list) in &installed {
        for path in list.map(|l| l.desktop_files.as_slice()).unwrap_or_default() {
            if !desktop.contains_key(path.as_str())
                && let Some(e) = host.read_string(path).and_then(|t| parse_desktop_entry(&t, &opts.locale))
            {
                desktop.insert(path, e);
            }
        }
    }

    let items = installed
        .iter()
        .map(|(s, pkg, arch, list)| {
            let apps: Vec<(&str, &DesktopEntry)> = list
                .map(|l| l.desktop_files.as_slice())
                .unwrap_or_default()
                .iter()
                .filter_map(|p| desktop.get(p.as_str()).map(|e| (p.as_str(), e)))
                .filter(|(_, e)| e.visible && e.name.is_some())
                .collect();
            let primary = pick_primary(pkg, &apps).map(|(_, e)| e);
            let summary = synopsis(s.get("Description"));
            let opt = |k: &str| s.get(k).map(str::to_string);

            Item {
                id: format!("apt:{pkg}:{arch}"),
                source: Source::Apt,
                kind: if primary.is_some() { Kind::App } else { Kind::Package },
                name: primary.and_then(|e| e.name.clone()).unwrap_or_else(|| pkg.clone()),
                package: pkg.clone(),
                version: opt("Version"),
                arch: Some(arch.clone()).filter(|a| !a.is_empty()),
                size: s.get("Installed-Size").and_then(|v| v.trim().parse::<u64>().ok()).map(|kib| kib * 1024),
                installed_at: list.and_then(|l| l.mtime),
                section: opt("Section"),
                category: primary.and_then(|e| e.main_category.clone()),
                description: primary.and_then(|e| e.comment.clone()).or_else(|| summary.clone()),
                publisher: opt("Maintainer"),
                homepage: opt("Homepage"),
                manual: !auto.contains(&format!("{pkg}:{arch}")),
                scope: Scope::System,
                icon: primary.and_then(|e| e.icon.clone()),
                location: None,
                preinstalled: None,
                details: Details {
                    priority: opt("Priority"),
                    source_package: opt("Source"),
                    essential: s.get("Essential") == Some("yes"),
                    launchers: apps.iter().filter_map(|(_, e)| e.name.clone()).collect(),
                    summary,
                    ..Default::default()
                },
            }
        })
        .collect();

    DpkgLoaded { available: true, items, ownership }
}
