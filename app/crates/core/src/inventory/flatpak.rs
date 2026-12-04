//! Apps e runtimes Flatpak, lidos direto da árvore de deploy
//! (`<base>/<app|runtime>/<id>/<arch>/<branch>/active`).

use std::time::SystemTime;

use super::{Details, Item, Kind, Loaded, Options, Scope, Source};
use crate::HostRoot;
use crate::keyfile::{KeyFile, parse_desktop_entry};
use crate::metainfo::{Metainfo, parse_metainfo};

pub fn installations(home: Option<&str>) -> Vec<(Scope, String)> {
    let mut list = vec![(Scope::System, "/var/lib/flatpak".to_string())];
    if let Some(home) = home {
        list.push((Scope::User, format!("{home}/.local/share/flatpak")));
    }
    list
}

fn read_metainfo(host: &HostRoot, deploy: &str, id: &str) -> Option<Metainfo> {
    [
        format!("{deploy}/files/share/metainfo/{id}.metainfo.xml"),
        format!("{deploy}/files/share/metainfo/{id}.appdata.xml"),
        format!("{deploy}/files/share/appdata/{id}.appdata.xml"),
        format!("{deploy}/files/share/appdata/{id}.metainfo.xml"),
    ]
    .iter()
    .find_map(|f| host.read_string(f))
    .and_then(|xml| parse_metainfo(&xml))
}

struct Ref {
    id: String,
    arch: String,
    branch: String,
    deploy: String,
    deployed_at: Option<SystemTime>,
}

fn list_refs(host: &HostRoot, base: &str, kind_dir: &str) -> Vec<Ref> {
    let mut refs = Vec::new();
    for id in host.read_dir(&format!("{base}/{kind_dir}")) {
        for arch in host.read_dir(&format!("{base}/{kind_dir}/{}", id.name)) {
            if arch.name == "current" {
                continue;
            }
            for branch in host.read_dir(&format!("{base}/{kind_dir}/{}/{}", id.name, arch.name)) {
                let deploy = format!("{base}/{kind_dir}/{}/{}/{}/active", id.name, arch.name, branch.name);
                if let Some(meta) = host.symlink_metadata(&deploy) {
                    refs.push(Ref {
                        id: id.name.clone(),
                        arch: arch.name.clone(),
                        branch: branch.name.clone(),
                        deploy,
                        deployed_at: meta.modified().ok(),
                    });
                }
            }
        }
    }
    refs
}

pub fn load(host: &HostRoot, opts: &Options) -> Loaded {
    let mut items = Vec::new();
    let mut available = false;

    for (scope, base) in installations(opts.home.as_deref()) {
        if host.metadata(&base).is_none() {
            continue;
        }
        available = true;

        for (kind_dir, kind) in [("app", Kind::App), ("runtime", Kind::Runtime)] {
            for r in list_refs(host, &base, kind_dir) {
                let is_app = kind == Kind::App;
                let meta = host.read_string(&format!("{}/metadata", r.deploy)).map(|t| KeyFile::parse(&t)).unwrap_or_default();
                let meta_group = meta.group(if is_app { "Application" } else { "Runtime" });
                let meta_get = |k: &str| meta_group.and_then(|g| g.get(k)).cloned();
                let info = read_metainfo(host, &r.deploy, &r.id).unwrap_or_default();
                let desktop = if is_app {
                    host.read_string(&format!("{}/export/share/applications/{}.desktop", r.deploy, r.id))
                        .and_then(|t| parse_desktop_entry(&t, &opts.locale))
                } else {
                    None
                };
                let desktop = desktop.as_ref();

                items.push(Item {
                    id: format!("flatpak:{}:{kind_dir}/{}/{}/{}", scope_name(scope), r.id, r.arch, r.branch),
                    source: Source::Flatpak,
                    kind,
                    name: desktop.and_then(|d| d.name.clone()).or_else(|| info.name.clone()).unwrap_or_else(|| r.id.clone()),
                    package: r.id.clone(),
                    version: info.version.clone().or_else(|| (!is_app).then(|| r.branch.clone())),
                    arch: Some(r.arch.clone()),
                    size: None,
                    installed_at: r.deployed_at,
                    section: None,
                    category: desktop.and_then(|d| d.main_category.clone()),
                    description: desktop.and_then(|d| d.comment.clone()).or_else(|| info.summary.clone()),
                    publisher: info.developer.clone(),
                    homepage: info.homepage.clone(),
                    manual: is_app,
                    scope,
                    icon: is_app.then(|| desktop.and_then(|d| d.icon.clone()).unwrap_or_else(|| r.id.clone())),
                    location: Some(format!("{base}/{kind_dir}/{}", r.id)),
                    preinstalled: None,
                    details: Details {
                        branch: Some(r.branch.clone()),
                        runtime: meta_get("runtime"),
                        sdk: meta_get("sdk"),
                        license: info.license.clone(),
                        release_date: info.release_date.clone(),
                        ..Default::default()
                    },
                });
            }
        }
    }

    Loaded { available, items }
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::System => "system",
        Scope::User => "user",
    }
}
