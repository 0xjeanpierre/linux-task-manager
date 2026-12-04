//! Simula (sem remover nada) a desinstalação de pacotes pelo PackageKit:
//!   cargo run --example pk_simulate -- nemo
#![allow(dead_code)]
#[macro_use]
extern crate cp_core;

#[path = "../src/pkgkit.rs"]
mod pkgkit;

use gtk::glib;

fn main() {
    let names: Vec<String> = std::env::args().skip(1).collect();
    let main = glib::MainLoop::new(None, false);
    let m = main.clone();
    glib::MainContext::default().spawn_local(async move {
        match pkgkit::resolve(&names).await {
            Ok(pkgs) => {
                for p in &pkgs {
                    println!("resolvido: {}", p.id);
                }
                let ids: Vec<String> = pkgs.iter().map(|p| p.id.clone()).collect();
                match pkgkit::remove(&ids, true, |pct| eprint!("\r{pct}%  ")).await {
                    Ok(affected) => {
                        println!("\nsimulação: {} pacotes seriam removidos", affected.len());
                        for p in affected.iter().take(15) {
                            println!("  info={} {}", p.info, p.id);
                        }
                    }
                    Err(e) => println!("simulação falhou: {e}"),
                }
            }
            Err(e) => println!("resolve falhou: {e}"),
        }
        m.quit();
    });
    main.run();
}
