//! Leitura de um processo em `/proc/<pid>`.

/// Campos de `/proc/<pid>/stat` usados pelo painel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatLine {
    pub comm: String,
    pub state: char,
    pub ppid: i32,
    pub flags: u64,
    pub utime: u64,
    pub stime: u64,
    pub nice: i32,
    pub threads: u32,
    pub start_time: u64,
}

const PF_KTHREAD: u64 = 0x0020_0000;

impl StatLine {
    pub fn is_kernel_thread(&self) -> bool {
        self.flags & PF_KTHREAD != 0
    }
    pub fn cpu_ticks(&self) -> u64 {
        self.utime + self.stime
    }
}

/// O nome (comm) fica entre parênteses e pode ter espaços e ")": o resto é
/// separado a partir do último ")".
pub fn parse_stat_line(text: &str) -> Option<StatLine> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // rest[n] = campo n+3 da documentação (proc(5))
    let num = |i: usize| rest.get(i).and_then(|v| v.parse::<i64>().ok());
    Some(StatLine {
        comm,
        state: rest.first()?.chars().next()?,
        ppid: num(1)? as i32,
        flags: num(6)? as u64,
        utime: num(11)? as u64,
        stime: num(12)? as u64,
        nice: num(16)? as i32,
        threads: num(17)? as u32,
        start_time: num(19)? as u64,
    })
}

/// Memória privada em bytes: residente − compartilhada (≈ RssAnon), de
/// `/proc/<pid>/statm` (mais barato de ler que `status`).
pub fn parse_statm_private(text: &str, page_size: u64) -> Option<u64> {
    let mut f = text.split_whitespace().skip(1).map(|v| v.parse::<u64>().ok());
    let resident = f.next()??;
    let shared = f.next()??;
    Some(resident.saturating_sub(shared) * page_size)
}

/// Bytes lidos/gravados em disco (`read_bytes`/`write_bytes` de `/proc/<pid>/io`).
pub fn parse_io(text: &str) -> Option<(u64, u64)> {
    let mut read = None;
    let mut write = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("read_bytes:") {
            read = v.trim().parse().ok();
        } else if let Some(v) = line.strip_prefix("write_bytes:") {
            write = v.trim().parse().ok();
        }
    }
    Some((read?, write?))
}

/// `cmdline` separa argumentos com NUL.
pub fn parse_cmdline(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

/// Nome amigável: o `comm` tem no máximo 15 caracteres; se estiver cortado,
/// usa o nome do executável do argv[0].
pub fn display_name(comm: &str, argv: &[String]) -> String {
    if comm.len() >= 15
        && let Some(base) = argv.first().map(|a| a.rsplit('/').next().unwrap_or(a))
    {
        let base = base.split_whitespace().next().unwrap_or(base);
        if base.starts_with(comm) {
            return base.to_string();
        }
    }
    comm.to_string()
}

/// Processos cuja finalização derruba a sessão gráfica, o som, a rede ou o
/// próprio sistema: a interface pede uma confirmação a mais.
pub fn is_critical(name: &str) -> bool {
    const EXACT: [&str; 34] = [
        "init",
        "Xorg",
        "Xwayland",
        "X",
        "cinnamon",
        "cinnamon-session",
        "cinnamon-session-binary",
        "csd-power",
        "gnome-shell",
        "gnome-session-binary",
        "plasmashell",
        "kwin_x11",
        "kwin_wayland",
        "ksmserver",
        "xfce4-session",
        "xfwm4",
        "mate-session",
        "marco",
        "muffin",
        "lightdm",
        "gdm",
        "gdm3",
        "sddm",
        "dbus-daemon",
        "dbus-broker",
        "polkitd",
        "NetworkManager",
        "wpa_supplicant",
        "pipewire",
        "pipewire-pulse",
        "wireplumber",
        "pulseaudio",
        "login",
        "agetty",
    ];
    EXACT.contains(&name) || name.starts_with("systemd") || name.starts_with("dbus-") || name.starts_with("gnome-keyring")
}

/// Estado do processo em português.
pub fn state_label(state: char) -> &'static str {
    match state {
        'R' => t!("Executando", "Running"),
        'S' => t!("Em espera", "Sleeping"),
        'D' => t!("Aguardando E/S", "Waiting for I/O"),
        'Z' => t!("Zumbi", "Zombie"),
        'T' => t!("Parado", "Stopped"),
        't' => t!("Em depuração", "Being debugged"),
        'I' => t!("Ocioso", "Idle"),
        'X' | 'x' => t!("Encerrado", "Dead"),
        'P' => t!("Estacionado", "Parked"),
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criticos() {
        assert!(is_critical("Xorg"));
        assert!(is_critical("systemd-logind"));
        assert!(is_critical("cinnamon"));
        assert!(!is_critical("firefox"));
        assert!(!is_critical("bash"));
        assert_eq!(state_label('R'), "Executando");
    }

    #[test]
    fn stat_com_parenteses_e_espacos_no_nome() {
        let line =
            "1234 (Web Content (x)) S 1000 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 5 12 0 98765 1000000 500 18446744073709551615";
        let s = parse_stat_line(line).unwrap();
        assert_eq!(s.comm, "Web Content (x)");
        assert_eq!(s.state, 'S');
        assert_eq!(s.ppid, 1000);
        assert_eq!(s.cpu_ticks(), 300);
        assert_eq!(s.nice, 5);
        assert_eq!(s.threads, 12);
        assert_eq!(s.start_time, 98765);
        assert!(!s.is_kernel_thread());
        let kthread = "2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 0 0 0 20 0 1 0 0 0 0 0";
        assert!(parse_stat_line(kthread).unwrap().is_kernel_thread());
        assert!(parse_stat_line("lixo").is_none());
    }

    #[test]
    fn statm_io_cmdline() {
        assert_eq!(parse_statm_private("5000 300 100 10 0 200 0", 4096), Some(200 * 4096));
        assert_eq!(parse_io("rchar: 1\nread_bytes: 4096\nwrite_bytes: 8192\n"), Some((4096, 8192)));
        assert_eq!(parse_io("rchar: 1\n"), None);
        assert_eq!(parse_cmdline(b"/usr/bin/python3\0-m\0x\0"), ["/usr/bin/python3", "-m", "x"]);
    }

    #[test]
    fn nome_amigavel() {
        let argv = vec!["/usr/libexec/gnome-terminal-server".to_string()];
        assert_eq!(display_name("gnome-terminal-", &argv), "gnome-terminal-server");
        assert_eq!(display_name("bash", &["bash".to_string()]), "bash");
        assert_eq!(display_name("kworker/0:1-events", &[]), "kworker/0:1-events");
    }
}
