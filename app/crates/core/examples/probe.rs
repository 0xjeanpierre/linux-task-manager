//! Roda o inventário no próprio host e imprime um resumo (para comparar com
//! a versão web).
use cp_core::inventory::{self, Kind, Options};
use cp_core::{HostRoot, system};

fn main() {
    let host = HostRoot::system();
    let inv = inventory::load(&host, &Options::from_env());
    let apps: Vec<_> = inv.items.iter().filter(|i| i.kind == Kind::App).collect();
    let pre = apps.iter().filter(|i| i.preinstalled == Some(true)).count();
    let after = apps.iter().filter(|i| i.preinstalled == Some(false)).count();
    println!("tempo: {:?}", inv.build_time);
    println!("apt: {:?}\nflatpak: {:?}\nlocal: {:?}", inv.apt, inv.flatpak, inv.local);
    println!("manual: {} | added: {:?} | total: {}", inv.items.iter().filter(|i| i.manual).count(), inv.added_count(), inv.items.len());
    println!("apps: do sistema {pre} / instalados depois {after}");
    println!("baseline: {:?}", inv.baseline);
    let locals: Vec<_> = inv.items.iter().filter(|i| i.source == inventory::Source::Local).map(|i| i.name.as_str()).collect();
    println!("locais: {locals:?}");
    for d in system::read_disks(&host) {
        println!("disco {} {} {} {:.0}%", d.mount_point, d.device, d.fs_type, d.usage_ratio() * 100.0);
    }
    println!("{} | {} | {:?}", system::os_info(&host).name, system::kernel_release(), system::cpu_info(&host));
}
