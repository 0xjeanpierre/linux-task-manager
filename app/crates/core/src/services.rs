//! Serviços do systemd: junção das listas do D-Bus (units carregadas +
//! arquivos de unit), rótulos em português e regras de proteção. A conversa
//! com o D-Bus fica na interface.

use std::collections::HashMap;

use crate::keyfile::KeyFile;

/// Linha de `ListUnitsByPatterns` (só os campos usados).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub description: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Service {
    /// Nome completo (`cups.service`).
    pub name: String,
    pub description: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    /// UnitFileState (`enabled`, `disabled`, `static`, `masked`…).
    pub file_state: Option<String>,
    /// Arquivo da unit.
    pub path: Option<String>,
}

impl Service {
    pub fn short_name(&self) -> &str {
        self.name.strip_suffix(".service").unwrap_or(&self.name)
    }
    /// Em execução (ou entrando/saindo de execução): dá para parar.
    pub fn is_active(&self) -> bool {
        matches!(self.active_state.as_str(), "active" | "activating" | "reloading" | "deactivating")
    }
    pub fn is_masked(&self) -> bool {
        self.load_state == "masked" || self.file_state.as_deref().is_some_and(|s| s.starts_with("masked"))
    }
    /// Só `enabled`/`disabled` mudam com Enable/DisableUnitFiles; `static`
    /// e companhia não têm seção [Install].
    pub fn can_enable(&self) -> bool {
        self.file_state.as_deref() == Some("disabled")
    }
    pub fn can_disable(&self) -> bool {
        self.file_state.as_deref() == Some("enabled")
    }
}

/// `Description=` do grupo [Unit] de um arquivo de unit.
pub fn unit_description(text: &str) -> Option<String> {
    KeyFile::parse(text).group("Unit")?.get("Description").map(|d| d.trim().to_string()).filter(|d| !d.is_empty())
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `foo@bar.service` → `foo@.service`.
fn template_of(name: &str) -> Option<String> {
    let (prefix, rest) = name.split_once('@')?;
    let suffix = rest.rsplit_once('.').map(|(_, s)| s)?;
    Some(format!("{prefix}@.{suffix}"))
}

/// Junta as units carregadas com os arquivos de unit:
///  - aliases e templates (`foo@.service`) não viram linhas;
///  - instâncias (`getty@tty1`) herdam o estado do template;
///  - units referenciadas mas sem arquivo (`not-found`) só aparecem se
///    estiverem ativas;
///  - arquivos não carregados aparecem parados, com a descrição lida do
///    arquivo por `describe` (que a interface pode guardar em cache).
pub fn merge(units: Vec<Unit>, files: Vec<(String, String)>, mut describe: impl FnMut(&str) -> Option<String>) -> Vec<Service> {
    let mut by_file: HashMap<String, (String, String)> = HashMap::new();
    for (path, state) in files {
        by_file.entry(file_name(&path).to_string()).or_insert((path, state));
    }
    let mut out: Vec<Service> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for u in units {
        if u.load_state == "not-found" && u.active_state == "inactive" {
            continue;
        }
        let file = by_file.get(&u.name).or_else(|| template_of(&u.name).and_then(|t| by_file.get(&t)));
        seen.insert(u.name.clone());
        out.push(Service {
            file_state: file.map(|(_, s)| s.clone()),
            path: file.map(|(p, _)| p.clone()).filter(|_| by_file.contains_key(&u.name)),
            description: u.description,
            load_state: u.load_state,
            active_state: u.active_state,
            sub_state: u.sub_state,
            name: u.name,
        });
    }
    for (name, (path, state)) in by_file {
        if seen.contains(&name) || state == "alias" || name.contains("@.") {
            continue;
        }
        out.push(Service {
            description: describe(&path).unwrap_or_default(),
            load_state: if state.starts_with("masked") { "masked" } else { "not-loaded" }.into(),
            active_state: "inactive".into(),
            sub_state: "dead".into(),
            file_state: Some(state),
            path: Some(path),
            name,
        });
    }
    out.sort_by_cached_key(|s| s.name.to_lowercase());
    out
}

/// Caminho do objeto D-Bus de uma unit (`bus_label_escape` do systemd):
/// tudo o que não é letra/dígito ASCII vira `_xx`.
pub fn object_path(unit: &str) -> String {
    let mut out = String::from("/org/freedesktop/systemd1/unit/");
    if unit.is_empty() {
        out.push('_');
    }
    for (i, b) in unit.bytes().enumerate() {
        if b.is_ascii_alphabetic() || (b.is_ascii_digit() && i > 0) {
            out.push(b as char);
        } else {
            out.push_str(&format!("_{b:02x}"));
        }
    }
    out
}

/// Serviços cuja parada derruba a sessão, a rede ou o próprio sistema.
pub fn is_critical(unit: &str) -> bool {
    let name = unit.trim_end_matches(".service");
    const EXACT: [&str; 18] = [
        "dbus",
        "dbus-broker",
        "polkit",
        "display-manager",
        "lightdm",
        "gdm",
        "gdm3",
        "sddm",
        "NetworkManager",
        "wpa_supplicant",
        "udisks2",
        "accounts-daemon",
        "upower",
        "rtkit-daemon",
        "pipewire",
        "wireplumber",
        "pulseaudio",
        "ssh",
    ];
    EXACT.contains(&name)
        || name.starts_with("systemd-")
        || name.starts_with("user@")
        || name.starts_with("getty@")
        || name.starts_with("dbus-")
        || name.starts_with("xdg-desktop-portal")
}

/// Estado de inicialização (UnitFileState) em português, como no Windows.
pub fn startup_label(state: &str) -> &'static str {
    match state {
        "enabled" | "enabled-runtime" => t!("Automática", "Automatic"),
        "disabled" => "Manual",
        "static" | "indirect" | "generated" | "transient" | "alias" => t!("Por dependência", "By dependency"),
        "masked" | "masked-runtime" => t!("Bloqueado", "Blocked"),
        "linked" | "linked-runtime" => t!("Vinculado", "Linked"),
        _ => "—",
    }
}

/// ActiveState/SubState em português.
pub fn state_label(active: &str, sub: &str) -> String {
    let base = match active {
        "active" => match sub {
            "running" => t!("Em execução", "Running"),
            "exited" => t!("Concluído", "Finished"),
            "waiting" => t!("Aguardando", "Waiting"),
            _ => t!("Ativo", "Active"),
        },
        "inactive" => t!("Parado", "Stopped"),
        "failed" => t!("Falhou", "Failed"),
        "activating" => t!("Iniciando…", "Starting…"),
        "deactivating" => t!("Parando…", "Stopping…"),
        "reloading" => t!("Recarregando…", "Reloading…"),
        _ => "—",
    };
    base.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotulos_e_protecao() {
        assert!(is_critical("dbus.service"));
        assert!(is_critical("systemd-logind.service"));
        assert!(is_critical("user@1000.service"));
        assert!(!is_critical("cups.service"));
        assert!(!is_critical("docker.service"));
        assert_eq!(startup_label("enabled"), "Automática");
        assert_eq!(startup_label("masked"), "Bloqueado");
        assert_eq!(state_label("active", "running"), "Em execução");
        assert_eq!(state_label("failed", "failed"), "Falhou");
    }

    fn unit(name: &str, load: &str, active: &str) -> Unit {
        Unit {
            name: name.into(),
            description: format!("D {name}"),
            load_state: load.into(),
            active_state: active.into(),
            sub_state: "x".into(),
        }
    }

    #[test]
    fn juncao_de_units_e_arquivos() {
        let units = vec![
            unit("cups.service", "loaded", "active"),
            unit("getty@tty1.service", "loaded", "active"),
            unit("gone.service", "not-found", "inactive"),
            unit("ghost.service", "not-found", "active"),
        ];
        let files = vec![
            ("/usr/lib/systemd/system/cups.service".to_string(), "enabled".to_string()),
            ("/usr/lib/systemd/system/getty@.service".to_string(), "enabled".to_string()),
            ("/usr/lib/systemd/system/dbus-org.x.service".to_string(), "alias".to_string()),
            ("/usr/lib/systemd/system/idle.service".to_string(), "disabled".to_string()),
            ("/etc/systemd/system/blocked.service".to_string(), "masked".to_string()),
        ];
        let mut reads = 0;
        let s = merge(units, files, |p| {
            reads += 1;
            p.ends_with("idle.service").then(|| "Idle".to_string())
        });
        let names: Vec<&str> = s.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["blocked.service", "cups.service", "getty@tty1.service", "ghost.service", "idle.service"]);
        assert_eq!(reads, 2);
        let getty = &s[2];
        assert_eq!(getty.file_state.as_deref(), Some("enabled"));
        assert_eq!(getty.path, None);
        let idle = &s[4];
        assert_eq!((idle.description.as_str(), idle.active_state.as_str()), ("Idle", "inactive"));
        assert!(idle.can_enable() && !idle.can_disable() && !idle.is_active());
        assert!(s[0].is_masked());
        assert!(s[1].can_disable() && s[1].is_active());
        assert_eq!(s[1].short_name(), "cups");
    }

    #[test]
    fn descricao_e_caminho_dbus() {
        assert_eq!(unit_description("[Unit]\nDescription=CUPS Scheduler\n[Service]\nExecStart=x\n").as_deref(), Some("CUPS Scheduler"));
        assert_eq!(unit_description("[Service]\nDescription=x\n"), None);
        assert_eq!(object_path("cups-browsed.service"), "/org/freedesktop/systemd1/unit/cups_2dbrowsed_2eservice");
        assert_eq!(object_path("modprobe@dm_mod.service"), "/org/freedesktop/systemd1/unit/modprobe_40dm_5fmod_2eservice");
        assert_eq!(object_path("1x"), "/org/freedesktop/systemd1/unit/_31x");
    }
}
