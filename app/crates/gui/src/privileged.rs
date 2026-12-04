//! Sinais e prioridade de processos. Processos do próprio usuário: chamada
//! direta. Outros usuários (ou aumentar prioridade): o helper via `pkexec`,
//! que pede a senha de administrador pelo polkit.

use gtk::gio;

pub const HELPER: &str = "/usr/libexec/linux-task-manager/linux-task-manager-helper";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Term,
    Kill,
    Stop,
    Cont,
}

impl Signal {
    fn raw(self) -> i32 {
        match self {
            Signal::Term => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
            Signal::Stop => libc::SIGSTOP,
            Signal::Cont => libc::SIGCONT,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Signal::Term => "TERM",
            Signal::Kill => "KILL",
            Signal::Stop => "STOP",
            Signal::Cont => "CONT",
        }
    }
}

fn last_errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// `Ok(true)` = feito; `Ok(false)` = sem permissão (precisa do helper).
fn direct_signal(pid: i32, sig: Signal) -> Result<bool, String> {
    // SAFETY: chamada de sistema sem ponteiros.
    if unsafe { libc::kill(pid, sig.raw()) } == 0 {
        return Ok(true);
    }
    match last_errno() {
        libc::EPERM => Ok(false),
        libc::ESRCH => Err(t!("o processo já foi encerrado", "the process has already ended").into()),
        e => Err(std::io::Error::from_raw_os_error(e).to_string()),
    }
}

fn direct_renice(pid: i32, nice: i32) -> Result<bool, String> {
    let tids: Vec<u32> = std::fs::read_dir(format!("/proc/{pid}/task"))
        .map_err(|_| t!("o processo já foi encerrado", "the process has already ended").to_string())?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    for tid in tids {
        // SAFETY: chamada de sistema sem ponteiros.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, nice) } != 0 {
            return match last_errno() {
                libc::EPERM | libc::EACCES => Ok(false),
                e => Err(std::io::Error::from_raw_os_error(e).to_string()),
            };
        }
    }
    Ok(true)
}

async fn helper(args: &[&str]) -> Result<(), String> {
    if !std::path::Path::new(HELPER).exists() {
        return Err(t!("a ação precisa de administrador e o helper não está instalado (instale o pacote .deb)", "this action needs administrator rights and the helper is not installed (install the .deb package)").into());
    }
    let mut argv: Vec<&std::ffi::OsStr> = vec!["pkexec".as_ref(), HELPER.as_ref()];
    argv.extend(args.iter().map(|a| std::ffi::OsStr::new(*a)));
    let proc = gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDERR_PIPE).map_err(|e| e.to_string())?;
    let (_, err) = proc.communicate_utf8_future(None).await.map_err(|e| e.to_string())?;
    match proc.exit_status() {
        0 => Ok(()),
        // 126: autenticação cancelada/negada no diálogo do polkit
        126 | 127 => Err(t!("autorização negada", "authorization denied").into()),
        _ => Err(err.map(|e| e.trim().trim_start_matches("linux-task-manager-helper: ").to_string()).unwrap_or_default()),
    }
}

pub async fn signal(pid: i32, sig: Signal) -> Result<(), String> {
    if direct_signal(pid, sig)? {
        return Ok(());
    }
    helper(&["kill", &pid.to_string(), sig.name()]).await
}

pub async fn renice(pid: i32, nice: i32) -> Result<(), String> {
    if direct_renice(pid, nice)? {
        return Ok(());
    }
    helper(&["renice", &pid.to_string(), &nice.to_string()]).await
}
