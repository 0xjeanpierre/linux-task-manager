//! Nome e ícone de apps a partir dos `.desktop` instalados: liga a janela
//! (`WM_CLASS`) ou o executável de um processo ao app do menu.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::gio;
use gtk::prelude::*;

#[derive(Clone)]
pub struct AppInfo {
    pub name: String,
    pub icon: Option<gio::Icon>,
}

/// Executáveis que só lançam outro programa: não identificam o app.
const WRAPPERS: [&str; 12] = ["flatpak", "env", "sh", "bash", "python3", "python", "java", "wine", "gjs", "snap", "electron", "pkexec"];

#[derive(Default)]
pub struct AppIndex {
    apps: Vec<AppInfo>,
    by_class: HashMap<String, usize>,
    by_exec: HashMap<String, usize>,
    cache: RefCell<HashMap<String, Option<usize>>>,
}

fn base(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_lowercase()
}

impl AppIndex {
    pub fn load() -> Self {
        let mut idx = Self::default();
        let mut infos: Vec<gio_unix::DesktopAppInfo> =
            gio::AppInfo::all().into_iter().filter_map(|i| i.downcast::<gio_unix::DesktopAppInfo>().ok()).collect();
        // os visíveis no menu primeiro: ganham as chaves repetidas
        infos.sort_by_key(|i| !i.should_show());
        for info in infos {
            let i = idx.apps.len();
            idx.apps.push(AppInfo { name: info.name().to_string(), icon: info.icon() });
            let mut class_keys = Vec::new();
            if let Some(c) = info.startup_wm_class() {
                class_keys.push(c.to_lowercase());
            }
            if let Some(id) = info.id() {
                let stem = id.trim_end_matches(".desktop").to_lowercase();
                if let Some(last) = stem.rsplit('.').next().filter(|l| *l != stem) {
                    class_keys.push(last.to_string());
                }
                class_keys.push(stem);
            }
            for k in class_keys {
                idx.by_class.entry(k).or_insert(i);
            }
            let exe = info.executable().map(|p| base(&p.to_string_lossy())).unwrap_or_default();
            if !exe.is_empty() && !WRAPPERS.contains(&exe.as_str()) {
                idx.by_exec.entry(exe).or_insert(i);
            }
        }
        idx
    }

    fn cached(&self, key: String, f: impl FnOnce() -> Option<usize>) -> Option<&AppInfo> {
        let hit = *self.cache.borrow_mut().entry(key).or_insert_with(f);
        hit.map(|i| &self.apps[i])
    }

    /// App de uma janela: StartupWMClass/ID do .desktop pela classe, depois
    /// pelo executável.
    pub fn for_window(&self, class: Option<&str>, instance: Option<&str>, exe: Option<&str>, name: &str) -> Option<&AppInfo> {
        let key = format!("w:{class:?}:{instance:?}:{exe:?}:{name}");
        self.cached(key, || {
            let lc = |s: Option<&str>| s.map(str::to_lowercase);
            [lc(class), lc(instance)].into_iter().flatten().find_map(|k| self.by_class.get(&k).copied()).or_else(|| {
                [exe.map(base), lc(instance), Some(name.to_lowercase())].into_iter().flatten().find_map(|k| self.by_exec.get(&k).copied())
            })
        })
    }

    /// App de um processo qualquer, só pelo executável.
    pub fn for_process(&self, exe: Option<&str>, name: &str) -> Option<&AppInfo> {
        let key = format!("p:{exe:?}:{name}");
        self.cached(key, || [exe.map(base), Some(name.to_lowercase())].into_iter().flatten().find_map(|k| self.by_exec.get(&k).copied()))
    }
}
