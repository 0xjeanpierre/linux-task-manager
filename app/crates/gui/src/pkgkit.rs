//! Cliente mínimo do PackageKit pelo D-Bus do sistema (GIO, sem crates
//! extras). A senha de administrador é pedida pelo próprio PackageKit via
//! polkit, só na remoção de verdade (a simulação não precisa).

use gtk::gio;
use gtk::glib::{self, prelude::*};

const PK: &str = "org.freedesktop.PackageKit";
const PK_PATH: &str = "/org/freedesktop/PackageKit";
const TX: &str = "org.freedesktop.PackageKit.Transaction";

/// Bitfields do PackageKit: 1 << valor do enum.
const FILTER_INSTALLED: u64 = 1 << 2;
const FLAG_SIMULATE: u64 = 1 << 2;

pub const INFO_INSTALLING: u32 = 12;
const EXIT_SUCCESS: u32 = 1;
const EXIT_CANCELLED: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub info: u32,
    /// "nome;versão;arquitetura;dados"
    pub id: String,
    pub summary: String,
}

impl Package {
    fn field(&self, i: usize) -> &str {
        self.id.split(';').nth(i).unwrap_or_default()
    }
    pub fn name(&self) -> &str {
        self.field(0)
    }
    pub fn arch(&self) -> &str {
        self.field(2)
    }
}

enum Event {
    Package(Package),
    Error(String),
    Percent(u32),
    Finished(u32),
}

fn friendly(details: &str) -> String {
    let d = details.to_lowercase();
    if d.contains("authenticat") || d.contains("authoriz") || d.contains("not-authorized") {
        t!("autorização negada", "authorization denied").into()
    } else if d.contains("lock") {
        t!("outro gerenciador de pacotes está em uso; tente de novo quando ele terminar", "another package manager is in use; try again when it finishes").into()
    } else {
        details.trim().to_string()
    }
}

async fn transaction(method: &str, params: glib::Variant, progress: impl Fn(u32) + 'static) -> Result<Vec<Package>, String> {
    let bus = gio::bus_get_future(gio::BusType::System).await.map_err(|e| e.to_string())?;
    let reply = bus
        .call_future(Some(PK), PK_PATH, PK, "CreateTransaction", None, glib::VariantTy::new("(o)").ok(), gio::DBusCallFlags::NONE, -1)
        .await
        .map_err(|e| tf!("o PackageKit não respondeu: {e}", "PackageKit did not respond: {e}"))?;
    let path = reply.child_value(0).str().unwrap_or_default().to_string();

    let (tx, rx) = async_channel::unbounded::<Event>();
    let t = tx.clone();
    // As assinaturas são canceladas ao sair do escopo (Drop).
    let _signals = bus.subscribe_to_signal(Some(PK), Some(TX), None, Some(&path), None, gio::DBusSignalFlags::NONE, move |sig| {
        let p = sig.parameters;
        let ev = match sig.signal_name {
            "Package" => p.get::<(u32, String, String)>().map(|(info, id, summary)| Event::Package(Package { info, id, summary })),
            "ErrorCode" => p.get::<(u32, String)>().map(|(_, d)| Event::Error(d)),
            "Finished" => p.get::<(u32, u32)>().map(|(exit, _)| Event::Finished(exit)),
            _ => None,
        };
        if let Some(ev) = ev {
            let _ = t.send_blocking(ev);
        }
    });
    let _props = bus.subscribe_to_signal(
        Some(PK),
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        Some(&path),
        None,
        gio::DBusSignalFlags::NONE,
        move |sig| {
            let pct = sig
                .parameters
                .try_child_value(1)
                .and_then(|c| glib::VariantDict::new(Some(&c)).lookup_value("Percentage", None))
                .and_then(|v| v.get::<u32>());
            if let Some(pct) = pct {
                let _ = tx.send_blocking(Event::Percent(pct));
            }
        },
    );

    let call = |m: &str, params: glib::Variant| {
        bus.call_future(Some(PK), &path, TX, m, Some(&params), None, gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, -1)
    };
    let locale = std::env::var("LANG").unwrap_or_else(|_| "C".into());
    let hints = vec!["interactive=true".to_string(), format!("locale={locale}"), "background=false".to_string()];
    let _ = call("SetHints", (hints,).to_variant()).await;
    let started = call(method, params).await;

    let mut packages = Vec::new();
    let mut error = None;
    let exit = match started {
        Err(e) => {
            error = Some(e.to_string());
            0
        }
        Ok(_) => loop {
            match rx.recv().await {
                Ok(Event::Package(p)) => packages.push(p),
                Ok(Event::Error(d)) => error = Some(d),
                Ok(Event::Percent(p)) => progress(p),
                Ok(Event::Finished(exit)) => break exit,
                Err(_) => break 0,
            }
        },
    };
    match (exit, error) {
        (EXIT_SUCCESS, _) => Ok(packages),
        (EXIT_CANCELLED, None) => Err("cancelado".into()),
        (_, Some(d)) => Err(friendly(&d)),
        _ => Err(t!("a transação do PackageKit falhou", "the PackageKit transaction failed").into()),
    }
}

/// Nomes ("vlc" ou "libfoo:i386") → pacotes instalados.
pub async fn resolve(names: &[String]) -> Result<Vec<Package>, String> {
    transaction("Resolve", (FILTER_INSTALLED, names.to_vec()).to_variant(), |_| {}).await
}

/// Remove (ou só simula) os pacotes, levando junto os que dependem deles.
/// Retorna os pacotes afetados.
pub async fn remove(ids: &[String], simulate: bool, progress: impl Fn(u32) + 'static) -> Result<Vec<Package>, String> {
    let flags = if simulate { FLAG_SIMULATE } else { 0 };
    transaction("RemovePackages", (flags, ids.to_vec(), true, false).to_variant(), progress).await
}
