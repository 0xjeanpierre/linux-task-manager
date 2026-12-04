//! Uso de CPU a partir de `/proc/stat`.

use crate::HostRoot;

/// Contadores acumulados (em jiffies) de uma CPU ou do total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    pub idle: u64,
}

impl CpuTimes {
    /// % ocupado entre duas leituras (0–100).
    pub fn usage_since(&self, prev: &CpuTimes) -> f32 {
        let total = self.total.saturating_sub(prev.total);
        if total == 0 {
            return 0.0;
        }
        let idle = self.idle.saturating_sub(prev.idle);
        ((1.0 - idle as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub all: CpuTimes,
    pub cores: Vec<CpuTimes>,
}

fn parse_times(fields: &[&str]) -> CpuTimes {
    // user nice system idle iowait irq softirq steal (guest já está em user)
    let n: Vec<u64> = fields.iter().take(8).map(|f| f.parse().unwrap_or(0)).collect();
    let get = |i: usize| n.get(i).copied().unwrap_or(0);
    CpuTimes { total: n.iter().sum(), idle: get(3) + get(4) }
}

pub fn parse_stat(text: &str) -> Stat {
    let mut stat = Stat::default();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else { continue };
        if !label.starts_with("cpu") {
            continue;
        }
        let fields: Vec<&str> = parts.collect();
        if label == "cpu" {
            stat.all = parse_times(&fields);
        } else {
            stat.cores.push(parse_times(&fields));
        }
    }
    stat
}

/// Frequência média atual em MHz (cpufreq), se o kernel expõe.
pub fn current_freq_mhz(host: &HostRoot, cores: usize) -> Option<u32> {
    let khz: Vec<u64> = (0..cores)
        .filter_map(|i| host.read_string(&format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")))
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    (!khz.is_empty()).then(|| (khz.iter().sum::<u64>() / khz.len() as u64 / 1000) as u32)
}

/// Frequência máxima em MHz.
pub fn max_freq_mhz(host: &HostRoot) -> Option<u32> {
    host.read_string("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
        .and_then(|t| t.trim().parse::<u64>().ok())
        .map(|khz| (khz / 1000) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uso_entre_duas_leituras() {
        let a = parse_stat("cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\nintr 1\n");
        let b = parse_stat("cpu  200 0 200 1400 200 0 0 0 0 0\ncpu0 150 0 50 400 0 0 0 0\ncpu1 50 0 150 1000 200 0 0 0\n");
        assert_eq!(a.cores.len(), 2);
        // total +1000, ocioso (idle+iowait) +800 → 20%
        assert!((b.all.usage_since(&a.all) - 20.0).abs() < 0.01);
        assert!((b.cores[0].usage_since(&a.cores[0]) - 100.0).abs() < 0.01);
        assert_eq!(a.all.usage_since(&a.all), 0.0);
    }
}
