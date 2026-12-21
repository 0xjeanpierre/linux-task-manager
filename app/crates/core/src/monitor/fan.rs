//! Rotação das ventoinhas (`/sys/class/hwmon/*/fan*_input`, em RPM).
//!
//! Só aparece quando o driver da placa ou do notebook expõe a ventoinha
//! (thinkpad, dell_smm, asus, nct6775, it87…). Em muitos notebooks o
//! controlador embarcado (EC) gira a ventoinha sem contar nada ao Linux: aí a
//! lista fica vazia.

use std::collections::HashSet;

use super::temp::chip_title;
use crate::HostRoot;

const HWMON: &str = "/sys/class/hwmon";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fan {
    /// Caminho do `fanN_input` (identifica a ventoinha entre amostras).
    pub id: String,
    /// Chip (nome amigável, como na Temperatura: "Notebook", "Placa-mãe"…).
    pub chip: String,
    pub label: String,
    pub rpm: u32,
}

/// Todas as ventoinhas que o kernel informa, paradas inclusive.
pub fn read_all(host: &HostRoot) -> Vec<Fan> {
    let mut dirs: Vec<(u32, String)> =
        host.read_dir(HWMON).into_iter().filter_map(|e| Some((e.name.strip_prefix("hwmon")?.parse().ok()?, e.name))).collect();
    dirs.sort();
    let mut fans = Vec::new();
    for (_, d) in dirs {
        let base = format!("{HWMON}/{d}");
        let mut inputs: Vec<u32> =
            host.read_dir(&base).into_iter().filter_map(|e| e.name.strip_prefix("fan")?.strip_suffix("_input")?.parse().ok()).collect();
        if inputs.is_empty() {
            continue;
        }
        inputs.sort_unstable();
        let name = host.read_string(&format!("{base}/name")).map(|n| n.trim().to_string()).unwrap_or_else(|| d.clone());
        let chip = chip_title(&name);
        for i in inputs {
            let id = format!("{base}/fan{i}_input");
            // RPM absurdos (sensor desligado devolve 65535 em alguns chips)
            let Some(rpm) = host.read_string(&id).and_then(|t| t.trim().parse::<u32>().ok()).filter(|r| *r < 30_000) else { continue };
            let label = host
                .read_string(&format!("{base}/fan{i}_label"))
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| tf!("Ventoinha {i}", "Fan {i}"));
            fans.push(Fan { id, chip: chip.clone(), label, rpm });
        }
    }
    fans
}

/// Lembra as ventoinhas que já giraram: placas-mãe listam conectores vazios
/// (sempre 0 RPM), que ficam de fora; uma ventoinha de verdade que parou
/// continua na lista, com 0 RPM.
#[derive(Default)]
pub struct FanState {
    spun: HashSet<String>,
}

impl FanState {
    pub fn read(&mut self, host: &HostRoot) -> Vec<Fan> {
        let mut fans = read_all(host);
        for f in fans.iter().filter(|f| f.rpm > 0) {
            self.spun.insert(f.id.clone());
        }
        fans.retain(|f| self.spun.contains(&f.id));
        fans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_ventoinhas_e_ignora_conectores_vazios() {
        let dir = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p.trim_start_matches('/'));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("/sys/class/hwmon/hwmon0/name", "coretemp\n");
        w("/sys/class/hwmon/hwmon0/temp1_input", "50000\n");
        w("/sys/class/hwmon/hwmon2/name", "thinkpad\n");
        w("/sys/class/hwmon/hwmon2/fan1_input", "2300\n");
        w("/sys/class/hwmon/hwmon3/name", "nct6775\n");
        w("/sys/class/hwmon/hwmon3/fan1_input", "0\n"); // conector vazio
        w("/sys/class/hwmon/hwmon3/fan2_input", "850\n");
        w("/sys/class/hwmon/hwmon3/fan2_label", "CPU Fan\n");
        w("/sys/class/hwmon/hwmon3/fan3_input", "65535\n"); // leitura inválida
        let host = HostRoot::new(dir.path());
        let mut state = FanState::default();
        let got: Vec<(String, String, u32)> = state.read(&host).into_iter().map(|f| (f.chip, f.label, f.rpm)).collect();
        assert_eq!(
            got,
            [("Notebook".into(), "Ventoinha 1".into(), 2300), ("Placa-mãe".into(), "CPU Fan".into(), 850)]
        );
        // a do notebook parou: continua na lista, com 0 RPM
        w("/sys/class/hwmon/hwmon2/fan1_input", "0\n");
        let rpms: Vec<u32> = state.read(&host).into_iter().map(|f| f.rpm).collect();
        assert_eq!(rpms, [0, 850]);
        assert_eq!(read_all(&host).len(), 3);
    }
}
