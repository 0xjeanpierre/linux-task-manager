//! Dados SMART do disco pelo UDisks2 (D-Bus do sistema), sem pedir senha:
//! número de série, firmware, horas ligado e quantas vezes foi ligado.
//! Funciona com discos SATA (Drive.Ata) e NVMe (NVMe.Controller).

use gtk::{gio, glib};
use glib::prelude::*;

const UDISKS: &str = "org.freedesktop.UDisks2";
const TIMEOUT_MS: i32 = 800;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Smart {
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    /// Modo de transferência: "SATA/600", "PCIe 3.0 x4", "USB 3.0 (5 Gbps)".
    pub transfer_mode: Option<String>,
}

fn get(conn: &gio::DBusConnection, path: &str, iface: &str, prop: &str) -> Option<glib::Variant> {
    let reply = conn
        .call_sync(
            Some(UDISKS),
            path,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(iface, prop).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
            gio::Cancellable::NONE,
        )
        .ok()?;
    // (v) → v → valor
    reply.child_value(0).as_variant()
}

fn call(conn: &gio::DBusConnection, path: &str, iface: &str, method: &str) -> Option<glib::Variant> {
    let opts = glib::VariantDict::new(None).end();
    conn.call_sync(
        Some(UDISKS),
        path,
        iface,
        method,
        Some(&glib::Variant::tuple_from_iter([opts])),
        None,
        gio::DBusCallFlags::NONE,
        TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .ok()
    .map(|r| r.child_value(0))
}

fn text(v: Option<glib::Variant>) -> Option<String> {
    v.and_then(|v| v.get::<String>()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Lê o SMART de `/dev/<device>` (ex.: "sda", "nvme0n1"). Bloqueante (D-Bus
/// síncrono com timeout curto); `None` se o UDisks2 não conhece o disco.
pub fn read(device: &str) -> Option<Smart> {
    let mut s = read_udisks(device).unwrap_or_default();
    s.transfer_mode = transfer_mode(device);
    (s != Smart::default()).then_some(s)
}

fn read_udisks(device: &str) -> Option<Smart> {
    let conn = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let block = format!("/org/freedesktop/UDisks2/block_devices/{device}");
    let drive = get(&conn, &block, "org.freedesktop.UDisks2.Block", "Drive")?.str().map(str::to_string)?;
    if drive == "/" {
        return None;
    }
    let mut s = Smart {
        serial: text(get(&conn, &drive, "org.freedesktop.UDisks2.Drive", "Serial")),
        firmware: text(get(&conn, &drive, "org.freedesktop.UDisks2.Drive", "Revision")),
        ..Default::default()
    };

    const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
    const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";
    if let Some(secs) = get(&conn, &drive, ATA, "SmartPowerOnSeconds").and_then(|v| v.get::<u64>()) {
        s.power_on_hours = (secs > 0).then_some(secs / 3600);
        // a(ysqiiixia{sv}): id, nome, flags, valor, pior, limite, valor real, unidade, extras
        if let Some(attrs) = call(&conn, &drive, ATA, "SmartGetAttributes") {
            for a in attrs.iter() {
                let id = a.child_value(0).get::<u8>();
                let name = a.child_value(1).get::<String>().unwrap_or_default();
                if id == Some(12) || name == "power-cycle-count" {
                    s.power_cycles = a.child_value(6).get::<i64>().and_then(|n| u64::try_from(n).ok());
                }
            }
        }
    } else if let Some(hours) = get(&conn, &drive, NVME, "SmartPowerOnHours").and_then(|v| v.get::<u64>()) {
        s.power_on_hours = Some(hours);
        if let Some(attrs) = call(&conn, &drive, NVME, "SmartGetAttributes") {
            s.power_cycles = glib::VariantDict::new(Some(&attrs)).lookup::<u64>("power_cycles").ok().flatten();
        }
    }
    Some(s)
}

fn sysfs(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s != "<unknown>")
}

/// Geração do PCIe pela velocidade do link ("8.0 GT/s PCIe" → "3.0").
fn pcie_gen(speed: &str) -> Option<&'static str> {
    let gts: f64 = speed.split_whitespace().next()?.parse().ok()?;
    Some(match gts {
        x if x < 3.0 => "1.0",
        x if x < 6.0 => "2.0",
        x if x < 10.0 => "3.0",
        x if x < 20.0 => "4.0",
        x if x < 40.0 => "5.0",
        _ => "6.0",
    })
}

/// "6.0 Gbps" → "SATA/600".
fn sata_mode(spd: &str) -> Option<String> {
    let gbps: f64 = spd.split_whitespace().next()?.parse().ok()?;
    Some(format!("SATA/{}", (gbps * 100.0).round() as u32))
}

/// Modo de transferência pelo /sys (sem root). Mostra "atual | máximo"
/// quando o máximo é diferente do atual (como o CrystalDiskInfo).
pub fn transfer_mode(device: &str) -> Option<String> {
    use std::path::Path;
    let dev = std::fs::canonicalize(Path::new("/sys/block").join(device).join("device")).ok()?;
    if device.starts_with("nvme") {
        let pci = dev.join("device");
        let link = |speed: &str, width: &str| -> Option<String> {
            let pcie = pcie_gen(&sysfs(&pci.join(speed))?)?;
            Some(format!("PCIe {pcie} x{}", sysfs(&pci.join(width))?))
        };
        let cur = link("current_link_speed", "current_link_width")?;
        return Some(match link("max_link_speed", "max_link_width") {
            Some(max) if max != cur => format!("{cur} | {max}"),
            _ => cur,
        });
    }
    for anc in dev.ancestors() {
        let name = anc.file_name().and_then(|n| n.to_str()).unwrap_or("");
        // SATA: …/ataN/linkN/ata_link/linkN/sata_spd
        if name.starts_with("ata") && name[3..].chars().all(|c| c.is_ascii_digit()) && name.len() > 3 {
            let links = std::fs::read_dir(anc).ok()?;
            for l in links.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("link")) {
                let spd = l.path().join("ata_link").join(l.file_name()).join("sata_spd");
                if let Some(m) = sysfs(&spd).as_deref().and_then(sata_mode) {
                    return Some(m);
                }
            }
            return None;
        }
        // USB: o dispositivo USB tem "version" e "speed" (Mbps)
        if let (Some(ver), Some(speed)) = (sysfs(&anc.join("version")), sysfs(&anc.join("speed"))) {
            let mbps: f64 = speed.parse().ok()?;
            let rate = if mbps >= 1000.0 { format!("{} Gbps", mbps / 1000.0) } else { format!("{mbps} Mbps") };
            return Some(format!("USB {ver} ({rate})"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modos_de_transferencia() {
        assert_eq!(pcie_gen("8.0 GT/s PCIe"), Some("3.0"));
        assert_eq!(pcie_gen("16.0 GT/s PCIe"), Some("4.0"));
        assert_eq!(pcie_gen("2.5 GT/s PCIe"), Some("1.0"));
        assert_eq!(sata_mode("6.0 Gbps").as_deref(), Some("SATA/600"));
        assert_eq!(sata_mode("1.5 Gbps").as_deref(), Some("SATA/150"));
    }
}
