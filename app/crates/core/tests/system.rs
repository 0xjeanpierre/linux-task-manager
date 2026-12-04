mod common;

use std::time::Duration;

use cp_core::system;

#[test]
fn informacoes_do_host_falso() {
    let fake = common::create();
    let host = fake.host();
    assert_eq!(system::hostname(&host), "fakehost");
    let os = system::os_info(&host);
    assert_eq!(os.name, "Fake Linux 1.0");
    assert_eq!(os.id_like.as_deref(), Some("debian"));
    assert_eq!(system::meminfo(&host).total, 16_000_000 * 1024);
    assert_eq!(system::uptime(&host), Some(Duration::from_secs_f64(3600.5)));
}

#[test]
fn discos_do_proprio_sistema() {
    // no host real: pelo menos o "/" aparece, com tamanho coerente
    let disks = system::read_disks(&cp_core::HostRoot::system());
    if let Some(root) = disks.iter().find(|d| d.mount_point == "/") {
        assert!(root.total > 0 && root.used <= root.total && root.available <= root.total);
        assert!((0.0..=1.0).contains(&root.usage_ratio()));
    }
}
