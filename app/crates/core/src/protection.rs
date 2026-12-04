//! Regras de segurança para remover programas ("nunca remover algo do
//! sistema").
//!
//! Nomes vêm de arquivos do host e podem acabar num comando de shell (botão
//! "copiar comando") ou numa transação do PackageKit: só passa o que tem a
//! sintaxe válida de cada gerenciador.

use std::collections::HashMap;

use crate::inventory::{Item, Kind, Scope, Source};

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Debian Policy 5.6.1: minúsculas, dígitos, `+ - .`; começa com alfanumérico; 2+ caracteres.
pub fn valid_apt_name(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() >= 2
        && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
}

pub fn valid_apt_arch(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// ID reverse-DNS do Flatpak (`org.example.App`).
pub fn valid_flatpak_id(s: &str) -> bool {
    let mut parts = s.split('.');
    let first_ok = parts.next().is_some_and(|p| {
        let mut chars = p.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| word_char(c) || c == '-')
    });
    let rest: Vec<&str> = parts.collect();
    first_ok && !rest.is_empty() && rest.iter().all(|p| !p.is_empty() && p.chars().all(|c| word_char(c) || c == '-'))
}

pub fn valid_flatpak_branch(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(word_char) && chars.all(|c| word_char(c) || matches!(c, '.' | '-'))
}

/// Arquitetura principal do dpkg: a mais comum entre os pacotes (sem "all").
pub fn native_arch(items: &[Item]) -> Option<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for i in items.iter().filter(|i| i.source == Source::Apt) {
        if let Some(a) = i.arch.as_deref().filter(|a| *a != "all") {
            *count.entry(a).or_default() += 1;
        }
    }
    count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0))).map(|(a, _)| a.to_string())
}

/// "pacote", ou "pacote:arch" para arquitetura estrangeira; `None` se inválido.
pub fn apt_target(item: &Item, native: Option<&str>) -> Option<String> {
    if !valid_apt_name(&item.package) {
        return None;
    }
    match item.arch.as_deref() {
        None | Some("all") => Some(item.package.clone()),
        Some(a) if native.is_none_or(|n| n == a) => Some(item.package.clone()),
        Some(a) if valid_apt_arch(a) => Some(format!("{}:{a}", item.package)),
        Some(_) => None,
    }
}

/// "org.example.App" para apps, "org.example.Platform//24.08" para runtimes.
pub fn flatpak_ref(item: &Item) -> Option<String> {
    if !valid_flatpak_id(&item.package) {
        return None;
    }
    if item.kind != Kind::Runtime {
        return Some(item.package.clone());
    }
    let branch = item.details.branch.as_deref().filter(|b| valid_flatpak_branch(b))?;
    Some(format!("{}//{branch}", item.package))
}

/// Pacote essencial ou de prioridade required/important (base do sistema).
pub fn is_core(item: &Item) -> bool {
    item.details.essential || matches!(item.details.priority.as_deref(), Some("required" | "important"))
}

/// Não entra numa remoção sem pedido explícito.
pub fn is_protected(item: &Item) -> bool {
    item.preinstalled == Some(true) || is_core(item)
}

#[derive(Debug, Default)]
pub struct RemovalPlan<'a> {
    /// Item e o nome usado no apt/PackageKit.
    pub apt: Vec<(&'a Item, String)>,
    /// Item e a ref do Flatpak (o escopo está no item).
    pub flatpak: Vec<(&'a Item, String)>,
    /// Sem gerenciador de pacotes: lixeira ou à mão.
    pub local: Vec<&'a Item>,
    /// Nome fora do padrão: fica fora.
    pub invalid: Vec<&'a Item>,
    /// Do sistema, deixados de fora (include_system = false).
    pub protected: Vec<&'a Item>,
    /// Pacotes básicos incluídos mesmo assim.
    pub core: Vec<&'a Item>,
    /// Itens do sistema incluídos mesmo assim.
    pub preinstalled: Vec<&'a Item>,
}

impl RemovalPlan<'_> {
    pub fn is_empty(&self) -> bool {
        self.apt.is_empty() && self.flatpak.is_empty() && self.local.is_empty()
    }

    /// Comandos equivalentes, para copiar e rodar no terminal.
    pub fn shell_commands(&self, purge: bool) -> Vec<String> {
        let mut lines = Vec::new();
        let sorted = |v: Vec<&String>| {
            let mut v: Vec<&str> = v.into_iter().map(String::as_str).collect();
            v.sort_unstable();
            v.dedup();
            v.join(" ")
        };
        if !self.apt.is_empty() {
            let verb = if purge { "purge" } else { "remove" };
            lines.push(format!("sudo apt {verb} {}", sorted(self.apt.iter().map(|(_, t)| t).collect())));
        }
        for (scope, flag) in [(Scope::System, ""), (Scope::User, " --user")] {
            let refs: Vec<&String> = self.flatpak.iter().filter(|(i, _)| i.scope == scope).map(|(_, r)| r).collect();
            if !refs.is_empty() {
                lines.push(format!("flatpak uninstall{flag} {}", sorted(refs)));
            }
        }
        lines
    }
}

pub fn removal_plan<'a>(items: &[&'a Item], native: Option<&str>, include_system: bool) -> RemovalPlan<'a> {
    let mut plan = RemovalPlan::default();
    for &item in items {
        if !include_system && is_protected(item) {
            plan.protected.push(item);
            continue;
        }
        if item.preinstalled == Some(true) {
            plan.preinstalled.push(item);
        }
        match item.source {
            Source::Apt => match apt_target(item, native) {
                Some(t) => {
                    if is_core(item) {
                        plan.core.push(item);
                    }
                    plan.apt.push((item, t));
                }
                None => plan.invalid.push(item),
            },
            Source::Flatpak => match flatpak_ref(item) {
                Some(r) => plan.flatpak.push((item, r)),
                None => plan.invalid.push(item),
            },
            Source::Local => plan.local.push(item),
        }
    }
    plan
}

/// Pasta própria de um programa instalado à mão, a partir do executável:
/// o filho direto de uma pasta "contêiner" (`/opt`, `~/.local/share`,
/// `~/.local`, `~/Applications`…). Pastas compartilhadas (`bin`, `share`,
/// `lib`…) nunca são devolvidas.
pub fn app_folder(executable: &str, home: Option<&str>) -> Option<String> {
    const SHARED: [&str; 12] =
        ["bin", "sbin", "share", "lib", "lib32", "lib64", "libexec", "include", "state", "etc", "src", "applications"];
    if !executable.starts_with('/') || executable.contains("/../") || executable.ends_with("/..") {
        return None;
    }
    let mut containers = vec!["/opt".to_string()];
    if let Some(h) = home.filter(|h| h.starts_with('/') && h.len() > 1) {
        let h = h.trim_end_matches('/');
        for c in [".local/share", ".local/opt", ".local", "Applications", "Aplicativos", "apps", "opt", "programs"] {
            containers.push(format!("{h}/{c}"));
        }
    }
    // o contêiner mais específico primeiro (~/.local/share antes de ~/.local)
    containers.sort_by_key(|c| std::cmp::Reverse(c.len()));
    for c in containers {
        let Some(rest) = executable.strip_prefix(&format!("{c}/")) else { continue };
        let mut parts = rest.split('/');
        let (Some(child), Some(_)) = (parts.next(), parts.next()) else { return None }; // executável solto no contêiner
        if child.is_empty() || child.starts_with('.') || SHARED.contains(&child) {
            return None;
        }
        return Some(format!("{c}/{child}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasta_do_programa() {
        let h = Some("/home/ana");
        assert_eq!(
            app_folder("/home/ana/.local/share/antigravity-ide/bin/antigravity-ide", h).as_deref(),
            Some("/home/ana/.local/share/antigravity-ide")
        );
        assert_eq!(app_folder("/home/ana/.local/zed.app/bin/zed", h).as_deref(), Some("/home/ana/.local/zed.app"));
        assert_eq!(app_folder("/opt/Telegram/Telegram", h).as_deref(), Some("/opt/Telegram"));
        assert_eq!(app_folder("/home/ana/Applications/x/y.AppImage", h).as_deref(), Some("/home/ana/Applications/x"));
        // pastas compartilhadas e executáveis soltos: nada
        assert_eq!(app_folder("/home/ana/.local/bin/tool", h), None);
        assert_eq!(app_folder("/home/ana/.local/share/applications/x", h), None);
        assert_eq!(app_folder("/home/ana/Applications/y.AppImage", h), None);
        assert_eq!(app_folder("/usr/bin/vlc", h), None);
        assert_eq!(app_folder("/home/ana/.local/share/../../x/bin/y", h), None);
        assert_eq!(app_folder("/opt/../etc/x", h), None);
        assert_eq!(app_folder("relativo/bin/x", h), None);
        assert_eq!(app_folder("/home/ana/x/bin/y", Some("/")), None);
    }
    use crate::inventory::Details;

    fn apt(pkg: &str) -> Item {
        Item {
            id: format!("apt:{pkg}"),
            source: Source::Apt,
            kind: Kind::Package,
            name: pkg.into(),
            package: pkg.into(),
            version: None,
            arch: Some("amd64".into()),
            size: None,
            installed_at: None,
            section: None,
            category: None,
            description: None,
            publisher: None,
            homepage: None,
            manual: true,
            scope: Scope::System,
            icon: None,
            location: None,
            preinstalled: Some(false),
            details: Details::default(),
        }
    }

    fn flat(id: &str, scope: Scope) -> Item {
        Item {
            source: Source::Flatpak,
            kind: Kind::App,
            scope,
            arch: Some("x86_64".into()),
            details: Details { branch: Some("stable".into()), ..Default::default() },
            ..apt(id)
        }
    }

    #[test]
    fn nomes_validos_e_maliciosos() {
        for ok in ["vlc", "g++-13", "fonts-lato", "libc6"] {
            assert!(valid_apt_name(ok), "{ok}");
        }
        for bad in ["vlc; rm -rf /", "$(reboot)", "Vlc", "-y", "a", "vlc && x", "vlc\nrm", "`id`", ""] {
            assert!(!valid_apt_name(bad), "{bad}");
        }
        assert!(valid_flatpak_id("org.example.App"));
        assert!(valid_flatpak_id("org.freedesktop.Platform.GL.default"));
        for bad in ["noDots", "org.x.App;id", ".org.x", "org..x", "1org.x"] {
            assert!(!valid_flatpak_id(bad), "{bad}");
        }
        assert!(valid_flatpak_branch("24.08"));
        assert!(!valid_flatpak_branch("1 && id"));
    }

    #[test]
    fn alvo_apt_qualifica_so_arquitetura_estrangeira() {
        let mut lib = apt("libc6");
        assert_eq!(apt_target(&lib, Some("amd64")).as_deref(), Some("libc6"));
        lib.arch = Some("i386".into());
        assert_eq!(apt_target(&lib, Some("amd64")).as_deref(), Some("libc6:i386"));
        assert_eq!(apt_target(&lib, None).as_deref(), Some("libc6"), "sem arquitetura nativa conhecida: só o nome");
        lib.arch = Some("all".into());
        assert_eq!(apt_target(&lib, Some("amd64")).as_deref(), Some("libc6"));
        lib.arch = Some("amd64;id".into());
        assert_eq!(apt_target(&lib, Some("i386")), None);
    }

    #[test]
    fn arquitetura_nativa_e_a_mais_comum() {
        let mut i386 = apt("x");
        i386.arch = Some("i386".into());
        let mut all = apt("y");
        all.arch = Some("all".into());
        assert_eq!(native_arch(&[apt("a"), apt("b"), i386, all]).as_deref(), Some("amd64"));
        assert_eq!(native_arch(&[]), None);
    }

    #[test]
    fn ref_flatpak_de_app_e_runtime() {
        assert_eq!(flatpak_ref(&flat("org.example.App", Scope::System)).as_deref(), Some("org.example.App"));
        let mut rt = flat("org.gnome.Platform", Scope::System);
        rt.kind = Kind::Runtime;
        rt.details.branch = Some("46".into());
        assert_eq!(flatpak_ref(&rt).as_deref(), Some("org.gnome.Platform//46"));
        rt.details.branch = Some("1 && id".into());
        assert_eq!(flatpak_ref(&rt), None);
    }

    #[test]
    fn plano_agrupa_e_gera_comandos_ordenados() {
        let (vlc, code) = (apt("vlc"), apt("code"));
        let (b, a) = (flat("org.b.App", Scope::System), flat("org.a.App", Scope::User));
        let mut local = apt("telegram");
        local.source = Source::Local;
        let items = [&vlc, &code, &b, &a, &local];
        let plan = removal_plan(&items, Some("amd64"), false);
        assert_eq!(
            plan.shell_commands(false),
            ["sudo apt remove code vlc", "flatpak uninstall org.b.App", "flatpak uninstall --user org.a.App"]
        );
        assert_eq!(plan.shell_commands(true)[0], "sudo apt purge code vlc");
        assert_eq!(plan.local.len(), 1);
    }

    #[test]
    fn itens_do_sistema_ficam_fora_salvo_pedido_explicito() {
        let vlc = apt("vlc");
        let mut nemo = apt("nemo");
        nemo.preinstalled = Some(true);
        let mut bash = apt("bash");
        bash.details.essential = true;
        let mut sudo = apt("sudo");
        sudo.details.priority = Some("important".into());
        let items = [&vlc, &nemo, &bash, &sudo];

        let safe = removal_plan(&items, Some("amd64"), false);
        assert_eq!(safe.shell_commands(false), ["sudo apt remove vlc"]);
        assert_eq!(safe.protected.iter().map(|i| i.package.as_str()).collect::<Vec<_>>(), ["nemo", "bash", "sudo"]);

        let all = removal_plan(&items, Some("amd64"), true);
        assert_eq!(all.shell_commands(false), ["sudo apt remove bash nemo sudo vlc"]);
        assert_eq!(all.core.len(), 2);
        assert_eq!(all.preinstalled.len(), 1);
    }

    #[test]
    fn nome_invalido_nao_entra() {
        let (vlc, bad) = (apt("vlc"), apt("x;id"));
        let plan = removal_plan(&[&vlc, &bad], Some("amd64"), false);
        assert_eq!(plan.shell_commands(false), ["sudo apt remove vlc"]);
        assert_eq!(plan.invalid.len(), 1);
    }
}
