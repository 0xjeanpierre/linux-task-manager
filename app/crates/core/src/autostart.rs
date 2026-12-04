//! Programas que abrem junto com a sessão gráfica (XDG autostart):
//! `/etc/xdg/autostart` (do sistema) e `~/.config/autostart` (do usuário,
//! que sobrepõe o do sistema com o mesmo nome de arquivo).
//! <https://specifications.freedesktop.org/autostart-spec/latest/>

use std::collections::BTreeMap;

use crate::HostRoot;
use crate::keyfile::{KeyFile, localized, split_list};

pub const SYSTEM_DIR: &str = "/etc/xdg/autostart";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Nome do arquivo (ex.: `nm-applet.desktop`).
    pub id: String,
    pub name: String,
    pub comment: Option<String>,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub system_path: Option<String>,
    pub user_path: Option<String>,
    /// Abre na próxima sessão.
    pub enabled: bool,
    /// Vale para este ambiente gráfico (OnlyShowIn/NotShowIn).
    pub applies: bool,
}

impl Entry {
    /// Criado pelo usuário (não existe no sistema).
    pub fn user_only(&self) -> bool {
        self.system_path.is_none()
    }

    pub fn path(&self) -> Option<&str> {
        self.user_path.as_deref().or(self.system_path.as_deref())
    }
}

pub fn user_dir(home: &str) -> String {
    format!("{}/.config/autostart", home.trim_end_matches('/'))
}

fn bool_key(v: Option<&String>) -> Option<bool> {
    v.map(|s| s.trim().eq_ignore_ascii_case("true"))
}

/// `desktops`: valores de `XDG_CURRENT_DESKTOP` (ex.: `["X-Cinnamon"]`).
fn parse(id: &str, text: &str, locale: &str, desktops: &[String]) -> Option<Entry> {
    let kf = KeyFile::parse(text);
    let g = kf.group("Desktop Entry")?;
    let hidden = bool_key(g.get("Hidden")).unwrap_or(false);
    let gnome_enabled = bool_key(g.get("X-GNOME-Autostart-enabled")).unwrap_or(true);
    let mate_enabled = bool_key(g.get("X-MATE-Autostart-enabled")).unwrap_or(true);
    let only = g.get("OnlyShowIn").map(|v| split_list(v)).unwrap_or_default();
    let not = g.get("NotShowIn").map(|v| split_list(v)).unwrap_or_default();
    let applies = (only.is_empty() || only.iter().any(|d| desktops.contains(d))) && !not.iter().any(|d| desktops.contains(d));
    Some(Entry {
        id: id.to_string(),
        name: localized(g, "Name", locale).map(str::to_string).unwrap_or_else(|| id.trim_end_matches(".desktop").to_string()),
        comment: localized(g, "Comment", locale).map(str::to_string).filter(|c| !c.is_empty()),
        icon: g.get("Icon").cloned().filter(|i| !i.is_empty()),
        exec: g.get("Exec").cloned().filter(|e| !e.is_empty()),
        system_path: None,
        user_path: None,
        enabled: !hidden && gnome_enabled && mate_enabled,
        applies,
    })
}

pub fn list(host: &HostRoot, home: Option<&str>, locale: &str, desktops: &[String]) -> Vec<Entry> {
    let mut by_id: BTreeMap<String, Entry> = BTreeMap::new();
    let mut dirs = vec![(SYSTEM_DIR.to_string(), false)];
    if let Some(h) = home {
        dirs.push((user_dir(h), true));
    }
    for (dir, user) in dirs {
        for f in host.read_dir(&dir).into_iter().filter(|e| !e.is_dir && e.name.ends_with(".desktop")) {
            let path = format!("{dir}/{}", f.name);
            let Some(text) = host.read_string(&path) else { continue };
            let Some(mut e) = parse(&f.name, &text, locale, desktops) else { continue };
            let system_path = by_id.get(&f.name).and_then(|prev| prev.system_path.clone());
            if user {
                e.user_path = Some(path);
                e.system_path = system_path;
            } else {
                e.system_path = Some(path);
            }
            by_id.insert(f.name, e);
        }
    }
    by_id.into_values().collect()
}

/// Novo conteúdo do arquivo ao ativar/desativar: mantém tudo e só troca
/// `X-GNOME-Autostart-enabled` (e `Hidden`) no grupo [Desktop Entry].
pub fn with_enabled(text: &str, enabled: bool) -> String {
    let mut out = Vec::new();
    let mut in_entry = false;
    let mut wrote = false;
    let value = if enabled { "true" } else { "false" };
    let flush = |out: &mut Vec<String>, wrote: &mut bool| {
        if !*wrote {
            out.push(format!("X-GNOME-Autostart-enabled={value}"));
            *wrote = true;
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if in_entry {
                flush(&mut out, &mut wrote);
            }
            in_entry = t == "[Desktop Entry]";
            out.push(line.to_string());
            continue;
        }
        let key = t.split('=').next().unwrap_or_default().trim();
        if in_entry && (key == "X-GNOME-Autostart-enabled" || key == "Hidden" || key == "X-MATE-Autostart-enabled") {
            if key == "X-GNOME-Autostart-enabled" && !wrote {
                out.push(format!("X-GNOME-Autostart-enabled={value}"));
                wrote = true;
            }
            continue; // Hidden/X-MATE removidos: o valor fica num lugar só
        }
        out.push(line.to_string());
    }
    if in_entry {
        // remove linhas em branco finais antes de acrescentar
        while out.last().is_some_and(|l| l.trim().is_empty()) {
            out.pop();
        }
        flush(&mut out, &mut wrote);
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Liga ou desliga o item gravando o arquivo do usuário
/// (`~/.config/autostart/<id>`), a partir do arquivo em vigor. Atômico:
/// escreve num temporário e renomeia. Devolve o caminho gravado.
pub fn set_enabled(host: &HostRoot, home: &str, entry: &Entry, enabled: bool) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind};
    if entry.id.contains('/') || entry.id.starts_with('.') || !entry.id.ends_with(".desktop") {
        return Err(Error::new(ErrorKind::InvalidInput, t!("nome de arquivo inválido", "invalid file name")));
    }
    let src = entry.path().ok_or_else(|| Error::new(ErrorKind::NotFound, t!("item sem arquivo", "item without a file")))?;
    let text = host.read_string(src).ok_or_else(|| Error::new(ErrorKind::NotFound, tf!("não deu para ler {src}", "could not read {src}")))?;
    let dir = user_dir(home);
    let local_dir = host.local(&dir);
    std::fs::create_dir_all(&local_dir)?;
    let target = format!("{dir}/{}", entry.id);
    let tmp = local_dir.join(format!(".{}.tmp", entry.id));
    std::fs::write(&tmp, with_enabled(&text, enabled))?;
    std::fs::rename(&tmp, host.local(&target))?;
    Ok(target)
}

/// Itens da sessão que não devem ser desligados sem uma confirmação a mais.
pub fn is_critical(id: &str) -> bool {
    let stem = id.trim_end_matches(".desktop");
    ["cinnamon-settings-daemon-", "gnome-keyring-", "polkit-", "at-spi", "xapp-sn-watcher", "org.gnome.SettingsDaemon", "user-dirs"]
        .iter()
        .any(|p| stem.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> Vec<String> {
        vec!["X-Cinnamon".into()]
    }

    #[test]
    fn estados_e_ambiente() {
        let e = parse("a.desktop", "[Desktop Entry]\nName=A\nName[pt]=Á\nExec=a\n", "pt_BR.UTF-8", &desk()).unwrap();
        assert!(e.enabled && e.applies);
        assert_eq!(e.name, "Á");
        let off = parse("b.desktop", "[Desktop Entry]\nName=B\nX-GNOME-Autostart-enabled=false\n", "C", &desk()).unwrap();
        assert!(!off.enabled);
        let hidden = parse("c.desktop", "[Desktop Entry]\nName=C\nHidden=true\n", "C", &desk()).unwrap();
        assert!(!hidden.enabled);
        let gnome = parse("d.desktop", "[Desktop Entry]\nName=D\nOnlyShowIn=GNOME;Unity;\n", "C", &desk()).unwrap();
        assert!(!gnome.applies);
        let not = parse("e.desktop", "[Desktop Entry]\nName=E\nNotShowIn=X-Cinnamon;\n", "C", &desk()).unwrap();
        assert!(!not.applies);
        assert!(parse("x.desktop", "lixo", "C", &desk()).is_none());
    }

    #[test]
    fn usuario_sobrepoe_sistema() {
        let dir = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p.trim_start_matches('/'));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("/etc/xdg/autostart/nm-applet.desktop", "[Desktop Entry]\nName=Rede\nExec=nm-applet\n");
        w("/etc/xdg/autostart/blueman.desktop", "[Desktop Entry]\nName=Bluetooth\n");
        w("/home/ana/.config/autostart/nm-applet.desktop", "[Desktop Entry]\nName=Rede\nX-GNOME-Autostart-enabled=false\n");
        w("/home/ana/.config/autostart/meu.desktop", "[Desktop Entry]\nName=Meu script\nExec=/home/ana/x.sh\n");
        let list = list(&HostRoot::new(dir.path()), Some("/home/ana"), "C", &desk());
        assert_eq!(list.len(), 3);
        let nm = list.iter().find(|e| e.id == "nm-applet.desktop").unwrap();
        assert!(!nm.enabled);
        assert_eq!(nm.system_path.as_deref(), Some("/etc/xdg/autostart/nm-applet.desktop"));
        assert_eq!(nm.user_path.as_deref(), Some("/home/ana/.config/autostart/nm-applet.desktop"));
        let meu = list.iter().find(|e| e.id == "meu.desktop").unwrap();
        assert!(meu.user_only() && meu.enabled);
    }

    #[test]
    fn alterna_sem_perder_o_resto() {
        let text = "# comentário\n[Desktop Entry]\nName=A\nHidden=true\nExec=a\n\n[Desktop Action x]\nName=X\n";
        let on = with_enabled(text, true);
        assert!(on.contains("# comentário\n[Desktop Entry]\nName=A\nExec=a\n"));
        assert!(on.contains("X-GNOME-Autostart-enabled=true\n[Desktop Action x]\nName=X\n"));
        assert!(!on.contains("Hidden"));
        let off = with_enabled("[Desktop Entry]\nName=A\nX-GNOME-Autostart-enabled=true\nExec=a\n", false);
        assert_eq!(off, "[Desktop Entry]\nName=A\nX-GNOME-Autostart-enabled=false\nExec=a\n");
        let appended = with_enabled("[Desktop Entry]\nName=A\n\n", false);
        assert_eq!(appended, "[Desktop Entry]\nName=A\nX-GNOME-Autostart-enabled=false\n");
    }

    #[test]
    fn grava_override_do_usuario() {
        let dir = tempfile::tempdir().unwrap();
        let sys = dir.path().join("etc/xdg/autostart");
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::write(sys.join("nm-applet.desktop"), "[Desktop Entry]\nName=Rede\nExec=nm-applet\n").unwrap();
        let host = HostRoot::new(dir.path());
        let nm = list(&host, Some("/home/ana"), "C", &desk()).pop().unwrap();
        let path = set_enabled(&host, "/home/ana", &nm, false).unwrap();
        assert_eq!(path, "/home/ana/.config/autostart/nm-applet.desktop");
        let nm = list(&host, Some("/home/ana"), "C", &desk()).pop().unwrap();
        assert!(!nm.enabled && nm.system_path.is_some() && nm.user_path.is_some());
        // religar parte do arquivo do usuário, que agora está em vigor
        set_enabled(&host, "/home/ana", &nm, true).unwrap();
        assert!(list(&host, Some("/home/ana"), "C", &desk()).pop().unwrap().enabled);
        let mut bad = nm.clone();
        bad.id = "../x.desktop".into();
        assert!(set_enabled(&host, "/home/ana", &bad, true).is_err());
        assert_eq!(std::fs::read_dir(dir.path().join("home/ana/.config/autostart")).unwrap().count(), 1);
    }

    #[test]
    fn criticos() {
        assert!(is_critical("cinnamon-settings-daemon-power.desktop"));
        assert!(is_critical("polkit-gnome-authentication-agent-1.desktop"));
        assert!(is_critical("gnome-keyring-ssh.desktop"));
        assert!(!is_critical("dropbox.desktop"));
        assert!(!is_critical("mintwelcome.desktop"));
    }
}
