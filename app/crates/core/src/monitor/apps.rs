//! Agrupamento como no Gerenciador de Tarefas do Windows:
//!  - **Aplicativos:** processos com janela na barra de tarefas, com os
//!    processos filhos agrupados embaixo;
//!  - **Segundo plano:** os demais processos do usuário;
//!  - **Sistema:** processos de outros usuários (root, serviços).
//!
//! Threads do kernel ficam de fora.

use std::collections::{HashMap, HashSet};

/// Janela de nível superior.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub pid: u32,
    pub wm_class: Option<String>,
    pub wm_instance: Option<String>,
    pub title: Option<String>,
}

/// O mínimo de um processo que o agrupamento precisa.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub kernel_thread: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppGroup {
    /// Processo dono da janela.
    pub root_pid: i32,
    /// Todos os processos do app (inclui o `root_pid`), em ordem de PID.
    pub pids: Vec<i32>,
    pub wm_class: Option<String>,
    pub wm_instance: Option<String>,
    /// Títulos das janelas, na ordem do gerenciador de janelas.
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grouping {
    pub apps: Vec<AppGroup>,
    pub background: Vec<i32>,
    pub system: Vec<i32>,
}

impl Grouping {
    /// pid → índice do app, para a interface.
    pub fn app_of(&self) -> HashMap<i32, usize> {
        self.apps.iter().enumerate().flat_map(|(i, a)| a.pids.iter().map(move |p| (*p, i))).collect()
    }
}

pub fn group(nodes: &[Node], windows: &[Window], my_uid: u32) -> Grouping {
    let by_pid: HashMap<i32, &Node> = nodes.iter().map(|n| (n.pid, n)).collect();

    // Janelas por PID (só de processos que existem).
    let mut win_pids: Vec<i32> = Vec::new();
    let mut wins: HashMap<i32, Vec<&Window>> = HashMap::new();
    for w in windows {
        let Ok(pid) = i32::try_from(w.pid) else { continue };
        if pid <= 1 || !by_pid.get(&pid).is_some_and(|n| !n.kernel_thread) {
            continue;
        }
        wins.entry(pid).or_insert_with(|| {
            win_pids.push(pid);
            Vec::new()
        });
        wins.get_mut(&pid).expect("inserido acima").push(w);
    }
    let window_set: HashSet<i32> = win_pids.iter().copied().collect();

    // Ancestral com janela mais próximo (excluindo o próprio processo).
    let nearest_window_ancestor = |pid: i32| -> Option<i32> {
        let mut seen = 0;
        let mut cur = by_pid.get(&pid)?.ppid;
        while cur > 1 && seen < 512 {
            if window_set.contains(&cur) {
                return Some(cur);
            }
            cur = by_pid.get(&cur)?.ppid;
            seen += 1;
        }
        None
    };
    let class_of = |pid: i32| wins.get(&pid).and_then(|w| w.iter().find_map(|w| w.wm_class.clone()));

    // Um processo com janela vira app próprio, a não ser que o ancestral com
    // janela seja o mesmo app (mesma WM_CLASS): aí junta nele. Um editor
    // aberto pelo terminal continua sendo outro app.
    let mut root_of_window: HashMap<i32, i32> = HashMap::new();
    for &pid in &win_pids {
        let mut root = pid;
        while let Some(anc) = nearest_window_ancestor(root) {
            if class_of(anc).is_some() && class_of(anc) == class_of(pid) {
                root = anc;
            } else {
                break;
            }
        }
        root_of_window.insert(pid, root);
    }

    // App de cada processo: o ancestral (ou ele mesmo) com janela mais próximo.
    let mut memo: HashMap<i32, Option<i32>> = HashMap::new();
    let mut app_root = |pid: i32| -> Option<i32> {
        let mut chain = Vec::new();
        let mut cur = pid;
        let found = loop {
            if let Some(r) = memo.get(&cur) {
                break *r;
            }
            if let Some(r) = root_of_window.get(&cur) {
                break Some(*r);
            }
            chain.push(cur);
            match by_pid.get(&cur) {
                Some(n) if n.ppid > 1 && chain.len() < 512 => cur = n.ppid,
                _ => break None,
            }
        };
        for p in chain {
            memo.insert(p, found);
        }
        found
    };

    let mut apps: Vec<AppGroup> = Vec::new();
    let mut index: HashMap<i32, usize> = HashMap::new();
    for &pid in &win_pids {
        let root = root_of_window[&pid];
        let i = *index.entry(root).or_insert_with(|| {
            apps.push(AppGroup { root_pid: root, wm_class: class_of(root), ..Default::default() });
            apps.len() - 1
        });
        let app = &mut apps[i];
        for w in &wins[&pid] {
            if app.wm_class.is_none() {
                app.wm_class.clone_from(&w.wm_class);
            }
            if app.wm_instance.is_none() {
                app.wm_instance.clone_from(&w.wm_instance);
            }
            if let Some(t) = &w.title {
                app.titles.push(t.clone());
            }
        }
    }

    let mut out = Grouping::default();
    let mut sorted: Vec<&Node> = nodes.iter().filter(|n| !n.kernel_thread).collect();
    sorted.sort_by_key(|n| n.pid);
    for n in sorted {
        match app_root(n.pid).and_then(|r| index.get(&r)) {
            Some(&i) => apps[i].pids.push(n.pid),
            None if n.uid == my_uid => out.background.push(n.pid),
            None => out.system.push(n.pid),
        }
    }
    out.apps = apps;
    out
}

/// Sem X11: o app de um processo pelo cgroup `app-*.scope`/`app-*.service`
/// que o systemd cria para cada app aberto pelo ambiente gráfico
/// (`app-gnome-firefox-1234.scope` → `firefox`).
pub fn cgroup_app_id(cgroup: &str) -> Option<String> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let unit = path.rsplit('/').find(|c| c.starts_with("app-"))?;
    let mut name = unit.strip_prefix("app-")?;
    if let Some(n) = name.strip_suffix(".scope") {
        // app[-<lançador>]-<ID>-<ALEATÓRIO>.scope
        name = n.rsplit_once('-').map_or(n, |(a, _)| a);
    } else {
        // app[-<lançador>]-<ID>[@<ALEATÓRIO>].service
        let n = name.strip_suffix(".service")?;
        name = n.split_once('@').map_or(n, |(a, _)| a);
    }
    for launcher in ["gnome-", "flatpak-", "kde-", "cinnamon-", "xfce-", "mate-", "sway-", "niri-", "hyprland-"] {
        if let Some(rest) = name.strip_prefix(launcher) {
            name = rest;
            break;
        }
    }
    let id = name.replace("\\x2d", "-");
    (!id.is_empty()).then_some(id)
}

/// Janelas "virtuais" a partir dos cgroups: uma por app, no processo do app
/// cujo pai está fora do mesmo cgroup.
pub fn windows_from_cgroups(apps: &[(i32, i32, String)]) -> Vec<Window> {
    let of: HashMap<i32, &str> = apps.iter().map(|(pid, _, id)| (*pid, id.as_str())).collect();
    let mut seen = HashSet::new();
    apps.iter()
        .filter(|(_, ppid, id)| of.get(ppid) != Some(&id.as_str()))
        .filter(|(_, _, id)| seen.insert(id.clone()))
        .map(|(pid, _, id)| Window { pid: *pid as u32, wm_class: Some(id.clone()), wm_instance: None, title: None })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(pid: i32, ppid: i32, uid: u32) -> Node {
        Node { pid, ppid, uid, kernel_thread: false }
    }
    fn w(pid: u32, class: &str, title: &str) -> Window {
        Window { pid, wm_class: Some(class.into()), wm_instance: None, title: Some(title.into()) }
    }

    #[test]
    fn apps_filhos_segundo_plano_e_sistema() {
        let nodes = vec![
            n(1, 0, 0),
            Node { pid: 2, ppid: 0, uid: 0, kernel_thread: true },
            n(500, 1, 0),        // serviço do sistema
            n(900, 1, 1000),     // systemd --user
            n(1000, 900, 1000),  // terminal
            n(1001, 1000, 1000), // bash
            n(1002, 1001, 1000), // editor aberto pelo bash (outro app)
            n(1003, 1002, 1000), // filho do editor
            n(1100, 900, 1000),  // firefox
            n(1101, 1100, 1000), // aba
            n(1102, 1101, 1000), // janela de outro processo do firefox
            n(1200, 900, 1000),  // daemon do usuário
        ];
        let windows = vec![
            w(1000, "Gnome-terminal", "~"),
            w(1002, "Code", "main.rs"),
            w(1100, "firefox", "Página"),
            w(1102, "firefox", "Outra"),
            w(2, "x", "thread do kernel não conta"),
            w(4242, "x", "processo que já saiu"),
        ];
        let g = group(&nodes, &windows, 1000);
        assert_eq!(g.apps.len(), 3);
        let term = &g.apps[0];
        assert_eq!((term.root_pid, term.pids.clone()), (1000, vec![1000, 1001]));
        let code = &g.apps[1];
        assert_eq!((code.root_pid, code.pids.clone()), (1002, vec![1002, 1003]));
        let ff = &g.apps[2];
        assert_eq!(ff.pids, vec![1100, 1101, 1102]);
        assert_eq!(ff.titles, vec!["Página", "Outra"]);
        assert_eq!(g.background, vec![900, 1200]);
        assert_eq!(g.system, vec![1, 500]);
        assert_eq!(g.app_of()[&1101], 2);
    }

    #[test]
    fn ciclo_de_ppid_nao_trava() {
        let nodes = vec![n(10, 11, 1000), n(11, 10, 1000)];
        let g = group(&nodes, &[], 1000);
        assert_eq!(g.background, vec![10, 11]);
    }

    #[test]
    fn cgroup_para_app() {
        let cg = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-org.gnome.Nautilus-4567.scope\n";
        assert_eq!(cgroup_app_id(cg).as_deref(), Some("org.gnome.Nautilus"));
        assert_eq!(
            cgroup_app_id("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-org.x.Y@123.service").as_deref(),
            Some("org.x.Y")
        );
        assert_eq!(cgroup_app_id("0::/user.slice/user-1000.slice/session-c2.scope"), None);
        assert_eq!(cgroup_app_id("0::/app.slice/app-code\\x2dinsiders-99.scope").as_deref(), Some("code-insiders"));

        let wins = windows_from_cgroups(&[(10, 1, "a".into()), (11, 10, "a".into()), (20, 1, "b".into())]);
        assert_eq!(wins.iter().map(|w| w.pid).collect::<Vec<_>>(), vec![10, 20]);
    }
}
