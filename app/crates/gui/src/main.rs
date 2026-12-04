//! Linux Task Manager: gerenciador de tarefas + painel de controle para Linux.

#[macro_use]
extern crate cp_core;

mod format;
mod journal;
mod pages;
mod pkgkit;
mod privileged;
mod sampler;
mod settings;
mod smart;
mod systemd;
mod tray;
mod widgets;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};

/// ID do app (reverse-DNS). Também é o prefixo dos recursos em
/// `data/resources.gresource.xml` e o nome do .desktop/metainfo.
pub const APP_ID: &str = "io.github.jpos.LinuxTaskManager";
pub const APP_NAME: &str = "Linux Task Manager";

/// Pedido de reinício (troca de idioma): depois de sair, abre de novo.
pub static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() -> glib::ExitCode {
    gio::resources_register_include!("resources.gresource").expect("recursos embutidos no binário");
    glib::set_application_name(APP_NAME);
    let mut flags = gio::ApplicationFlags::empty();
    // Desenvolvimento: CONTROL_PANEL_DEV=1 permite uma segunda instância.
    if std::env::var_os("CONTROL_PANEL_DEV").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder().application_id(APP_ID).flags(flags).build();
    app.connect_activate(window::activate);
    let code = app.run();
    if RESTART.load(std::sync::atomic::Ordering::Relaxed) {
        drop(app);
        if let Ok(exe) = std::env::current_exe() {
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(exe).exec();
            eprintln!("não deu para reabrir o app: {err}");
        }
    }
    code
}
