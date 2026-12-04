//! Números e datas no formato do idioma: pt-BR (vírgula decimal, 2.327,
//! dd/mm/aaaa) ou en-US (ponto decimal, 2,327, mm/dd/yyyy).

use std::time::Duration;

pub fn decimal(v: f64, places: usize) -> String {
    decimal_in(v, places, cp_core::i18n::is_en())
}

fn decimal_in(v: f64, places: usize, en: bool) -> String {
    let s = format!("{v:.places$}");
    if en { s } else { s.replace('.', ",") }
}

/// Formato de data do glib: dd/mm/aaaa (pt-BR) ou mm/dd/yyyy (en-US).
pub fn date_pattern(with_time: bool, seconds: bool) -> &'static str {
    match (cp_core::i18n::is_en(), with_time, seconds) {
        (false, false, _) => "%d/%m/%Y",
        (false, true, false) => "%d/%m/%Y %H:%M",
        (false, true, true) => "%d/%m/%Y %H:%M:%S",
        (true, false, _) => "%m/%d/%Y",
        (true, true, false) => "%m/%d/%Y %H:%M",
        (true, true, true) => "%m/%d/%Y %H:%M:%S",
    }
}

/// "12,3%"; abaixo de 0,05 mostra "0%".
pub fn percent(v: f64) -> String {
    if v < 0.05 { "0%".into() } else { format!("{}%", decimal(v, 1)) }
}

fn scaled(mut v: f64, base: f64, units: &[&str]) -> (f64, usize) {
    let mut i = 0;
    while v >= base && i + 1 < units.len() {
        v /= base;
        i += 1;
    }
    (v, i)
}

/// Memória (base 1024, rótulos do Windows): "244,1 MB".
pub fn bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (v, i) = scaled(b as f64, 1024.0, &U);
    if i == 0 { format!("{b} B") } else { format!("{} {}", decimal(v, 1), U[i]) }
}

/// Capacidade de disco como o fabricante informa (base 1000): "128 GB".
pub fn capacity(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (v, i) = scaled(b as f64, 1000.0, &U);
    if v >= 100.0 || i == 0 { format!("{} {}", v.round(), U[i]) } else { format!("{} {}", decimal(v, 1), U[i]) }
}

/// Vazão de disco: "0 MB/s", "0,1 MB/s", "12,5 MB/s", "350 KB/s".
pub fn disk_rate(bps: f64) -> String {
    let mb = bps / (1024.0 * 1024.0);
    if mb >= 0.1 || bps < 1024.0 {
        format!("{} MB/s", if mb < 0.05 { "0".into() } else { decimal(mb, 1) })
    } else {
        format!("{} KB/s", (bps / 1024.0).round())
    }
}

/// Rede em bits por segundo: "0 Kbps", "8 Kbps", "1,2 Mbps".
pub fn net_rate(bytes_per_sec: f64) -> String {
    let bits = bytes_per_sec * 8.0;
    if bits < 1000.0 * 1000.0 {
        format!("{} Kbps", (bits / 1000.0).round())
    } else if bits < 1e9 {
        format!("{} Mbps", decimal(bits / 1e6, 1))
    } else {
        format!("{} Gbps", decimal(bits / 1e9, 1))
    }
}

/// "d:hh:mm:ss", como o "Tempo de atividade" do Windows.
pub fn uptime(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}:{:02}", s / 86400, s / 3600 % 24, s / 60 % 60, s % 60)
}

/// Data local "dd/mm/aaaa" (com hora se `with_time`).
pub fn date(t: std::time::SystemTime, with_time: bool) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    gtk::glib::DateTime::from_unix_local(secs)
        .and_then(|d| d.format(date_pattern(with_time, false)))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Milhar com ponto: 2327 → "2.327".
pub fn thousands(n: usize) -> String {
    thousands_in(n, cp_core::i18n::is_en())
}

fn thousands_in(n: usize, en: bool) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(if en { ',' } else { '.' });
        }
        out.push(c);
    }
    out
}

pub fn ghz(mhz: u32) -> String {
    format!("{} GHz", decimal(f64::from(mhz) / 1000.0, 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatos() {
        assert_eq!(percent(12.345), "12,3%");
        assert_eq!(percent(0.01), "0%");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(244 * 1024 * 1024 + 100 * 1024), "244,1 MB");
        assert_eq!(capacity(128_000_000_000), "128 GB");
        assert_eq!(capacity(1_500_000_000_000), "1,5 TB");
        assert_eq!(disk_rate(0.0), "0 MB/s");
        assert_eq!(disk_rate(300.0 * 1024.0), "0,3 MB/s");
        assert_eq!(disk_rate(50.0 * 1024.0), "50 KB/s");
        assert_eq!(net_rate(1000.0), "8 Kbps");
        assert_eq!(net_rate(150_000.0), "1,2 Mbps");
        assert_eq!(uptime(Duration::from_secs(90061)), "1:01:01:01");
        assert_eq!(ghz(934), "0,93 GHz");
        assert_eq!(thousands(2327), "2.327");
        assert_eq!(thousands(1234567), "1.234.567");
        assert_eq!(thousands(12), "12");
    }

    #[test]
    fn formatos_em_ingles() {
        assert_eq!(decimal_in(12.345, 1, true), "12.3");
        assert_eq!(thousands_in(1234567, true), "1,234,567");
    }
}
