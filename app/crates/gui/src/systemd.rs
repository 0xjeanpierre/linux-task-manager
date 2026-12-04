//! Cliente mínimo do systemd pelo D-Bus (GIO). As ações vão com
//! ALLOW_INTERACTIVE_AUTHORIZATION: o próprio systemd consulta o polkit e o
//! agente da sessão pede a senha quando precisa (serviços do sistema).

use cp_core::services::{Unit, object_path};
use gtk::gio;
use gtk::glib::{self, prelude::*};

const SD: &str = "org.freedesktop.systemd1";
const PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// Tempo para o usuário digitar a senha no diálogo do polkit.
const AUTH_TIMEOUT_MS: i32 = 5 * 60 * 1000;
/// Quanto esperar o fim de um start/stop antes de deixar a lista mostrar.
const JOB_WAIT_SECS: u32 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    System,
    User,
}

impl Scope {
    fn bus(self) -> gio::BusType {
        match self {
            Scope::System => gio::BusType::System,
            Scope::User => gio::BusType::Session,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl Action {
    pub fn verb(self) -> &'static str {
        match self {
            Action::Start => t!("iniciar", "start"),
            Action::Stop => t!("parar", "stop"),
            Action::Restart => t!("reiniciar", "restart"),
            Action::Enable => t!("ativar", "enable"),
            Action::Disable => t!("desativar", "disable"),
        }
    }
    pub fn done(self) -> &'static str {
        match self {
            Action::Start => t!("iniciado", "started"),
            Action::Stop => t!("parado", "stopped"),
            Action::Restart => t!("reiniciado", "restarted"),
            Action::Enable => t!("agora inicia automaticamente", "now starts automatically"),
            Action::Disable => t!("agora inicia só manualmente", "now starts only manually"),
        }
    }
}

/// Mensagem de autorização negada/cancelada (vira um aviso curto).
pub fn denied() -> &'static str {
    t!("autorização negada ou cancelada", "authorization denied or canceled")
}

fn friendly(e: &glib::Error) -> String {
    let name = gio::DBusError::remote_error(e).map(|n| n.to_string()).unwrap_or_default();
    let mut stripped = e.clone();
    gio::DBusError::strip_remote_error(&mut stripped);
    let msg = stripped.message().trim().to_string();
    match name.as_str() {
        "org.freedesktop.DBus.Error.AccessDenied"
        | "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired"
        | "org.freedesktop.PolicyKit1.Error.NotAuthorized"
        | "org.freedesktop.PolicyKit1.Error.Cancelled" => denied().into(),
        "org.freedesktop.systemd1.NoSuchUnit" => t!("serviço não encontrado", "service not found").into(),
        "org.freedesktop.systemd1.UnitMasked" => t!("o serviço está bloqueado (mascarado)", "the service is blocked (masked)").into(),
        _ if e.matches(gio::IOErrorEnum::TimedOut) => t!("tempo esgotado esperando a autorização", "timed out waiting for authorization").into(),
        _ if msg.is_empty() => e.to_string(),
        _ => msg,
    }
}

async fn bus(scope: Scope) -> Result<gio::DBusConnection, String> {
    gio::bus_get_future(scope.bus()).await.map_err(|e| tf!("sem acesso ao D-Bus: {e}", "no access to D-Bus: {e}"))
}

async fn call(
    bus: &gio::DBusConnection,
    method: &str,
    args: Option<&glib::Variant>,
    reply: &str,
    interactive: bool,
) -> Result<glib::Variant, String> {
    let (flags, timeout) =
        if interactive { (gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, AUTH_TIMEOUT_MS) } else { (gio::DBusCallFlags::NONE, -1) };
    bus.call_future(Some(SD), PATH, MANAGER, method, args, glib::VariantTy::new(reply).ok(), flags, timeout).await.map_err(|e| friendly(&e))
}

/// Units carregadas (estado ao vivo). Barato: fica na memória do systemd.
pub async fn units(scope: Scope) -> Result<Vec<Unit>, String> {
    let bus = bus(scope).await?;
    let args = (Vec::<String>::new(), vec!["*.service".to_string()]).to_variant();
    let r = call(&bus, "ListUnitsByPatterns", Some(&args), "(a(ssssssouso))", false).await?;
    let list = r.child_value(0);
    let mut out = Vec::with_capacity(list.n_children());
    for v in list.iter() {
        let s = |i: usize| v.child_value(i).str().unwrap_or_default().to_string();
        out.push(Unit { name: s(0), description: s(1), load_state: s(2), active_state: s(3), sub_state: s(4) });
    }
    Ok(out)
}

/// Arquivos de unit (`caminho`, `estado`). Mais caro: o systemd varre os
/// diretórios a cada chamada.
pub async fn unit_files(scope: Scope) -> Result<Vec<(String, String)>, String> {
    let bus = bus(scope).await?;
    let args = (Vec::<String>::new(), vec!["*.service".to_string()]).to_variant();
    let r = call(&bus, "ListUnitFilesByPatterns", Some(&args), "(a(ss))", false).await?;
    Ok(r.child_value(0).iter().filter_map(|v| v.get::<(String, String)>()).collect())
}

/// PID principal de um serviço em execução (0 se não houver).
pub async fn main_pid(scope: Scope, unit: &str) -> u32 {
    let Ok(bus) = bus(scope).await else { return 0 };
    let args = ("org.freedesktop.systemd1.Service", "MainPID").to_variant();
    let r = bus
        .call_future(
            Some(SD),
            &object_path(unit),
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&args),
            glib::VariantTy::new("(v)").ok(),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await;
    r.ok().and_then(|v| v.child_value(0).as_variant()).and_then(|v| v.get::<u32>()).unwrap_or(0)
}

fn job_result(result: &str) -> Result<(), String> {
    match result {
        "done" | "skipped" => Ok(()),
        "canceled" => Err(t!("a operação foi cancelada", "the operation was canceled").into()),
        "timeout" => Err(t!("o serviço demorou demais para responder", "the service took too long to respond").into()),
        "dependency" => Err(t!("um serviço do qual ele depende falhou", "a service it depends on failed").into()),
        "unsupported" => Err(t!("operação não suportada por este serviço", "operation not supported by this service").into()),
        _ => Err(t!("o serviço falhou; veja os detalhes com journalctl -u", "the service failed; see details with journalctl -u").into()),
    }
}

/// Executa a ação e espera o job do systemd terminar (start/stop/restart).
pub async fn run(scope: Scope, action: Action, unit: &str) -> Result<(), String> {
    let bus = bus(scope).await?;
    match action {
        Action::Enable | Action::Disable => {
            let r = if action == Action::Enable {
                let args = (vec![unit.to_string()], false, false).to_variant();
                call(&bus, "EnableUnitFiles", Some(&args), "(ba(sss))", true).await?
            } else {
                let args = (vec![unit.to_string()], false).to_variant();
                call(&bus, "DisableUnitFiles", Some(&args), "(a(sss))", true).await?
            };
            if action == Action::Enable && r.child_value(0).get::<bool>() == Some(false) {
                return Err(t!("este serviço não tem seção [Install]; ele só inicia quando outro precisa dele", "this service has no [Install] section; it only starts when another one needs it").into());
            }
            // como o `systemctl enable`: recarrega a configuração
            call(&bus, "Reload", None, "()", true).await?;
            Ok(())
        }
        Action::Start | Action::Stop | Action::Restart => {
            // JobRemoved só é emitido para quem chamou Subscribe
            let _ = call(&bus, "Subscribe", None, "()", false).await;
            let (tx, rx) = async_channel::unbounded::<(String, String)>();
            let t = tx.clone();
            let _sub = bus.subscribe_to_signal(
                Some(SD),
                Some(MANAGER),
                Some("JobRemoved"),
                Some(PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |sig| {
                    let p = sig.parameters;
                    let job = p.child_value(1).str().unwrap_or_default().to_string();
                    let result = p.child_value(3).str().unwrap_or_default().to_string();
                    let _ = t.send_blocking((job, result));
                },
            );
            let method = match action {
                Action::Start => "StartUnit",
                Action::Stop => "StopUnit",
                _ => "RestartUnit",
            };
            let args = (unit, "replace").to_variant();
            let r = call(&bus, method, Some(&args), "(o)", true).await?;
            let job = r.child_value(0).str().unwrap_or_default().to_string();
            let t = tx.clone();
            glib::timeout_add_seconds_local_once(JOB_WAIT_SECS, move || {
                let _ = t.send_blocking((String::new(), "wait".into()));
            });
            while let Ok((j, result)) = rx.recv().await {
                if j.is_empty() {
                    return Ok(()); // ainda rodando: a lista mostra o estado
                }
                if j == job {
                    return job_result(&result);
                }
            }
            Ok(())
        }
    }
}
