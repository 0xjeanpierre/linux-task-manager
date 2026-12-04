mod common;

use std::time::{Duration, SystemTime};

use common::{HOME, create, installed_at};
use cp_core::inventory::{self, Inventory, Item, Kind, Options, Scope, Source, SourceStats};

fn opts() -> Options {
    Options { locale: "pt_BR.UTF-8".into(), home: Some(HOME.into()) }
}

fn by_id<'a>(inv: &'a Inventory, id: &str) -> &'a Item {
    inv.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("item {id} não encontrado"))
}

#[test]
fn fontes_e_contagens() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    assert_eq!(inv.apt, SourceStats { available: true, total: 2, apps: 1 });
    assert_eq!(inv.flatpak, SourceStats { available: true, total: 2, apps: 1 });
    assert_eq!(inv.local.total, 3);
    assert_eq!(inv.items.len(), 7);
}

#[test]
fn apt_com_desktop_vira_aplicativo_localizado() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    let hello = by_id(&inv, "apt:hello:amd64");
    assert_eq!(hello.kind, Kind::App);
    assert_eq!(hello.name, "Olá");
    assert_eq!(hello.description.as_deref(), Some("Diz olá"));
    assert_eq!(hello.size, Some(100 * 1024));
    assert_eq!(hello.category.as_deref(), Some("Utility"));
    assert!(hello.manual);
    assert_eq!(hello.icon.as_deref(), Some("hello"));
    assert_eq!(hello.details.summary.as_deref(), Some("example package based on GNU hello"));
    assert!(hello.installed_at.is_some());
}

#[test]
fn multiarch_list_e_automatico() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    let lib = by_id(&inv, "apt:libfoo1:amd64");
    assert_eq!(lib.kind, Kind::Package);
    assert!(!lib.manual);
    assert!(lib.installed_at.is_some(), "usou libfoo1:amd64.list");
    assert!(!inv.items.iter().any(|i| i.package == "removed-pkg"), "só config-files não aparece");
}

#[test]
fn flatpak_app_com_metainfo_e_runtime() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    let app = by_id(&inv, "flatpak:system:app/org.example.App/x86_64/stable");
    assert_eq!(app.name, "Example App");
    assert_eq!(app.version.as_deref(), Some("2.1.0"));
    assert_eq!(app.publisher.as_deref(), Some("Example Devs"));
    assert_eq!(app.description.as_deref(), Some("Does things & stuff"));
    assert_eq!(app.category.as_deref(), Some("Office"));
    assert_eq!(app.details.runtime.as_deref(), Some("org.example.Platform/x86_64/24.08"));
    assert_eq!(app.details.release_date.as_deref(), Some("2026-10-01"));

    let rt = by_id(&inv, "flatpak:system:runtime/org.example.Platform/x86_64/24.08");
    assert_eq!(rt.kind, Kind::Runtime);
    assert_eq!(rt.version.as_deref(), Some("24.08"));
    assert!(!rt.manual);
}

#[test]
fn programas_locais_appimage_opt_wine() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    let local: Vec<&Item> = inv.items.iter().filter(|i| i.source == Source::Local).collect();
    let mut names: Vec<&str> = local.iter().map(|i| i.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Notepad++", "Orphan", "Tool"]);

    let tool = local.iter().find(|i| i.name == "Tool").unwrap();
    assert_eq!(tool.details.format.as_deref(), Some("AppImage"));
    assert_eq!(tool.location.as_deref(), Some("/home/tester/Apps"));
    assert_eq!(tool.scope, Scope::User);
    assert!(tool.details.desktop_file.as_deref().unwrap().ends_with("/tool.desktop"), "dedup manteve a entrada mais completa");

    let orphan = local.iter().find(|i| i.name == "Orphan").unwrap();
    assert_eq!(orphan.scope, Scope::System);
    // "Extra" usa /opt/hello-extra (do pacote hello); "Hello launcher" chama /usr/bin/hello
    assert!(!local.iter().any(|i| ["Extra", "Hello launcher", "Hidden"].contains(&i.name.as_str())));
}

#[test]
fn dono_dos_arquivos_de_autostart() {
    let fake = create();
    let inv = inventory::load(&fake.host(), &opts());
    assert_eq!(inv.ownership.autostart_owner("/etc/xdg/autostart/hello-tray.desktop"), Some("hello"));
    assert_eq!(inv.ownership.autostart_owner("/etc/xdg/autostart/x.desktop"), None);
}

#[test]
fn veio_com_o_sistema() {
    let fake = create();
    let host = fake.host();
    let inv = inventory::load(&host, &opts());
    assert!(inv.baseline.available);
    assert_eq!(inv.baseline.installed_at, Some(installed_at()));
    assert_eq!(inv.baseline.media.as_deref(), Some("Fake Linux 1.0 - Release amd64 20200101"));
    assert_eq!(by_id(&inv, "apt:libfoo1:amd64").preinstalled, Some(true));
    assert_eq!(by_id(&inv, "apt:hello:amd64").preinstalled, Some(false));
    // arquivos do host falso foram criados agora, depois de 2020
    assert_eq!(by_id(&inv, "flatpak:system:app/org.example.App/x86_64/stable").preinstalled, Some(false));
    assert!(inv.items.iter().filter(|i| i.source == Source::Local).all(|i| i.preinstalled == Some(false)));
    // manuais instalados depois: hello, o app flatpak e os 3 locais
    assert_eq!(inv.added_count(), Some(5));

    // instalação "terminou" depois da criação dos arquivos: tudo veio com o sistema
    fake.set_mtime("var/log/installer/initial-status.gz", SystemTime::now() + Duration::from_secs(3600));
    let later = inventory::load(&host, &opts());
    assert_eq!(by_id(&later, "flatpak:system:app/org.example.App/x86_64/stable").preinstalled, Some(true));
    assert!(later.items.iter().filter(|i| i.source == Source::Local).all(|i| i.preinstalled == Some(true)));
    assert_eq!(by_id(&later, "apt:hello:amd64").preinstalled, Some(false), "apt continua pelo initial-status");
}

#[test]
fn sem_initial_status_ou_gzip_corrompido() {
    let fake = create();
    let gz = fake.path("var/log/installer/initial-status.gz");
    std::fs::remove_file(&gz).unwrap();
    let inv = inventory::load(&fake.host(), &opts());
    assert!(!inv.baseline.available);
    assert!(inv.items.iter().all(|i| i.preinstalled.is_none()));
    assert_eq!(inv.added_count(), None);

    std::fs::write(&gz, "isto não é gzip").unwrap();
    let inv = inventory::load(&fake.host(), &opts());
    assert!(!inv.baseline.available);
}

#[test]
fn host_sem_nada() {
    let empty = tempfile::tempdir().unwrap();
    let inv = inventory::load(&cp_core::HostRoot::new(empty.path()), &opts());
    assert!(!inv.apt.available);
    assert!(!inv.flatpak.available);
    assert!(inv.items.is_empty());
}
