//! Amostrador sobre um /proc falso.

use std::fs;
use std::path::Path;

use cp_core::HostRoot;
use cp_core::monitor::Sampler;

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel.trim_start_matches('/'));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn stat_line(pid: i32, comm: &str, ppid: i32, flags: u64, utime: u64, stime: u64) -> String {
    format!("{pid} ({comm}) S {ppid} 0 0 0 -1 {flags} 0 0 0 0 {utime} {stime} 0 0 20 0 3 0 777 0 0")
}

fn proc_tree(root: &Path, total: u64, editor_ticks: u64, io_read: u64) {
    write(root, "/proc/stat", &format!("cpu  {} 0 0 {} 0 0 0 0 0 0\ncpu0 0 0 0 0 0 0 0 0\ncpu1 0 0 0 0 0 0 0 0\n", total / 2, total / 2));
    // pid 1 (root), 2 (thread do kernel), 300 (editor do usuário 1000), 301 (filho)
    write(root, "/proc/1/stat", &stat_line(1, "systemd", 0, 0, 10, 0));
    write(root, "/proc/1/status", "Name:\tsystemd\nUid:\t0\t0\t0\t0\n");
    write(root, "/proc/1/cmdline", "/sbin/init\0splash\0");
    write(root, "/proc/2/stat", &stat_line(2, "kthreadd", 0, 0x0020_0040, 0, 0));
    write(root, "/proc/2/status", "Uid:\t0\t0\t0\t0\n");
    write(root, "/proc/300/stat", &stat_line(300, "gnome-text-edit", 1, 0, editor_ticks, 0));
    write(root, "/proc/300/status", "Uid:\t1000\t1000\t1000\t1000\n");
    write(root, "/proc/300/cmdline", "/usr/bin/gnome-text-editor\0--new-window\0");
    write(root, "/proc/300/statm", "50000 3000 1000 10 0 2000 0\n");
    write(root, "/proc/300/io", &format!("rchar: 1\nread_bytes: {io_read}\nwrite_bytes: 0\n"));
    write(root, "/proc/301/stat", &stat_line(301, "helper", 300, 0, 0, 0));
    write(root, "/proc/301/status", "Uid:\t1000\t1000\t1000\t1000\n");
    write(root, "/proc/meminfo", "MemTotal: 8000000 kB\nMemAvailable: 6000000 kB\n");
    write(root, "/proc/diskstats", "8 0 sda 1 0 100 0 1 0 200 0 0 50 0 0 0 0 0\n");
    write(root, "/proc/net/dev", "h1\nh2\n  eth0: 1000 1 0 0 0 0 0 0 2000 1 0 0 0 0 0 0\n");
}

#[test]
fn cpu_memoria_grupos_e_dispositivos() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "/etc/passwd", "root:x:0:0::/root:/bin/sh\nana:x:1000:1000::/home/ana:/bin/sh\n");
    write(root, "/sys/block/sda/size", "1000\n");
    write(root, "/sys/block/sda/queue/rotational", "1\n");
    write(root, "/sys/block/loop0/size", "1000\n");
    write(root, "/sys/class/net/eth0/device/x", "");
    write(root, "/sys/class/net/eth0/speed", "1000\n");
    write(root, "/sys/class/net/eth0/operstate", "up\n");
    write(root, "/sys/class/net/eth0/carrier", "1\n");
    write(root, "/sys/class/net/lo/x", "");

    proc_tree(root, 1000, 100, 4096);
    let mut s = Sampler::new(HostRoot::new(root), false);
    s.set_my_uid(1000);
    let first = s.sample();
    assert_eq!(first.processes.len(), 4);
    assert!(first.processes.iter().all(|p| p.cpu == 0.0), "primeira amostra não tem base");

    // +1000 jiffies na máquina, +250 no editor → 25%
    proc_tree(root, 2000, 350, 8192);
    let snap = s.sample();
    let editor = snap.processes.iter().find(|p| p.pid == 300).unwrap();
    assert!((editor.cpu - 25.0).abs() < 0.01, "{}", editor.cpu);
    assert_eq!(&*editor.name, "gnome-text-editor", "comm cortado em 15 caracteres");
    assert_eq!(&*editor.user, "ana");
    assert_eq!(&*editor.cmdline, "/usr/bin/gnome-text-editor --new-window");
    assert_eq!(editor.mem, 2000 * page_size());
    assert!(editor.disk_read.unwrap() > 0.0);
    let kthread = snap.processes.iter().find(|p| p.pid == 2).unwrap();
    assert!(kthread.kernel_thread);
    assert_eq!(&*kthread.cmdline, "[kthreadd]");
    assert_eq!(snap.processes.iter().find(|p| p.pid == 301).unwrap().disk_read, None);

    // sem X: sem apps; usuário em segundo plano, root no sistema, kthread fora
    assert!(snap.grouping.apps.is_empty());
    assert_eq!(snap.grouping.background, vec![300, 301]);
    assert_eq!(snap.grouping.system, vec![1]);

    assert_eq!(snap.cpu.cores.len(), 2);
    assert_eq!(snap.mem.used(), 2_000_000 * 1024);
    assert_eq!(snap.disks.len(), 1, "loop fica de fora");
    assert!(snap.disks[0].device.rotational);
    assert_eq!(snap.nets.len(), 1, "lo não tem dispositivo físico");
    assert_eq!(snap.nets[0].iface.speed_mbps, Some(1000));
    assert_eq!(snap.thread_count, 12);
}

#[test]
fn pid_reaproveitado_nao_herda_cpu() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    proc_tree(root, 1000, 100, 0);
    let mut s = Sampler::new(HostRoot::new(root), false);
    s.sample();
    proc_tree(root, 2000, 350, 0);
    // mesmo PID, outro processo (start_time diferente)
    write(root, "/proc/300/stat", "300 (outro) S 1 0 0 0 -1 0 0 0 0 0 900 0 0 0 20 0 1 0 999 0 0");
    let snap = s.sample();
    let p = snap.processes.iter().find(|p| p.pid == 300).unwrap();
    assert_eq!(p.cpu, 0.0);
    assert_eq!(&*p.name, "outro");
}

/// Tamanho da página, como o Sampler calcula.
fn page_size() -> u64 {
    std::process::Command::new("getconf")
        .arg("PAGESIZE")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(4096)
}
