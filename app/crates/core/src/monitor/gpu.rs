//! Uso da GPU sem root, pelo `/sys`:
//! - Intel (i915): tempo em repouso (RC6) → uso = 100% − % do tempo em RC6;
//!   frequência atual/máxima em `gt_act_freq_mhz` / `gt_max_freq_mhz`.
//! - Intel (xe): o mesmo, em `device/tile0/gt0/gtidle/idle_residency_ms`.
//! - AMD (amdgpu): `device/gpu_busy_percent` e VRAM (`mem_info_vram_*`).
//! - NVIDIA: `nvidia-smi`, se estiver instalado.

use std::collections::HashMap;
use std::time::Instant;

use crate::HostRoot;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuSample {
    /// "card1".
    pub card: String,
    /// Nome do modelo (pci.ids) ou o id PCI.
    pub name: String,
    pub driver: String,
    /// "8086:9a49".
    pub pci_id: String,
    /// % de uso; `None` quando o driver não informa.
    pub busy: Option<f32>,
    pub freq_mhz: Option<u32>,
    pub max_freq_mhz: Option<u32>,
    /// Memória dedicada (GPUs com VRAM própria).
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
}

#[derive(Default)]
pub struct GpuState {
    /// card → (residência em repouso em ms, instante da leitura).
    prev_idle: HashMap<String, (u64, Instant)>,
    names: HashMap<String, String>,
}

fn num<T: std::str::FromStr>(host: &HostRoot, path: &str) -> Option<T> {
    host.read_string(path)?.trim().parse().ok()
}

/// Nome do modelo no banco pci.ids (pacote hwdata/pciutils).
fn pci_name(host: &HostRoot, vendor: &str, device: &str) -> Option<String> {
    let db = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"].iter().find_map(|p| host.read_string(p))?;
    lookup_pci(&db, vendor, device)
}

pub fn lookup_pci(db: &str, vendor: &str, device: &str) -> Option<String> {
    let mut vendor_name = None;
    for line in db.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if vendor_name.is_some() {
                break; // passou do fabricante sem achar o modelo
            }
            if let Some(rest) = line.strip_prefix(vendor) {
                vendor_name = Some(rest.trim().to_string());
            }
        } else if vendor_name.is_some()
            && !line.starts_with("\t\t")
            && let Some(rest) = line.trim_start_matches('\t').strip_prefix(device)
        {
            let model = rest.trim();
            // "TigerLake-LP GT2 [Iris Xe Graphics]" → "Intel Iris Xe Graphics"
            let short = model.rfind('[').and_then(|i| model[i + 1..].strip_suffix(']')).unwrap_or(model);
            let brand = match vendor {
                "8086" => "Intel",
                "1002" => "AMD",
                "10de" => "NVIDIA",
                _ => vendor_name.as_deref().unwrap_or(""),
            };
            return Some(format!("{brand} {short}").trim().to_string());
        }
    }
    None
}

/// Placas de vídeo: /sys/class/drm/cardN (sem os conectores cardN-HDMI…).
fn cards(host: &HostRoot) -> Vec<String> {
    let mut v: Vec<String> = host
        .read_dir("/sys/class/drm")
        .into_iter()
        .map(|e| e.name)
        .filter(|n| n.strip_prefix("card").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())))
        .collect();
    v.sort();
    v
}

impl GpuState {
    pub fn read(&mut self, host: &HostRoot) -> Vec<GpuSample> {
        let mut out = Vec::new();
        let mut nvidia = false;
        for card in cards(host) {
            let base = format!("/sys/class/drm/{card}");
            let dev = format!("{base}/device");
            let driver = std::fs::read_link(host.local(&format!("{dev}/driver")))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let hex = |f: &str| host.read_string(&format!("{dev}/{f}")).map(|s| s.trim().trim_start_matches("0x").to_string()).unwrap_or_default();
            let (vendor, device) = (hex("vendor"), hex("device"));
            let pci_id = format!("{vendor}:{device}");
            let name = self
                .names
                .entry(card.clone())
                .or_insert_with(|| pci_name(host, &vendor, &device).unwrap_or_else(|| format!("GPU {pci_id}")))
                .clone();
            let mut s = GpuSample { card: card.clone(), name, driver: driver.clone(), pci_id, ..Default::default() };
            match driver.as_str() {
                "i915" | "xe" => {
                    let idle_path = if driver == "i915" {
                        format!("{base}/gt/gt0/rc6_residency_ms")
                    } else {
                        format!("{dev}/tile0/gt0/gtidle/idle_residency_ms")
                    };
                    if let Some(idle) = num::<u64>(host, &idle_path) {
                        let now = Instant::now();
                        if let Some((prev, at)) = self.prev_idle.insert(card.clone(), (idle, now)) {
                            let ms = now.duration_since(at).as_secs_f64() * 1000.0;
                            if ms > 0.0 {
                                let idle_pct = idle.saturating_sub(prev) as f64 / ms * 100.0;
                                s.busy = Some((100.0 - idle_pct).clamp(0.0, 100.0) as f32);
                            }
                        }
                    }
                    if driver == "i915" {
                        s.freq_mhz = num(host, &format!("{base}/gt_act_freq_mhz"));
                        s.max_freq_mhz = num(host, &format!("{base}/gt_max_freq_mhz"));
                    } else {
                        s.freq_mhz = num(host, &format!("{dev}/tile0/gt0/freq0/act_freq"));
                        s.max_freq_mhz = num(host, &format!("{dev}/tile0/gt0/freq0/max_freq"));
                    }
                }
                "amdgpu" | "radeon" => {
                    s.busy = num::<f32>(host, &format!("{dev}/gpu_busy_percent"));
                    s.vram_used = num(host, &format!("{dev}/mem_info_vram_used"));
                    s.vram_total = num(host, &format!("{dev}/mem_info_vram_total"));
                    // pp_dpm_sclk: "1: 1100Mhz *" (linha com * = atual)
                    if let Some(t) = host.read_string(&format!("{dev}/pp_dpm_sclk")) {
                        let mhz = |l: &str| l.split_whitespace().nth(1)?.trim_end_matches("Mhz").parse::<u32>().ok();
                        s.freq_mhz = t.lines().find(|l| l.ends_with('*')).and_then(mhz);
                        s.max_freq_mhz = t.lines().filter_map(mhz).max();
                    }
                }
                "nvidia" => nvidia = true,
                _ => {}
            }
            out.push(s);
        }
        if nvidia && let Some(rows) = nvidia_smi() {
            for (s, row) in out.iter_mut().filter(|s| s.driver == "nvidia").zip(rows) {
                s.busy = row.0;
                s.vram_used = row.1;
                s.vram_total = row.2;
                s.freq_mhz = row.3;
                s.max_freq_mhz = row.4;
            }
        }
        out
    }
}

type SmiRow = (Option<f32>, Option<u64>, Option<u64>, Option<u32>, Option<u32>);

/// `nvidia-smi` (uma linha por placa): uso %, memória usada/total (MiB), clock atual/máx.
fn nvidia_smi() -> Option<Vec<SmiRow>> {
    let out = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu,memory.used,memory.total,clocks.gr,clocks.max.gr", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    out.status.success().then(|| parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout)))
}

pub fn parse_nvidia_smi(text: &str) -> Vec<SmiRow> {
    text.lines()
        .map(|l| {
            let f: Vec<&str> = l.split(',').map(str::trim).collect();
            let get = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
            let mib = |i: usize| get(i).map(|v| (v * 1024.0 * 1024.0) as u64);
            (get(0).map(|v| v as f32), mib(1), mib(2), get(3).map(|v| v as u32), get(4).map(|v| v as u32))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_pelo_pci_ids() {
        let db = "# x\n10de  NVIDIA Corporation\n\t1234  GA106 [GeForce RTX 3060]\n8086  Intel Corporation\n\t9a40  Outro\n\t9a49  TigerLake-LP GT2 [Iris Xe Graphics]\n\t\t1025 1234  Sub\n";
        assert_eq!(lookup_pci(db, "8086", "9a49").as_deref(), Some("Intel Iris Xe Graphics"));
        assert_eq!(lookup_pci(db, "10de", "1234").as_deref(), Some("NVIDIA GeForce RTX 3060"));
        assert_eq!(lookup_pci(db, "8086", "ffff"), None);
    }

    #[test]
    fn le_nvidia_smi() {
        let rows = parse_nvidia_smi("37, 1024, 8192, 1500, 1900\n");
        assert_eq!(rows, vec![(Some(37.0), Some(1 << 30), Some(8 << 30), Some(1500), Some(1900))]);
    }
}
