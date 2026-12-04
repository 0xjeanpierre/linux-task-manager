//! Discos físicos (`/sys/block`) e vazão (`/proc/diskstats`).

use std::collections::HashMap;

use crate::HostRoot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskCounters {
    pub sectors_read: u64,
    pub sectors_written: u64,
    /// Milissegundos com I/O em andamento (para "% tempo ativo").
    pub io_ms: u64,
}

pub fn parse_diskstats(text: &str) -> HashMap<String, DiskCounters> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 13 {
            continue;
        }
        let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
        out.insert(f[2].to_string(), DiskCounters { sectors_read: n(5), sectors_written: n(9), io_ms: n(12) });
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDevice {
    pub name: String,
    pub model: Option<String>,
    /// HD (true) ou SSD/NVMe (false).
    pub rotational: bool,
    pub removable: bool,
    pub size: u64,
}

/// Discos inteiros, sem partições, loop, ram/zram e device-mapper.
pub fn block_devices(host: &HostRoot) -> Vec<BlockDevice> {
    host.read_dir("/sys/block")
        .into_iter()
        .map(|e| e.name)
        .filter(|n| !["loop", "ram", "zram", "dm-", "sr", "md", "fd"].iter().any(|p| n.starts_with(p)))
        .filter_map(|name| {
            let read = |f: &str| host.read_string(&format!("/sys/block/{name}/{f}")).map(|t| t.trim().to_string());
            let size = read("size")?.parse::<u64>().ok()? * 512;
            if size == 0 {
                return None;
            }
            Some(BlockDevice {
                model: read("device/model").filter(|m| !m.is_empty()),
                rotational: read("queue/rotational").as_deref() == Some("1"),
                removable: read("removable").as_deref() == Some("1"),
                size,
                name,
            })
        })
        .collect()
}

/// Disco físico ao qual um dispositivo de bloco pertence: partição → disco,
/// device-mapper (LVM, LUKS) → discos por baixo (`slaves`).
pub fn parent_disks(host: &HostRoot, name: &str) -> Vec<String> {
    fn walk(host: &HostRoot, name: &str, depth: usize, out: &mut Vec<String>) {
        if depth > 8 {
            return;
        }
        if host.exists(&format!("/sys/block/{name}")) {
            let slaves = host.read_dir(&format!("/sys/block/{name}/slaves"));
            if slaves.is_empty() {
                if !out.iter().any(|d| d == name) {
                    out.push(name.to_string());
                }
            } else {
                for s in slaves {
                    walk(host, &s.name, depth + 1, out);
                }
            }
            return;
        }
        // partição: /sys/class/block/<parte> aponta para .../<disco>/<parte>
        let Ok(real) = std::fs::canonicalize(host.local(&format!("/sys/class/block/{name}"))) else { return };
        if let Some(parent) = real.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
            walk(host, parent, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(host, name, 0, &mut out);
    out
}

/// Nome do dispositivo de bloco de um caminho de `/dev` (segue
/// `/dev/mapper/x` → `dm-0`).
pub fn block_name(host: &HostRoot, dev_path: &str) -> Option<String> {
    let real = std::fs::canonicalize(host.local(dev_path)).ok()?;
    real.file_name()?.to_str().map(str::to_string)
}

/// Disco físico → pontos de montagem que estão nele.
pub fn mounts_by_disk(host: &HostRoot, disks: &[crate::system::Disk]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for d in disks {
        let Some(name) = block_name(host, &d.device) else { continue };
        for disk in parent_disks(host, &name) {
            out.entry(disk).or_default().push(d.mount_point.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diskstats() {
        let d =
            parse_diskstats(" 259       0 nvme0n1 100 0 2048 50 200 0 4096 80 0 900 130 0 0 0 0\n   7  0 loop0 1 0 2 0 0 0 0 0 0 0 0\n");
        assert_eq!(d["nvme0n1"], DiskCounters { sectors_read: 2048, sectors_written: 4096, io_ms: 900 });
        assert!(d.contains_key("loop0"));
    }

    #[test]
    fn particao_e_lvm_ate_o_disco() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let mk = |p: &str| std::fs::create_dir_all(r.join(p)).unwrap();
        mk("sys/devices/pci/nvme0n1/nvme0n1p3");
        mk("sys/block/dm-0/slaves/nvme0n1p3");
        mk("sys/class/block");
        std::os::unix::fs::symlink(r.join("sys/devices/pci/nvme0n1"), r.join("sys/block/nvme0n1")).unwrap();
        std::os::unix::fs::symlink(r.join("sys/devices/pci/nvme0n1/nvme0n1p3"), r.join("sys/class/block/nvme0n1p3")).unwrap();
        let host = HostRoot::new(r);
        assert_eq!(parent_disks(&host, "dm-0"), vec!["nvme0n1"]);
        assert_eq!(parent_disks(&host, "nvme0n1p3"), vec!["nvme0n1"]);
        assert_eq!(parent_disks(&host, "nvme0n1"), vec!["nvme0n1"]);
        assert!(parent_disks(&host, "sumiu").is_empty());
    }
}
