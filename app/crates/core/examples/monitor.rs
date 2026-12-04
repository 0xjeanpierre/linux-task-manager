//! Duas amostras com 1 s de intervalo no próprio host (para comparar com
//! `ps`/`top`).
use cp_core::HostRoot;
use cp_core::monitor::Sampler;

fn main() {
    let mut s = Sampler::new(HostRoot::system(), true);
    let t = std::time::Instant::now();
    s.sample();
    let first = t.elapsed();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let t = std::time::Instant::now();
    let snap = s.sample();
    println!(
        "amostra: 1ª {first:?}, 2ª {:?} | {} processos, {} threads | janelas X11: {}",
        t.elapsed(),
        snap.processes.len(),
        snap.thread_count,
        snap.from_windows
    );
    println!(
        "CPU {:.1}% núcleos {:?} {:?} MHz",
        snap.cpu.total,
        snap.cpu.cores.iter().map(|c| c.round() as i32).collect::<Vec<_>>(),
        snap.cpu.freq_mhz
    );
    println!("RAM usada {} MiB de {} MiB", snap.mem.used() >> 20, snap.mem.total >> 20);
    for d in &snap.disks {
        println!(
            "disco {} {:?} {} GB rot={} r={:.0} w={:.0} ativo={:.1}%",
            d.device.name,
            d.device.model,
            d.device.size / 1_000_000_000,
            d.device.rotational,
            d.read_bps,
            d.write_bps,
            d.active
        );
    }
    for n in &snap.nets {
        println!("rede {} wifi={} {:?} rx={:.0} tx={:.0}", n.iface.name, n.iface.wireless, n.iface.speed_mbps, n.rx_bps, n.tx_bps);
    }
    let by_pid: std::collections::HashMap<_, _> = snap.processes.iter().map(|p| (p.pid, p)).collect();
    println!("\n== Aplicativos ({})", snap.grouping.apps.len());
    for a in &snap.grouping.apps {
        let cpu: f32 = a.pids.iter().map(|p| by_pid[p].cpu).sum();
        let mem: u64 = a.pids.iter().map(|p| by_pid[p].mem).sum();
        println!("  {:<22} {:>3} procs {:>5.1}% {:>6} MiB  {:?}", by_pid[&a.root_pid].name, a.pids.len(), cpu, mem >> 20, a.titles.first());
    }
    println!("== Segundo plano: {} | Sistema: {}", snap.grouping.background.len(), snap.grouping.system.len());
    let mut top: Vec<_> = snap.processes.iter().collect();
    top.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    println!("\n== Top CPU");
    for p in top.iter().take(6) {
        println!("  {:>7} {:<20} {:>5.1}% {:>6} MiB {}", p.pid, p.name, p.cpu, p.mem >> 20, p.user);
    }
}
