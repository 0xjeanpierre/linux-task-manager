//! Conexões de rede, como no `netstat -tulpan` / `ss -tuapn`: sockets TCP e
//! UDP (IPv4 e IPv6) lidos de `/proc/net/{tcp,tcp6,udp,udp6}`, sem root.
//!
//! O programa dono de cada socket vem de `/proc/<pid>/fd` (link
//! `socket:[inode]`). Sem root só dá para ver os descritores dos próprios
//! processos: sockets de outros usuários ficam sem PID, como no netstat.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::HostRoot;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    pub fn name(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

/// Estados do TCP (`include/net/tcp_states.h`). Um UDP sem destino fixo
/// (estado 07 no kernel) conta como [`State::Listen`], como no `netstat -l`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Established,
    SynSent,
    SynRecv,
    FinWait1,
    FinWait2,
    TimeWait,
    Close,
    CloseWait,
    LastAck,
    Listen,
    Closing,
    NewSynRecv,
    Unknown(u8),
}

impl State {
    fn from_code(code: u8, proto: Proto) -> Self {
        match code {
            0x01 => State::Established,
            0x02 => State::SynSent,
            0x03 => State::SynRecv,
            0x04 => State::FinWait1,
            0x05 => State::FinWait2,
            0x06 => State::TimeWait,
            0x07 if proto == Proto::Udp => State::Listen,
            0x07 => State::Close,
            0x08 => State::CloseWait,
            0x09 => State::LastAck,
            0x0A => State::Listen,
            0x0B => State::Closing,
            0x0C => State::NewSynRecv,
            c => State::Unknown(c),
        }
    }

    /// Nome do netstat (`LISTEN`, `ESTABLISHED`…); UDP aberto: `UNCONN`, como no ss.
    pub fn netstat(self, proto: Proto) -> String {
        match self {
            State::Listen if proto == Proto::Udp => "UNCONN".into(),
            State::Established => "ESTABLISHED".into(),
            State::SynSent => "SYN_SENT".into(),
            State::SynRecv | State::NewSynRecv => "SYN_RECV".into(),
            State::FinWait1 => "FIN_WAIT1".into(),
            State::FinWait2 => "FIN_WAIT2".into(),
            State::TimeWait => "TIME_WAIT".into(),
            State::Close => "CLOSE".into(),
            State::CloseWait => "CLOSE_WAIT".into(),
            State::LastAck => "LAST_ACK".into(),
            State::Listen => "LISTEN".into(),
            State::Closing => "CLOSING".into(),
            State::Unknown(c) => format!("{c:02X}"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            State::Listen => t!("Escutando", "Listening"),
            State::Established => t!("Estabelecida", "Established"),
            State::SynSent | State::SynRecv | State::NewSynRecv => t!("Abrindo", "Opening"),
            State::TimeWait => t!("Aguardando (TIME_WAIT)", "Waiting (TIME_WAIT)"),
            State::CloseWait => t!("Fechada pelo outro lado", "Closed by peer"),
            State::FinWait1 | State::FinWait2 | State::LastAck | State::Closing | State::Close => t!("Fechando", "Closing"),
            State::Unknown(_) => t!("Desconhecido", "Unknown"),
        }
    }

    /// Grupo do filtro de estado.
    pub fn group(self) -> StateGroup {
        match self {
            State::Listen => StateGroup::Listen,
            State::Established => StateGroup::Established,
            State::SynSent | State::SynRecv | State::NewSynRecv => StateGroup::Opening,
            State::TimeWait => StateGroup::TimeWait,
            State::CloseWait => StateGroup::CloseWait,
            _ => StateGroup::Closing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateGroup {
    Listen,
    Established,
    Opening,
    TimeWait,
    CloseWait,
    Closing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub proto: Proto,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: State,
    pub uid: u32,
    /// 0 em sockets sem dono (TIME_WAIT).
    pub inode: u64,
    pub tx_queue: u64,
    pub rx_queue: u64,
    pub pid: Option<u32>,
    pub program: Option<String>,
}

impl Conn {
    pub fn v6(&self) -> bool {
        self.local.is_ipv6()
    }

    /// "tcp", "tcp6", "udp", "udp6", como no netstat.
    pub fn proto_name(&self) -> String {
        format!("{}{}", self.proto.name(), if self.v6() { "6" } else { "" })
    }

    /// Identifica o socket entre leituras.
    pub fn key(&self) -> String {
        format!("{} {} {} {}", self.proto_name(), self.local, self.remote, self.inode)
    }

    /// Linha no formato do `netstat -tulpan`.
    pub fn netstat_line(&self) -> String {
        let prog = match (self.pid, &self.program) {
            (Some(p), Some(n)) => format!("{p}/{n}"),
            _ => "-".into(),
        };
        let state = if self.proto == Proto::Udp && self.state == State::Listen { String::new() } else { self.state.netstat(self.proto) };
        format!(
            "{:<5} {:>6} {:>6} {:<23} {:<23} {:<11} {prog}",
            self.proto_name(),
            self.rx_queue,
            self.tx_queue,
            addr_text(&self.local),
            addr_text(&self.remote),
            state
        )
    }
}

/// Endereço sem porta; IPv4 mapeado em IPv6 (`::ffff:1.2.3.4`) vira IPv4.
pub fn ip_text(ip: &IpAddr) -> String {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => v6.to_string(),
        },
        v4 => v4.to_string(),
    }
}

/// "1.2.3.4:80", "[::1]:631"; porta 0 vira `*` ("0.0.0.0:*").
pub fn addr_text(a: &SocketAddr) -> String {
    let port = if a.port() == 0 { "*".to_string() } else { a.port().to_string() };
    match a.ip() {
        IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none() => format!("[{v6}]:{port}"),
        ip => format!("{}:{port}", ip_text(&ip)),
    }
}

/// "0100007F:0277" → 127.0.0.1:631. O kernel imprime cada palavra de 32 bits
/// do endereço na ordem da máquina; a porta vem em hexadecimal comum.
fn parse_addr(text: &str) -> Option<SocketAddr> {
    let (ip, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let ip = match ip.len() {
        8 => IpAddr::V4(Ipv4Addr::from(u32::from_str_radix(ip, 16).ok()?.to_ne_bytes())),
        32 => {
            let mut bytes = [0u8; 16];
            for (i, chunk) in bytes.chunks_mut(4).enumerate() {
                chunk.copy_from_slice(&u32::from_str_radix(&ip[i * 8..i * 8 + 8], 16).ok()?.to_ne_bytes());
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// Uma tabela de `/proc/net/{tcp,udp}{,6}`.
pub fn parse_table(text: &str, proto: Proto) -> Vec<Conn> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            let (tx, rx) = f[4].split_once(':')?;
            Some(Conn {
                proto,
                local: parse_addr(f[1])?,
                remote: parse_addr(f[2])?,
                state: State::from_code(u8::from_str_radix(f[3], 16).ok()?, proto),
                tx_queue: u64::from_str_radix(tx, 16).unwrap_or(0),
                rx_queue: u64::from_str_radix(rx, 16).unwrap_or(0),
                uid: f[7].parse().ok()?,
                inode: f[9].parse().ok()?,
                pid: None,
                program: None,
            })
        })
        .collect()
}

/// inode do socket → (PID, nome do programa), pelos links em `/proc/<pid>/fd`.
pub fn socket_owners(host: &HostRoot) -> HashMap<u64, (u32, String)> {
    let mut out = HashMap::new();
    for e in host.read_dir("/proc") {
        let Ok(pid) = e.name.parse::<u32>() else { continue };
        let fd_dir = format!("/proc/{pid}/fd");
        let Ok(entries) = std::fs::read_dir(host.local(&fd_dir)) else { continue };
        let mut name: Option<String> = None;
        for fd in entries.filter_map(Result::ok) {
            let Ok(target) = std::fs::read_link(fd.path()) else { continue };
            let Some(inode) = target.to_str().and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u64>().ok()) else {
                continue;
            };
            let n = name.get_or_insert_with(|| {
                host.read_string(&format!("/proc/{pid}/comm")).map(|c| c.trim().to_string()).unwrap_or_default()
            });
            out.entry(inode).or_insert_with(|| (pid, n.clone()));
        }
    }
    out
}

/// Nomes de serviço por porta (`/etc/services`): (porta, protocolo) → "ssh".
pub fn services(host: &HostRoot) -> HashMap<(u16, Proto), String> {
    let text = host.read_string("/etc/services").unwrap_or_default();
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut f = line.split_whitespace();
        let (Some(name), Some(port)) = (f.next(), f.next()) else { continue };
        let Some((port, proto)) = port.split_once('/') else { continue };
        let proto = match proto {
            "tcp" => Proto::Tcp,
            "udp" => Proto::Udp,
            _ => continue,
        };
        if let Ok(p) = port.parse::<u16>() {
            out.entry((p, proto)).or_insert_with(|| name.to_string());
        }
    }
    out
}

/// Todas as conexões TCP e UDP, com o programa quando dá para saber.
pub fn read(host: &HostRoot) -> Vec<Conn> {
    let mut all = Vec::new();
    for (file, proto) in [("tcp", Proto::Tcp), ("tcp6", Proto::Tcp), ("udp", Proto::Udp), ("udp6", Proto::Udp)] {
        if let Some(text) = host.read_string(&format!("/proc/net/{file}")) {
            all.extend(parse_table(&text, proto));
        }
    }
    let owners = socket_owners(host);
    for c in &mut all {
        if let Some((pid, name)) = owners.get(&c.inode).filter(|_| c.inode != 0) {
            c.pid = Some(*pid);
            c.program = Some(name.clone()).filter(|n| !n.is_empty());
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 3500007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   991        0 21885 1 0000000000000000 100 0 0 10 5
   1: 0F02000A:A2D4 5DB8D822:01BB 01 00000010:00000002 02:00000A7B 00000000  1000        0 98765 2 0000000000000000 20 4 30 10 -1
   2: 0F02000A:A2D6 5DB8D822:01BB 06 00000000:00000000 03:00001538 00000000     0        0 0 3 0000000000000000
";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:0277 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 30001 1 0000000000000000 100 0 0 10 0
   1: 0000000000000000FFFF00000100007F:1F90 0000000000000000FFFF00000100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 30002 1 0000000000000000 20 4 0 10 -1
";
    const UDP: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  110: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000   104        0 22001 2 0000000000000000 0
";

    #[test]
    fn le_tabelas_do_kernel() {
        let t = parse_table(TCP, Proto::Tcp);
        assert_eq!(t.len(), 3);
        assert_eq!(addr_text(&t[0].local), "127.0.0.53:53");
        assert_eq!(addr_text(&t[0].remote), "0.0.0.0:*");
        assert_eq!(t[0].state, State::Listen);
        assert_eq!((t[0].uid, t[0].inode), (991, 21885));
        assert_eq!(addr_text(&t[1].local), "10.0.2.15:41684");
        assert_eq!(addr_text(&t[1].remote), "34.216.184.93:443");
        assert_eq!(t[1].state, State::Established);
        assert_eq!((t[1].tx_queue, t[1].rx_queue), (16, 2));
        assert_eq!(t[2].state, State::TimeWait);
        assert_eq!(t[2].state.netstat(Proto::Tcp), "TIME_WAIT");

        let t6 = parse_table(TCP6, Proto::Tcp);
        assert_eq!(addr_text(&t6[0].local), "[::1]:631");
        assert_eq!(t6[0].proto_name(), "tcp6");
        // IPv4 mapeado em IPv6 aparece como IPv4
        assert_eq!(addr_text(&t6[1].local), "127.0.0.1:8080");

        let u = parse_table(UDP, Proto::Udp);
        assert_eq!(addr_text(&u[0].local), "0.0.0.0:5353");
        assert_eq!(u[0].state, State::Listen);
        assert_eq!(u[0].state.netstat(Proto::Udp), "UNCONN");
        assert_eq!(u[0].state.group(), StateGroup::Listen);
    }

    #[test]
    fn dono_do_socket_e_servicos() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let w = |p: &str, t: &str| {
            let p = root.join(p.trim_start_matches('/'));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("/proc/net/tcp", TCP);
        w("/proc/net/udp", UDP);
        w("/proc/4242/comm", "firefox\n");
        std::fs::create_dir_all(root.join("proc/4242/fd")).unwrap();
        std::os::unix::fs::symlink("socket:[98765]", root.join("proc/4242/fd/31")).unwrap();
        std::os::unix::fs::symlink("/dev/null", root.join("proc/4242/fd/0")).unwrap();
        w("/etc/services", "# comentário\nhttps\t\t443/tcp\nmdns\t\t5353/udp\t\t\t# Multicast DNS\nssh 22/tcp\n");
        let host = HostRoot::new(root);
        let all = read(&host);
        assert_eq!(all.len(), 4);
        let ff = all.iter().find(|c| c.inode == 98765).unwrap();
        assert_eq!((ff.pid, ff.program.as_deref()), (Some(4242), Some("firefox")));
        assert!(all.iter().filter(|c| c.inode != 98765).all(|c| c.pid.is_none()));
        assert_eq!(ff.netstat_line().split_whitespace().collect::<Vec<_>>(), [
            "tcp",
            "2",
            "16",
            "10.0.2.15:41684",
            "34.216.184.93:443",
            "ESTABLISHED",
            "4242/firefox"
        ]);
        let s = services(&host);
        assert_eq!(s.get(&(443, Proto::Tcp)).map(String::as_str), Some("https"));
        assert_eq!(s.get(&(5353, Proto::Udp)).map(String::as_str), Some("mdns"));
        assert_eq!(s.get(&(443, Proto::Udp)), None);
    }

    /// Confere com o `ss` da máquina: mesmos sockets em escuta e mesmos PIDs
    /// (rodado pela suíte com `--ignored`).
    #[test]
    #[ignore]
    fn confere_com_ss_real() {
        let out = std::process::Command::new("ss").args(["-tulpnH"]).output().expect("ss instalado");
        let text = String::from_utf8_lossy(&out.stdout);
        let mut ss: Vec<(u16, Option<u32>)> = text
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                let port = f.get(4)?.rsplit(':').next()?.parse().ok()?;
                let pid = l.split("pid=").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
                Some((port, pid))
            })
            .collect();
        let mut mine: Vec<(u16, Option<u32>)> =
            read(&HostRoot::system()).iter().filter(|c| c.state == State::Listen).map(|c| (c.local.port(), c.pid)).collect();
        ss.sort();
        mine.sort();
        assert!(!mine.is_empty(), "nenhum socket em escuta lido");
        assert_eq!(mine, ss);
    }
}
