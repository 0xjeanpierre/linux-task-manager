//! Temperaturas dos sensores do kernel (`/sys/class/hwmon`): CPU, SSD NVMe,
//! placa (ACPI), GPU, Wi-Fi…

use crate::HostRoot;

const HWMON: &str = "/sys/class/hwmon";

#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    pub label: String,
    pub celsius: f64,
    /// Temperatura crítica informada pelo chip, se for plausível.
    pub crit: Option<f64>,
}

/// Um chip de sensores (ex.: `coretemp` = CPU, `nvme` = SSD).
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Nome do driver (`coretemp`, `nvme`, `acpitz`…).
    pub name: String,
    /// Nome amigável ("CPU", "SSD NVMe"…), único na lista.
    pub title: String,
    /// Leitura principal: pacote da CPU, "Composite" do NVMe, ou a maior.
    pub main: f64,
    pub crit: Option<f64>,
    pub sensors: Vec<Sensor>,
}

pub fn chip_title(name: &str) -> String {
    let t = match name {
        "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" | "cpu-thermal" => "CPU",
        "nvme" => "SSD NVMe",
        "drivetemp" => t!("Disco", "Disk"),
        "acpitz" => t!("Placa (ACPI)", "Board (ACPI)"),
        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => "GPU",
        "thinkpad" | "dell_smm" | "asus" | "hp" => "Notebook",
        n if n.starts_with("iwlwifi") || n.starts_with("ath") || n.starts_with("mt7") => "Wi-Fi",
        n if n.starts_with("pch_") => "Chipset",
        n if n.starts_with("nct") || n.starts_with("it87") => t!("Placa-mãe", "Motherboard"),
        n => return n.to_string(),
    };
    t.to_string()
}

/// Milésimos de grau → °C, descartando leituras sem sentido.
fn millideg(text: &str) -> Option<f64> {
    let v = text.trim().parse::<i64>().ok()? as f64 / 1000.0;
    (-40.0..=150.0).contains(&v).then_some(v)
}

fn main_reading(name: &str, sensors: &[Sensor]) -> (f64, Option<f64>) {
    let preferred = ["Package id 0", "Tctl", "Tdie", "Composite", "edge"];
    let s = sensors
        .iter()
        .find(|s| preferred.contains(&s.label.as_str()))
        .or_else(|| if name == "nvme" { sensors.first() } else { None })
        .or_else(|| sensors.iter().max_by(|a, b| a.celsius.total_cmp(&b.celsius)));
    s.map_or((0.0, None), |s| (s.celsius, s.crit))
}

pub fn read(host: &HostRoot) -> Vec<Chip> {
    let mut dirs: Vec<(u32, String)> =
        host.read_dir(HWMON).into_iter().filter_map(|e| Some((e.name.strip_prefix("hwmon")?.parse().ok()?, e.name))).collect();
    dirs.sort();
    let mut chips: Vec<Chip> = Vec::new();
    for (_, d) in dirs {
        let base = format!("{HWMON}/{d}");
        let name = host.read_string(&format!("{base}/name")).map(|n| n.trim().to_string()).unwrap_or_else(|| d.clone());
        let mut inputs: Vec<u32> =
            host.read_dir(&base).into_iter().filter_map(|e| e.name.strip_prefix("temp")?.strip_suffix("_input")?.parse().ok()).collect();
        inputs.sort_unstable();
        let mut sensors = Vec::new();
        for i in inputs {
            let Some(c) = host.read_string(&format!("{base}/temp{i}_input")).and_then(|t| millideg(&t)) else { continue };
            let label = host
                .read_string(&format!("{base}/temp{i}_label"))
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| format!("Sensor {i}"));
            let crit = host.read_string(&format!("{base}/temp{i}_crit")).and_then(|t| millideg(&t)).filter(|c| *c > 0.0);
            sensors.push(Sensor { label, celsius: c, crit });
        }
        if sensors.is_empty() {
            continue;
        }
        let (main, crit) = main_reading(&name, &sensors);
        let mut title = chip_title(&name);
        let same = chips.iter().filter(|c| c.title == title || c.title.starts_with(&format!("{title} "))).count();
        if same > 0 {
            title = format!("{title} {}", same + 1);
        }
        chips.push(Chip { name, title, main, crit, sensors });
    }
    // CPU primeiro (é a linha cheia do gráfico), depois GPU, discos e o resto
    let rank = |t: &str| match t.split(' ').next().unwrap_or(t) {
        "CPU" => 0,
        "GPU" => 1,
        "SSD" | "Disco" | "Disk" => 2,
        _ => 3,
    };
    chips.sort_by_key(|c| rank(&c.title));
    chips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_chips_e_escolhe_a_leitura_principal() {
        let dir = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let p = dir.path().join(p.trim_start_matches('/'));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("/sys/class/hwmon/hwmon0/name", "ACAD\n");
        w("/sys/class/hwmon/hwmon4/name", "coretemp\n");
        w("/sys/class/hwmon/hwmon4/temp1_input", "66000\n");
        w("/sys/class/hwmon/hwmon4/temp1_label", "Package id 0\n");
        w("/sys/class/hwmon/hwmon4/temp1_crit", "100000\n");
        w("/sys/class/hwmon/hwmon4/temp2_input", "70000\n");
        w("/sys/class/hwmon/hwmon4/temp2_label", "Core 0\n");
        w("/sys/class/hwmon/hwmon3/name", "nvme\n");
        w("/sys/class/hwmon/hwmon3/temp1_input", "57850\n");
        w("/sys/class/hwmon/hwmon3/temp1_label", "Composite\n");
        w("/sys/class/hwmon/hwmon3/temp2_input", "65261850\n"); // absurdo: ignorado
        w("/sys/class/hwmon/hwmon5/name", "iwlwifi_1\n");
        w("/sys/class/hwmon/hwmon5/temp1_input", "");
        w("/sys/class/hwmon/hwmon6/name", "nvme\n");
        w("/sys/class/hwmon/hwmon6/temp1_input", "40000\n");
        let chips = read(&HostRoot::new(dir.path()));
        let t: Vec<(&str, f64)> = chips.iter().map(|c| (c.title.as_str(), c.main)).collect();
        assert_eq!(t, [("CPU", 66.0), ("SSD NVMe", 57.85), ("SSD NVMe 2", 40.0)]);
        assert_eq!(chips[0].crit, Some(100.0));
        assert_eq!(chips[1].sensors.len(), 1);
        assert_eq!(chips[2].sensors[0].label, "Sensor 1");
    }
}
