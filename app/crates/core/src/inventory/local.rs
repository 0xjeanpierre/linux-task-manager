//! Programas que não vieram de gerenciador de pacotes: AppImages, tarballs
//! em /opt ou ~/.local, apps instalados por script. Detectados pelos
//! `.desktop` que não pertencem a nenhum pacote do dpkg.

use std::collections::HashMap;
use std::time::SystemTime;

use super::dpkg::{BIN_DIRS, Ownership};
use super::{Details, Item, Kind, Loaded, Options, Scope, Source};
use crate::HostRoot;
use crate::keyfile::{DesktopEntry, exec_program, parse_desktop_entry};

pub fn desktop_dirs(home: Option<&str>) -> Vec<String> {
    let mut dirs = vec!["/usr/share/applications".to_string(), "/usr/local/share/applications".to_string()];
    if let Some(home) = home {
        dirs.push(format!("{home}/.local/share/applications"));
    }
    dirs
}

fn walk(host: &HostRoot, dir: &str, depth: usize, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    for e in host.read_dir(dir) {
        let path = format!("{dir}/{}", e.name);
        if e.is_dir {
            walk(host, &path, depth + 1, out);
        } else if e.name.ends_with(".desktop") {
            out.push(path);
        }
    }
}

/// O atalho só chama um binário do apt ou o próprio Flatpak?
fn owned_by_package_manager(program: &str, ownership: &Ownership) -> bool {
    if !program.starts_with('/') {
        return BIN_DIRS.iter().any(|d| ownership.bins.contains(&format!("{d}{program}")));
    }
    if ownership.bins.contains(program) || program.contains("/flatpak/exports/bin/") {
        return true;
    }
    let opt_dir: String = program.split('/').take(3).collect::<Vec<_>>().join("/");
    program.starts_with("/opt/") && ownership.opt_dirs.contains(&opt_dir)
}

fn dirname(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
        None => ".".to_string(),
    }
}

pub fn load(host: &HostRoot, opts: &Options, ownership: &Ownership) -> Loaded {
    let mut files = Vec::new();
    for dir in desktop_dirs(opts.home.as_deref()) {
        walk(host, &dir, 0, &mut files);
    }
    files.retain(|f| !ownership.desktop_files.contains_key(f));

    // Vários .desktop para o mesmo executável (atalho do painel + menu):
    // fica o mais completo; empate, o primeiro.
    let mut order: Vec<String> = Vec::new();
    let mut by_program: HashMap<String, (String, DesktopEntry, Option<String>, Option<SystemTime>)> = HashMap::new();
    for file in files {
        let Some(entry) = host.read_string(&file).and_then(|t| parse_desktop_entry(&t, &opts.locale)) else {
            continue;
        };
        if !entry.visible || entry.name.is_none() {
            continue;
        }
        let program = exec_program(&entry);
        if program.as_deref().is_some_and(|p| owned_by_package_manager(p, ownership)) {
            continue;
        }
        let mtime = host.metadata(&file).and_then(|m| m.modified().ok());
        let key = program.clone().unwrap_or_else(|| file.clone());
        let replace = match by_program.get(&key) {
            Some((_, prev, _, _)) => entry.key_count > prev.key_count,
            None => {
                order.push(key.clone());
                true
            }
        };
        if replace {
            by_program.insert(key, (file, entry, program, mtime));
        }
    }

    let home_prefix = opts.home.as_ref().map(|h| format!("{h}/"));
    let items = order
        .into_iter()
        .filter_map(|k| by_program.remove(&k))
        .map(|(file, entry, program, mtime)| {
            let absolute = program.as_deref().filter(|p| p.starts_with('/'));
            let is_appimage = absolute.is_some_and(|p| p.to_ascii_lowercase().ends_with(".appimage"));
            let stem = file.rsplit('/').next().unwrap_or(&file).trim_end_matches(".desktop").to_string();
            Item {
                id: format!("local:{file}"),
                source: Source::Local,
                kind: Kind::App,
                name: entry.name.clone().unwrap_or_default(),
                package: stem,
                version: None,
                arch: None,
                size: None,
                installed_at: mtime,
                section: None,
                category: entry.main_category.clone(),
                description: entry.comment.clone().or_else(|| entry.generic_name.clone()),
                publisher: None,
                homepage: None,
                manual: true,
                scope: if home_prefix.as_ref().is_some_and(|h| file.starts_with(h)) { Scope::User } else { Scope::System },
                icon: entry.icon.clone(),
                location: absolute.map(dirname),
                preinstalled: None,
                details: Details {
                    desktop_file: Some(file),
                    executable: program.clone(),
                    format: Some(if is_appimage { "AppImage" } else { t!("Executável", "Executable") }.to_string()),
                    ..Default::default()
                },
            }
        })
        .collect();

    Loaded { available: true, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirname_basico() {
        assert_eq!(dirname("/opt/Telegram/Telegram"), "/opt/Telegram");
        assert_eq!(dirname("/x"), "/");
        assert_eq!(dirname("x"), ".");
    }

    #[test]
    fn dono_por_bin_opt_ou_flatpak() {
        let mut own = Ownership::default();
        own.bins.insert("/usr/bin/hello".into());
        own.opt_dirs.insert("/opt/google".into());
        assert!(owned_by_package_manager("hello", &own));
        assert!(owned_by_package_manager("/usr/bin/hello", &own));
        assert!(owned_by_package_manager("/opt/google/chrome/chrome", &own));
        assert!(owned_by_package_manager("/var/lib/flatpak/exports/bin/org.x.Y", &own));
        assert!(!owned_by_package_manager("/opt/Telegram/Telegram", &own));
        assert!(!owned_by_package_manager("tool", &own));
    }
}
