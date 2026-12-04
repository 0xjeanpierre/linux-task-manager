//! Informações do sistema: distro, kernel, CPU, memória, discos, uptime.

use std::collections::HashMap;
use std::time::Duration;

use crate::HostRoot;

pub fn parse_os_release(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            continue;
        }
        let mut v = value.trim();
        if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
            v = &v[1..v.len() - 1];
        }
        // desfaz \" \$ \` \\ \'
        let mut s = String::with_capacity(v.len());
        let mut chars = v.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek().is_some_and(|n| matches!(n, '"' | '\'' | '$' | '`' | '\\')) {
                s.push(chars.next().unwrap_or('\\'));
            } else {
                s.push(c);
            }
        }
        out.insert(key.to_string(), s);
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsInfo {
    pub name: String,
    pub id: Option<String>,
    pub id_like: Option<String>,
    pub version: Option<String>,
    pub codename: Option<String>,
}

pub fn os_info(host: &HostRoot) -> OsInfo {
    let text = host.read_string("/etc/os-release").or_else(|| host.read_string("/usr/lib/os-release")).unwrap_or_default();
    let mut rel = parse_os_release(&text);
    OsInfo {
        name: rel.remove("PRETTY_NAME").or_else(|| rel.remove("NAME")).unwrap_or_else(|| "Linux".into()),
        id: rel.remove("ID"),
        id_like: rel.remove("ID_LIKE"),
        version: rel.remove("VERSION"),
        codename: rel.remove("VERSION_CODENAME"),
    }
}

/// Valores em bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemInfo {
    pub total: u64,
    pub available: u64,
    pub free: u64,
    pub buffers: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

pub fn parse_meminfo(text: &str) -> MemInfo {
    let mut kb: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue };
        if let Some(n) = rest.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()) {
            kb.insert(key.trim(), n * 1024);
        }
    }
    let get = |k: &str| kb.get(k).copied().unwrap_or(0);
    MemInfo {
        total: get("MemTotal"),
        available: kb.get("MemAvailable").copied().unwrap_or_else(|| get("MemFree") + get("Cached")),
        free: get("MemFree"),
        buffers: get("Buffers"),
        cached: get("Cached") + get("SReclaimable"),
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree"),
    }
}

pub fn meminfo(host: &HostRoot) -> MemInfo {
    parse_meminfo(&host.read_string("/proc/meminfo").unwrap_or_default())
}

pub fn hostname(host: &HostRoot) -> String {
    host.read_string("/etc/hostname")
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .or_else(|| nix::unistd::gethostname().ok().and_then(|h| h.into_string().ok()))
        .unwrap_or_else(|| "localhost".into())
}

pub fn kernel_release() -> String {
    nix::sys::utsname::uname().map(|u| u.release().to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn machine_arch() -> String {
    nix::sys::utsname::uname().map(|u| u.machine().to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn uptime(host: &HostRoot) -> Option<Duration> {
    let text = host.read_string("/proc/uptime")?;
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some(Duration::from_secs_f64(secs))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CpuInfo {
    pub model: Option<String>,
    /// Núcleos lógicos (threads).
    pub logical: usize,
    /// Núcleos físicos, quando o /proc/cpuinfo informa.
    pub physical: Option<usize>,
}

pub fn parse_cpuinfo(text: &str) -> CpuInfo {
    let mut info = CpuInfo::default();
    let mut cores = std::collections::HashSet::new();
    let (mut phys_id, mut core_id) = (None, None);
    for line in text.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let (Some(p), Some(c)) = (phys_id.take(), core_id.take()) {
                cores.insert((p, c));
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match key.trim() {
            "processor" => info.logical += 1,
            "model name" if info.model.is_none() => info.model = Some(value.to_string()),
            "physical id" => phys_id = Some(value.to_string()),
            "core id" => core_id = Some(value.to_string()),
            _ => {}
        }
    }
    info.physical = (!cores.is_empty()).then_some(cores.len());
    info
}

pub fn cpu_info(host: &HostRoot) -> CpuInfo {
    parse_cpuinfo(&host.read_string("/proc/cpuinfo").unwrap_or_default())
}

// ---------------------------------------------------------------- discos

const REAL_FS: [&str; 12] = ["ext2", "ext3", "ext4", "xfs", "btrfs", "f2fs", "vfat", "exfat", "ntfs", "ntfs3", "zfs", "bcachefs"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    pub device: String,
    pub fs_type: String,
    pub mount_point: String,
    pub total: u64,
    pub used: u64,
    /// Livre para usuários comuns (sem o espaço reservado ao root).
    pub available: u64,
}

impl Disk {
    /// Fração usada como o `df` calcula: usado / (usado + disponível).
    pub fn usage_ratio(&self) -> f64 {
        let denom = self.used + self.available;
        if denom == 0 { 0.0 } else { self.used as f64 / denom as f64 }
    }
}

/// `/proc/self/mountinfo` escapa espaço, tab, \n e \ como octal (`\040`).
fn unescape_mount(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1..i + 4].iter().all(|b| (b'0'..=b'7').contains(b)) {
            let n = (bytes[i + 1] - b'0') * 64 + (bytes[i + 2] - b'0') * 8 + (bytes[i + 3] - b'0');
            out.push(n);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct Mount {
    device_id: String,
    source: String,
    fs_type: String,
    mount_point: String,
}

pub fn parse_mountinfo(text: &str) -> Vec<(String, String, String, String)> {
    parse_mounts(text).into_iter().map(|m| (m.device_id, m.source, m.fs_type, m.mount_point)).collect()
}

fn parse_mounts(text: &str) -> Vec<Mount> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let f: Vec<&str> = left.split(' ').collect();
        let r: Vec<&str> = right.split(' ').collect();
        if f.len() < 5 || r.len() < 2 {
            continue;
        }
        out.push(Mount {
            device_id: f[2].to_string(),
            source: unescape_mount(r[1]),
            fs_type: r[0].to_string(),
            mount_point: unescape_mount(f[4]),
        });
    }
    out
}

/// Filesystems reais montados (sem tmpfs, overlay, squashfs de snap…), um
/// por dispositivo, com o ponto de montagem mais curto.
pub fn read_disks(host: &HostRoot) -> Vec<Disk> {
    let text = host.read_string("/proc/self/mountinfo").unwrap_or_default();
    let mut by_device: HashMap<String, Mount> = HashMap::new();
    for m in parse_mounts(&text) {
        if !REAL_FS.contains(&m.fs_type.as_str()) {
            continue;
        }
        let keep = by_device.get(&m.device_id).is_none_or(|prev| m.mount_point.len() < prev.mount_point.len());
        if keep {
            by_device.insert(m.device_id.clone(), m);
        }
    }

    let mut disks: Vec<Disk> = by_device
        .into_values()
        .filter_map(|m| {
            let st = nix::sys::statvfs::statvfs(&host.local(&m.mount_point)).ok()?;
            let frag = st.fragment_size() as u64;
            let total = st.blocks() as u64 * frag;
            let free = st.blocks_free() as u64 * frag;
            Some(Disk {
                device: m.source,
                fs_type: m.fs_type,
                mount_point: m.mount_point,
                total,
                used: total.saturating_sub(free),
                available: st.blocks_available() as u64 * frag,
            })
        })
        .collect();
    disks.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    disks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_aspas_e_escapes() {
        let r = parse_os_release("PRETTY_NAME=\"Linux Mint 22.3\"\nID=linuxmint\nX='a\\$b'\nlower=no\n");
        assert_eq!(r["PRETTY_NAME"], "Linux Mint 22.3");
        assert_eq!(r["ID"], "linuxmint");
        assert_eq!(r["X"], "a$b");
        assert!(!r.contains_key("lower"));
    }

    #[test]
    fn meminfo_em_bytes() {
        let m = parse_meminfo(
            "MemTotal: 16000000 kB\nMemFree: 1000000 kB\nMemAvailable: 8000000 kB\nSwapTotal: 2000000 kB\nSwapFree: 1500000 kB\n",
        );
        assert_eq!(m.total, 16_000_000 * 1024);
        assert_eq!(m.used(), 8_000_000 * 1024);
        assert_eq!(m.swap_used(), 500_000 * 1024);
    }

    #[test]
    fn cpuinfo_modelo_e_nucleos() {
        let text = "processor\t: 0\nmodel name\t: Intel X\nphysical id\t: 0\ncore id\t: 0\n\n\
                    processor\t: 1\nmodel name\t: Intel X\nphysical id\t: 0\ncore id\t: 0\n\n\
                    processor\t: 2\nmodel name\t: Intel X\nphysical id\t: 0\ncore id\t: 1\n";
        let c = parse_cpuinfo(text);
        assert_eq!(c.model.as_deref(), Some("Intel X"));
        assert_eq!(c.logical, 3);
        assert_eq!(c.physical, Some(2));
    }

    #[test]
    fn mountinfo_com_escapes() {
        let text = "29 1 252:1 / / rw,relatime shared:1 - ext4 /dev/mapper/vgmint-root rw\n\
                    40 29 259:2 / /media/my\\040disk rw - vfat /dev/sdb1 rw\n\
                    50 29 0:5 / /run rw - tmpfs tmpfs rw\n";
        let m = parse_mountinfo(text);
        assert_eq!(m.len(), 3);
        assert_eq!(m[1].3, "/media/my disk");
        assert_eq!(m[0].0, "252:1");
    }
}
