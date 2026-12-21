//! Consumo do processador em watts pelo RAPL (`/sys/class/powercap/intel-rapl:N`,
//! usado também pelos Ryzen): o contador `energy_uj` acumula microjoules e a
//! potência é a diferença entre duas leituras dividida pelo tempo.
//!
//! Desde 2020 (ataque Platypus) o kernel só deixa root ler o contador. O pacote
//! instala uma regra do udev que o libera para o grupo [`GROUP`]; quem não está
//! no grupo (ou ainda não entrou de novo na sessão) recebe [`Power::Denied`].

use std::time::{Duration, Instant};

use crate::HostRoot;

/// Grupo que pode ler o contador de energia (criado pelo pacote).
pub const GROUP: &str = "cpu-power";
const POWERCAP: &str = "/sys/class/powercap";
/// Janela mínima entre leituras: em 0,1 s o valor oscila demais.
const MIN_WINDOW: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Power {
    /// Sem RAPL (VM, ARM, processador antigo): nada a mostrar.
    #[default]
    Unsupported,
    /// O contador existe, mas não pode ser lido por este usuário.
    Denied,
    /// Primeira leitura: falta outra para calcular.
    Measuring,
    Watts(f64),
}

/// Por que o contador não pode ser lido, para a dica na interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// O grupo não existe (pacote antigo ou app rodando fora do pacote).
    NoGroup,
    /// O usuário está no grupo, mas a sessão começou antes: sair e entrar.
    Relogin,
    /// O usuário não está no grupo.
    NotMember,
}

struct Domain {
    path: String,
    /// Valor em que o contador volta a zero.
    range: u64,
}

#[derive(Default)]
pub struct PowerState {
    domains: Option<Vec<Domain>>,
    prev: Option<(Instant, Vec<u64>)>,
    watts: Option<f64>,
}

/// Domínios "package" (um por soquete): `intel-rapl:0`, `intel-rapl:1`…
/// Os subdomínios (`intel-rapl:0:0` = núcleos) já estão somados no pacote.
fn find(host: &HostRoot) -> Vec<Domain> {
    host.read_dir(POWERCAP)
        .into_iter()
        .filter(|e| e.name.starts_with("intel-rapl:") && e.name.matches(':').count() == 1)
        .filter(|e| host.read_string(&format!("{POWERCAP}/{}/name", e.name)).is_some_and(|n| n.trim().starts_with("package")))
        .map(|e| Domain {
            path: format!("{POWERCAP}/{}/energy_uj", e.name),
            range: host
                .read_string(&format!("{POWERCAP}/{}/max_energy_range_uj", e.name))
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(0),
        })
        .collect()
}

impl PowerState {
    pub fn read(&mut self, host: &HostRoot, now: Instant) -> Power {
        let domains = self.domains.get_or_insert_with(|| find(host));
        if domains.is_empty() {
            return Power::Unsupported;
        }
        let mut energies = Vec::with_capacity(domains.len());
        for d in domains.iter() {
            match host.read_string(&d.path).and_then(|t| t.trim().parse::<u64>().ok()) {
                Some(e) => energies.push(e),
                None if host.exists(&d.path) => return Power::Denied,
                None => return Power::Unsupported,
            }
        }
        if let Some((t, prev)) = &self.prev {
            let dt = now.saturating_duration_since(*t);
            if dt < MIN_WINDOW {
                return self.watts.map_or(Power::Measuring, Power::Watts);
            }
            let micro: u64 = energies
                .iter()
                .zip(prev)
                .zip(domains.iter())
                .map(|((&n, &p), d)| if n >= p { n - p } else { (d.range.saturating_sub(p)).saturating_add(n) })
                .sum();
            self.watts = Some(micro as f64 / 1e6 / dt.as_secs_f64());
        }
        self.prev = Some((now, energies));
        self.watts.map_or(Power::Measuring, Power::Watts)
    }
}

/// Situação do usuário em relação ao grupo [`GROUP`]: lê `/etc/group` e os
/// grupos do próprio processo (`/proc/self/status`).
pub fn access(host: &HostRoot, user: &str) -> Access {
    let groups = host.read_string("/etc/group").unwrap_or_default();
    let Some((gid, members)) = groups.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == GROUP).then_some(())?;
        let gid: u32 = f.nth(1)?.parse().ok()?;
        Some((gid, f.next().unwrap_or("").split(',').map(str::trim).map(String::from).collect::<Vec<_>>()))
    }) else {
        return Access::NoGroup;
    };
    if !members.iter().any(|m| m == user) {
        return Access::NotMember;
    }
    let status = host.read_string("/proc/self/status").unwrap_or_default();
    let mine = status.lines().find_map(|l| l.strip_prefix("Groups:")).unwrap_or("");
    if mine.split_whitespace().any(|g| g.parse() == Ok(gid)) {
        // já está no grupo e mesmo assim não lê: regra do udev ausente
        Access::NoGroup
    } else {
        Access::Relogin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &std::path::Path, p: &str, t: &str) {
        let p = dir.join(p.trim_start_matches('/'));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }

    #[test]
    fn watts_pela_diferenca_e_volta_do_contador() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "/sys/class/powercap/intel-rapl:0/name", "package-0\n");
        write(d, "/sys/class/powercap/intel-rapl:0/max_energy_range_uj", "1000000000\n");
        write(d, "/sys/class/powercap/intel-rapl:0/energy_uj", "999000000\n");
        // subdomínio (núcleos) e outro tipo de domínio: ignorados
        write(d, "/sys/class/powercap/intel-rapl:0:0/name", "core\n");
        write(d, "/sys/class/powercap/intel-rapl:0:0/energy_uj", "5\n");
        write(d, "/sys/class/powercap/intel-rapl:1/name", "psys\n");
        write(d, "/sys/class/powercap/intel-rapl:1/energy_uj", "7\n");
        let host = HostRoot::new(d);
        let mut s = PowerState::default();
        let t0 = Instant::now();
        assert_eq!(s.read(&host, t0), Power::Measuring);
        // passou do máximo e voltou: 1 J + 3 J = 4 J em 1 s
        write(d, "/sys/class/powercap/intel-rapl:0/energy_uj", "3000000\n");
        assert_eq!(s.read(&host, t0 + Duration::from_secs(1)), Power::Watts(4.0));
        // leitura cedo demais: repete o último valor sem trocar a base
        write(d, "/sys/class/powercap/intel-rapl:0/energy_uj", "3100000\n");
        assert_eq!(s.read(&host, t0 + Duration::from_millis(1100)), Power::Watts(4.0));
        write(d, "/sys/class/powercap/intel-rapl:0/energy_uj", "5000000\n");
        assert_eq!(s.read(&host, t0 + Duration::from_millis(1500)), Power::Watts(4.0));
    }

    #[test]
    fn sem_rapl_e_sem_permissao() {
        let dir = tempfile::tempdir().unwrap();
        let host = HostRoot::new(dir.path());
        assert_eq!(PowerState::default().read(&host, Instant::now()), Power::Unsupported);

        write(dir.path(), "/sys/class/powercap/intel-rapl:0/name", "package-0\n");
        write(dir.path(), "/sys/class/powercap/intel-rapl:0/energy_uj", "1\n");
        let path = dir.path().join("sys/class/powercap/intel-rapl:0/energy_uj");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root lê mesmo sem permissão: o teste só vale para usuário comum
        if std::fs::read(&path).is_err() {
            assert_eq!(PowerState::default().read(&host, Instant::now()), Power::Denied);
        }
    }

    #[test]
    fn situacao_do_grupo() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let host = HostRoot::new(d);
        write(d, "/etc/group", "root:x:0:\nsudo:x:27:ana\n");
        write(d, "/proc/self/status", "Name:\tx\nGroups:\t27 1000 \n");
        assert_eq!(access(&host, "ana"), Access::NoGroup);
        write(d, "/etc/group", "root:x:0:\ncpu-power:x:990:bia\n");
        assert_eq!(access(&host, "ana"), Access::NotMember);
        write(d, "/etc/group", "root:x:0:\ncpu-power:x:990:bia,ana\n");
        assert_eq!(access(&host, "ana"), Access::Relogin);
        write(d, "/proc/self/status", "Name:\tx\nGroups:\t27 990 1000\n");
        assert_eq!(access(&host, "ana"), Access::NoGroup);
    }

    /// Regra do udev, postinst e app falam do mesmo grupo.
    #[test]
    fn pacote_usa_o_mesmo_grupo() {
        let rule = include_str!("../../../../data/70-linux-task-manager-rapl.rules");
        let postinst = include_str!("../../../../data/deb/postinst");
        assert!(rule.contains(&format!("chgrp {GROUP} /sys%p/energy_uj")));
        assert!(rule.contains("SUBSYSTEM==\"powercap\""));
        assert!(postinst.contains(&format!("GROUP={GROUP}\n")));
    }
}
