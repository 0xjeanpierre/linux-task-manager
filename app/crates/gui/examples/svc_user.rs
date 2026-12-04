//! Exercita as ações de serviço numa unit de usuário (sem senha):
//!   cargo run --example svc_user -- <unit> start|stop|restart|enable|disable|list
#![allow(dead_code)]
#[macro_use]
extern crate cp_core;

#[path = "../src/systemd.rs"]
mod systemd;

use gtk::glib;
use systemd::{Action, Scope};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (unit, op) = (args[0].clone(), args[1].clone());
    let main = glib::MainLoop::new(None, false);
    let m = main.clone();
    glib::MainContext::default().spawn_local(async move {
        let action = match op.as_str() {
            "start" => Some(Action::Start),
            "stop" => Some(Action::Stop),
            "restart" => Some(Action::Restart),
            "enable" => Some(Action::Enable),
            "disable" => Some(Action::Disable),
            _ => None,
        };
        if let Some(a) = action {
            println!("{op}: {:?}", systemd::run(Scope::User, a, &unit).await);
        }
        let units = systemd::units(Scope::User).await.unwrap_or_default();
        let files = systemd::unit_files(Scope::User).await.unwrap_or_default();
        for s in cp_core::services::merge(units, files, |_| None).into_iter().filter(|s| s.name == unit) {
            println!(
                "{} {} ({}) arquivo={:?} pid={}",
                s.name,
                s.active_state,
                s.sub_state,
                s.file_state,
                systemd::main_pid(Scope::User, &s.name).await
            );
        }
        m.quit();
    });
    main.run();
}
