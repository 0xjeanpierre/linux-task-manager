//! Amostragem de processos e desempenho: a cada chamada de
//! [`Sampler::sample`] lê o `/proc` e devolve uma [`Snapshot`] pronta para a
//! interface, com taxas calculadas desde a amostra anterior.

pub mod apps;
pub mod cpu;
pub mod disk;
pub mod fan;
pub mod gpu;
pub mod net;
pub mod power;
pub mod process;
pub mod swap;
pub mod temp;
pub mod users;
pub mod x11;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::HostRoot;
use crate::system::{MemInfo, parse_meminfo};
use apps::{Grouping, Node, Window};
use cpu::{CpuTimes, Stat};
use disk::{BlockDevice, DiskCounters};
use net::NetInterface;
use process::{StatLine, display_name, parse_cmdline, parse_io, parse_stat_line, parse_statm_private};
use users::Users;

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub user: Arc<str>,
    pub name: Arc<str>,
    /// Linha de comando com os argumentos separados por espaço.
    pub cmdline: Arc<str>,
    /// Caminho do executável (só processos do próprio usuário).
    pub exe: Option<Arc<str>>,
    pub state: char,
    pub threads: u32,
    pub nice: i32,
    /// % de toda a máquina (todos os núcleos), como no Windows.
    pub cpu: f32,
    /// Memória privada em bytes.
    pub mem: u64,
    /// Bytes por segundo; `None` quando o kernel não deixa ler.
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    pub kernel_thread: bool,
    pub start_time: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuSample {
    pub total: f32,
    pub cores: Vec<f32>,
    pub freq_mhz: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiskSample {
    pub device: BlockDevice,
    pub read_bps: f64,
    pub write_bps: f64,
    /// % do tempo com I/O em andamento.
    pub active: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetSample {
    pub iface: NetInterface,
    pub rx_bps: f64,
    pub tx_bps: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// Tempo real desde a amostra anterior (zero na primeira).
    pub interval: Duration,
    pub processes: Vec<Process>,
    pub grouping: Grouping,
    /// `true` se os apps vieram das janelas do X11; `false` = cgroups.
    pub from_windows: bool,
    pub cpu: CpuSample,
    pub mem: MemInfo,
    pub disks: Vec<DiskSample>,
    pub nets: Vec<NetSample>,
    pub uptime: Option<Duration>,
    pub thread_count: u64,
    pub temps: Vec<temp::Chip>,
    /// Ventoinhas que o kernel informa (vazio na maioria dos notebooks).
    pub fans: Vec<fan::Fan>,
    /// Consumo do processador (RAPL).
    pub cpu_power: power::Power,
    pub gpus: Vec<gpu::GpuSample>,
    pub swap: swap::SwapInfo,
}

/// Dados de um processo que não mudam enquanto ele vive.
struct Fixed {
    name: Arc<str>,
    cmdline: Arc<str>,
    exe: Option<Arc<str>>,
    uid: u32,
    user: Arc<str>,
}

struct Prev {
    start_time: u64,
    ticks: u64,
    io: Option<(u64, u64)>,
}

pub struct Sampler {
    host: HostRoot,
    my_uid: u32,
    page_size: u64,
    users: Users,
    windows: x11::X11Windows,
    use_x11: bool,
    fixed: HashMap<(i32, u64), Fixed>,
    prev_procs: HashMap<i32, Prev>,
    prev_stat: Option<Stat>,
    prev_disks: HashMap<String, DiskCounters>,
    prev_nets: HashMap<String, (u64, u64)>,
    gpu: gpu::GpuState,
    power: power::PowerState,
    fans: fan::FanState,
    last: Option<Instant>,
    devices: Vec<BlockDevice>,
    ifaces: Vec<NetInterface>,
    count: u64,
}

fn uid_from_status(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

fn rate(now: u64, prev: u64, secs: f64) -> f64 {
    if secs <= 0.0 { 0.0 } else { now.saturating_sub(prev) as f64 / secs }
}

impl Sampler {
    /// `use_x11 = false` nos testes (host falso).
    pub fn new(host: HostRoot, use_x11: bool) -> Self {
        let page_size = nix::unistd::sysconf(nix::unistd::SysconfVar::PAGE_SIZE).ok().flatten().unwrap_or(4096) as u64;
        Self {
            users: Users::load(&host),
            my_uid: Self::current_uid(),
            page_size,
            windows: x11::X11Windows::default(),
            use_x11,
            fixed: HashMap::new(),
            prev_procs: HashMap::new(),
            prev_stat: None,
            prev_disks: HashMap::new(),
            prev_nets: HashMap::new(),
            gpu: gpu::GpuState::default(),
            power: power::PowerState::default(),
            fans: fan::FanState::default(),
            last: None,
            devices: Vec::new(),
            ifaces: Vec::new(),
            count: 0,
            host,
        }
    }

    /// uid real de quem roda o painel.
    pub fn current_uid() -> u32 {
        nix::unistd::getuid().as_raw()
    }

    pub fn my_uid(&self) -> u32 {
        self.my_uid
    }

    /// Só para testes: finge ser outro usuário.
    pub fn set_my_uid(&mut self, uid: u32) {
        self.my_uid = uid;
    }

    fn fixed_for(&mut self, pid: i32, st: &StatLine) -> &Fixed {
        let key = (pid, st.start_time);
        if !self.fixed.contains_key(&key) {
            let dir = format!("/proc/{pid}");
            let argv = self.host.read_bytes(&format!("{dir}/cmdline")).map(|b| parse_cmdline(&b)).unwrap_or_default();
            let uid = self.host.read_string(&format!("{dir}/status")).as_deref().and_then(uid_from_status).unwrap_or(0);
            if !self.users.knows(uid) {
                self.users = Users::load(&self.host);
            }
            let exe = std::fs::read_link(self.host.local(&format!("{dir}/exe")))
                .ok()
                .map(|p| p.to_string_lossy().trim_end_matches(" (deleted)").into());
            let fixed = Fixed {
                name: display_name(&st.comm, &argv).into(),
                cmdline: if argv.is_empty() { format!("[{}]", st.comm).into() } else { argv.join(" ").into() },
                exe,
                uid,
                user: self.users.name(uid).into(),
            };
            self.fixed.insert(key, fixed);
        }
        &self.fixed[&key]
    }

    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let interval = self.last.map(|l| now - l).unwrap_or_default();
        let secs = interval.as_secs_f64();
        self.last = Some(now);

        // CPU total
        let stat = cpu::parse_stat(&self.host.read_string("/proc/stat").unwrap_or_default());
        let prev_stat = self.prev_stat.take().unwrap_or_else(|| stat.clone());
        let cpu_delta = stat.all.total.saturating_sub(prev_stat.all.total);
        let cpu_sample = CpuSample {
            total: stat.all.usage_since(&prev_stat.all),
            cores: stat
                .cores
                .iter()
                .enumerate()
                .map(|(i, c)| c.usage_since(prev_stat.cores.get(i).unwrap_or(&CpuTimes::default())))
                .collect(),
            freq_mhz: cpu::current_freq_mhz(&self.host, stat.cores.len()),
        };

        // Processos
        let mut processes = Vec::new();
        let mut next_prev = HashMap::new();
        let mut thread_count = 0u64;
        for entry in self.host.read_dir("/proc") {
            let Ok(pid) = entry.name.parse::<i32>() else { continue };
            let dir = format!("/proc/{pid}");
            let Some(st) = self.host.read_string(&format!("{dir}/stat")).as_deref().and_then(parse_stat_line) else {
                continue; // saiu entre a listagem e a leitura
            };
            thread_count += u64::from(st.threads);
            let mem =
                self.host.read_string(&format!("{dir}/statm")).as_deref().and_then(|t| parse_statm_private(t, self.page_size)).unwrap_or(0);
            let io = if st.is_kernel_thread() { None } else { self.host.read_string(&format!("{dir}/io")).as_deref().and_then(parse_io) };

            let prev = self.prev_procs.get(&pid).filter(|p| p.start_time == st.start_time);
            let ticks = st.cpu_ticks();
            let cpu = match (prev, cpu_delta) {
                (Some(p), d) if d > 0 => (ticks.saturating_sub(p.ticks) as f64 / d as f64 * 100.0).clamp(0.0, 100.0) as f32,
                _ => 0.0,
            };
            let (disk_read, disk_write) = match (io, prev.and_then(|p| p.io)) {
                (Some((r, w)), Some((pr, pw))) => (Some(rate(r, pr, secs)), Some(rate(w, pw, secs))),
                (Some(_), None) => (Some(0.0), Some(0.0)),
                _ => (None, None),
            };
            next_prev.insert(pid, Prev { start_time: st.start_time, ticks, io });

            let f = self.fixed_for(pid, &st);
            processes.push(Process {
                pid,
                ppid: st.ppid,
                uid: f.uid,
                user: f.user.clone(),
                name: f.name.clone(),
                cmdline: f.cmdline.clone(),
                exe: f.exe.clone(),
                state: st.state,
                threads: st.threads,
                nice: st.nice,
                cpu,
                mem,
                disk_read,
                disk_write,
                kernel_thread: st.is_kernel_thread(),
                start_time: st.start_time,
            });
        }
        self.prev_procs = next_prev;
        let alive: std::collections::HashSet<(i32, u64)> = processes.iter().map(|p| (p.pid, p.start_time)).collect();
        self.fixed.retain(|k, _| alive.contains(k));

        // Agrupamento por janela (X11) ou por cgroup
        let nodes: Vec<Node> =
            processes.iter().map(|p| Node { pid: p.pid, ppid: p.ppid, uid: p.uid, kernel_thread: p.kernel_thread }).collect();
        let x_windows = if self.use_x11 { self.windows.list() } else { None };
        let from_windows = x_windows.is_some();
        let windows: Vec<Window> = x_windows.unwrap_or_else(|| {
            let scoped: Vec<(i32, i32, String)> = processes
                .iter()
                .filter(|p| p.uid == self.my_uid && !p.kernel_thread)
                .filter_map(|p| {
                    let cg = self.host.read_string(&format!("/proc/{}/cgroup", p.pid))?;
                    Some((p.pid, p.ppid, apps::cgroup_app_id(&cg)?))
                })
                .collect();
            apps::windows_from_cgroups(&scoped)
        });
        let grouping = apps::group(&nodes, &windows, self.my_uid);

        // Discos e rede: a lista de dispositivos é revista a cada 2 amostras, para
        // um pendrive inserido ou uma VPN ligada aparecerem logo.
        if self.count.is_multiple_of(2) {
            self.devices = disk::block_devices(&self.host);
            self.ifaces = net::active_interfaces(&self.host);
        }
        self.count += 1;
        let diskstats = disk::parse_diskstats(&self.host.read_string("/proc/diskstats").unwrap_or_default());
        let disks = self
            .devices
            .iter()
            .map(|d| {
                let now = diskstats.get(&d.name).copied().unwrap_or_default();
                let prev = self.prev_disks.get(&d.name).copied().unwrap_or(now);
                DiskSample {
                    device: d.clone(),
                    read_bps: rate(now.sectors_read, prev.sectors_read, secs) * 512.0,
                    write_bps: rate(now.sectors_written, prev.sectors_written, secs) * 512.0,
                    active: if secs > 0.0 {
                        (now.io_ms.saturating_sub(prev.io_ms) as f64 / (secs * 1000.0) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    },
                }
            })
            .collect();
        self.prev_disks = diskstats;

        let netdev = net::parse_net_dev(&self.host.read_string("/proc/net/dev").unwrap_or_default());
        let nets = self
            .ifaces
            .iter()
            .map(|i| {
                let now = netdev.get(&i.name).copied().unwrap_or_default();
                let prev = self.prev_nets.get(&i.name).copied().unwrap_or(now);
                NetSample { iface: i.clone(), rx_bps: rate(now.0, prev.0, secs), tx_bps: rate(now.1, prev.1, secs) }
            })
            .collect();
        self.prev_nets = netdev;
        self.prev_stat = Some(stat);

        Snapshot {
            interval,
            processes,
            grouping,
            from_windows,
            cpu: cpu_sample,
            mem: parse_meminfo(&self.host.read_string("/proc/meminfo").unwrap_or_default()),
            disks,
            nets,
            uptime: crate::system::uptime(&self.host),
            thread_count,
            temps: temp::read(&self.host),
            fans: self.fans.read(&self.host),
            cpu_power: self.power.read(&self.host, Instant::now()),
            gpus: self.gpu.read(&self.host),
            swap: swap::read(&self.host),
        }
    }
}
