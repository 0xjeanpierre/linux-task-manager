//! Lógica do painel, sem GTK: lê o host (/proc, dpkg, Flatpak, atalhos
//! .desktop…) e monta os dados que a interface mostra.
//!
//! Todo acesso a arquivo passa por [`HostRoot`], o que permite rodar os
//! testes sobre uma árvore de diretórios falsa.

#[macro_use]
pub mod i18n;
pub mod autostart;
pub mod connections;
pub mod debcontrol;
pub mod host;
pub mod inventory;
pub mod keyfile;
pub mod metainfo;
pub mod monitor;
pub mod protection;
pub mod services;
pub mod system;
pub mod util;

pub use host::HostRoot;
