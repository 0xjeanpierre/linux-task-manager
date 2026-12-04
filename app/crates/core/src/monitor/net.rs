//! Interfaces de rede físicas e vazão (`/proc/net/dev`).

use std::collections::HashMap;

use crate::HostRoot;

/// Nome → (bytes recebidos, bytes enviados).
pub fn parse_net_dev(text: &str) -> HashMap<String, (u64, u64)> {
    let mut out = HashMap::new();
    for line in text.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else { continue };
        let f: Vec<u64> = rest.split_whitespace().map(|v| v.parse().unwrap_or(0)).collect();
        if f.len() >= 9 {
            out.insert(name.trim().to_string(), (f[0], f[8]));
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetInterface {
    pub name: String,
    pub wireless: bool,
    /// Túnel de VPN (tun, tap, WireGuard, ppp).
    pub vpn: bool,
    /// Velocidade do link em Mb/s (cabo); Wi-Fi não informa por aqui.
    pub speed_mbps: Option<u32>,
}

const VPN_PREFIXES: [&str; 6] = ["tun", "tap", "wg", "ppp", "ipsec", "vpn"];

/// Interfaces em uso agora: placas físicas com link (cabo conectado, Wi-Fi
/// associado) e túneis de VPN ligados. Ficam de fora lo, docker, bridges, veth,
/// Wi-Fi desligado e cabo desconectado.
pub fn active_interfaces(host: &HostRoot) -> Vec<NetInterface> {
    let mut out: Vec<NetInterface> = host
        .read_dir("/sys/class/net")
        .into_iter()
        .map(|e| e.name)
        .filter_map(|name| {
            let read = |f: &str| host.read_string(&format!("/sys/class/net/{name}/{f}")).map(|t| t.trim().to_string());
            let oper = read("operstate").unwrap_or_default();
            let carrier = read("carrier").as_deref() == Some("1");
            if oper == "down" || oper == "notpresent" || oper == "lowerlayerdown" || !carrier {
                return None;
            }
            let physical = host.exists(&format!("/sys/class/net/{name}/device"));
            let ty = read("type").unwrap_or_default();
            let vpn = !physical && (VPN_PREFIXES.iter().any(|p| name.starts_with(p)) || ty == "65534" || ty == "512");
            if !physical && !vpn {
                return None;
            }
            if physical && oper != "up" && oper != "unknown" {
                return None;
            }
            Some(NetInterface {
                wireless: host.exists(&format!("/sys/class/net/{name}/wireless")),
                vpn,
                speed_mbps: if vpn { None } else { read("speed") }.and_then(|s| s.parse::<i64>().ok()).filter(|s| *s > 0).map(|s| s as u32),
                name,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.vpn, &a.name).cmp(&(b.vpn, &b.name)));
    out
}

/// Endereços IPv4 e IPv6 de cada interface (ordem: IPv4 primeiro).
pub fn addresses() -> HashMap<String, Vec<std::net::IpAddr>> {
    let mut out: HashMap<String, Vec<std::net::IpAddr>> = HashMap::new();
    let Ok(addrs) = nix::ifaddrs::getifaddrs() else { return out };
    for a in addrs {
        let Some(addr) = a.address else { continue };
        let ip = if let Some(v4) = addr.as_sockaddr_in() {
            std::net::IpAddr::V4(v4.ip())
        } else if let Some(v6) = addr.as_sockaddr_in6() {
            std::net::IpAddr::V6(v6.ip())
        } else {
            continue;
        };
        out.entry(a.interface_name).or_default().push(ip);
    }
    for v in out.values_mut() {
        v.sort_by_key(|ip| ip.is_ipv6());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_dev() {
        let text = "Inter-|   Receive |  Transmit\n face |bytes packets|bytes\n    lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\nwlp0s20f3: 5000 10 0 0 0 0 0 0 7000 9 0 0 0 0 0 0\n";
        let n = parse_net_dev(text);
        assert_eq!(n["wlp0s20f3"], (5000, 7000));
        assert_eq!(n["lo"], (100, 100));
    }

    #[test]
    fn only_active_interfaces() {
        let dir = std::env::temp_dir().join(format!("cp-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let iface = |name: &str, oper: &str, carrier: Option<&str>, ty: &str, device: bool, wifi: bool| {
            let d = dir.join("sys/class/net").join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("operstate"), format!("{oper}\n")).unwrap();
            if let Some(c) = carrier {
                std::fs::write(d.join("carrier"), format!("{c}\n")).unwrap();
            }
            std::fs::write(d.join("type"), format!("{ty}\n")).unwrap();
            if device {
                std::fs::create_dir_all(d.join("device")).unwrap();
            }
            if wifi {
                std::fs::create_dir_all(d.join("wireless")).unwrap();
            }
        };
        iface("enp2s0", "up", Some("1"), "1", true, false);
        iface("enp3s0", "down", Some("0"), "1", true, false); // sem cabo
        iface("wlp0s20f3", "down", None, "1", true, true); // Wi-Fi desligado
        iface("wlan1", "up", Some("1"), "1", true, true);
        iface("tun0", "unknown", Some("1"), "65534", false, false);
        iface("wg0", "unknown", Some("1"), "65534", false, false);
        iface("lo", "unknown", Some("1"), "772", false, false);
        iface("docker0", "down", Some("0"), "1", false, false);
        iface("br-abc", "up", Some("1"), "1", false, false);
        iface("veth1", "up", Some("1"), "1", false, false);
        let host = HostRoot::new(&dir);
        let names: Vec<_> = active_interfaces(&host).into_iter().map(|i| (i.name, i.wireless, i.vpn)).collect();
        assert_eq!(
            names,
            vec![("enp2s0".into(), false, false), ("wlan1".into(), true, false), ("tun0".into(), false, true), ("wg0".into(), false, true)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
