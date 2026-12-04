//! Swap (partições, arquivos, zram) e memória comprimida (zram, zswap).

use crate::HostRoot;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwapDevice {
    pub name: String,
    /// `partition` / `file`.
    pub kind: String,
    pub size: u64,
    pub used: u64,
    pub priority: i32,
}

/// Disco em RAM comprimido (`/sys/block/zramN`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zram {
    pub name: String,
    pub algorithm: Option<String>,
    /// Tamanho máximo (descomprimido).
    pub disksize: u64,
    /// Dados guardados, antes da compressão.
    pub original: u64,
    pub compressed: u64,
    /// RAM realmente usada (comprimido + metadados).
    pub mem_used: u64,
}

impl Zram {
    pub fn ratio(&self) -> Option<f64> {
        (self.compressed > 0).then(|| self.original as f64 / self.compressed as f64)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zswap {
    pub enabled: bool,
    pub compressor: Option<String>,
    /// RAM do pool comprimido.
    pub pool: u64,
    /// Dados guardados, antes da compressão.
    pub stored: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwapInfo {
    pub devices: Vec<SwapDevice>,
    pub zram: Vec<Zram>,
    pub zswap: Option<Zswap>,
}

pub fn parse_swaps(text: &str) -> Vec<SwapDevice> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 5 {
                return None;
            }
            Some(SwapDevice {
                name: f[0].replace("\\040", " "),
                kind: f[1].to_string(),
                size: f[2].parse::<u64>().ok()? * 1024,
                used: f[3].parse::<u64>().ok()? * 1024,
                priority: f[4].parse().unwrap_or(0),
            })
        })
        .collect()
}

/// `lzo-rle lzo [zstd] lz4` → `zstd`.
fn selected(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|w| w.strip_prefix('[')?.strip_suffix(']').map(str::to_string))
}

fn meminfo_kb(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
        .map_or(0, |v| v * 1024)
}

pub fn read(host: &HostRoot) -> SwapInfo {
    let devices = parse_swaps(&host.read_string("/proc/swaps").unwrap_or_default());
    let mut names: Vec<String> = host.read_dir("/sys/block").into_iter().map(|e| e.name).filter(|n| n.starts_with("zram")).collect();
    names.sort();
    let zram = names
        .into_iter()
        .filter_map(|n| {
            let base = format!("/sys/block/{n}");
            let disksize: u64 = host.read_string(&format!("{base}/disksize"))?.trim().parse().ok()?;
            if disksize == 0 {
                return None; // não configurado
            }
            let mm: Vec<u64> = host
                .read_string(&format!("{base}/mm_stat"))
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            let at = |i: usize| mm.get(i).copied().unwrap_or(0);
            Some(Zram {
                algorithm: host.read_string(&format!("{base}/comp_algorithm")).and_then(|t| selected(&t)),
                disksize,
                original: at(0),
                compressed: at(1),
                mem_used: at(2),
                name: n,
            })
        })
        .collect();
    let zswap = host.read_string("/sys/module/zswap/parameters/enabled").map(|e| {
        let mem = host.read_string("/proc/meminfo").unwrap_or_default();
        Zswap {
            enabled: matches!(e.trim(), "Y" | "1"),
            compressor: host.read_string("/sys/module/zswap/parameters/compressor").map(|c| c.trim().to_string()),
            pool: meminfo_kb(&mem, "Zswap"),
            stored: meminfo_kb(&mem, "Zswapped"),
        }
    });
    SwapInfo { devices, zram, zswap }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_zram_e_zswap() {
        let dir = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p.trim_start_matches('/'));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w(
            "/proc/swaps",
            "Filename\tType\tSize\tUsed\tPriority\n/dev/dm-2   partition\t2002940\t0\t-1\n/dev/zram0  partition\t5062224\t909260\t100\n",
        );
        w("/sys/block/zram0/disksize", "5183721472\n");
        w("/sys/block/zram0/mm_stat", "895770624 225436602 236945408 0 243736576 1924 1797 1528 2858\n");
        w("/sys/block/zram0/comp_algorithm", "lzo-rle lzo lz4 [zstd] deflate\n");
        w("/sys/block/zram1/disksize", "0\n");
        w("/sys/module/zswap/parameters/enabled", "N\n");
        w("/sys/module/zswap/parameters/compressor", "lzo\n");
        w("/proc/meminfo", "MemTotal: 1 kB\nZswap: 0 kB\nZswapped: 0 kB\n");
        let s = read(&HostRoot::new(dir.path()));
        assert_eq!(s.devices.len(), 2);
        assert_eq!((s.devices[1].used, s.devices[1].priority), (909260 * 1024, 100));
        assert_eq!(s.zram.len(), 1);
        let z = &s.zram[0];
        assert_eq!((z.algorithm.as_deref(), z.original, z.mem_used), (Some("zstd"), 895770624, 236945408));
        assert!((z.ratio().unwrap() - 3.97).abs() < 0.01);
        let zs = s.zswap.unwrap();
        assert!(!zs.enabled && zs.compressor.as_deref() == Some("lzo"));
    }
}
