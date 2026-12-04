//! Barra de cabeçalho comum a todas as páginas: botão de tema (lâmpada) e
//! menu principal no fim, mais os widgets próprios de cada página.

use adw::prelude::*;
use gtk::gio;

/// Lâmpada acesa no tema claro, apagada (contorno) no escuro "DIM".
pub fn theme_button() -> gtk::Button {
    let button = gtk::Button::builder().tooltip_text("Alternar tema claro / escuro").build();
    button.add_css_class("flat");
    let manager = adw::StyleManager::default();
    let update = |b: &gtk::Button, dark: bool| {
        b.set_icon_name(if dark { "cp-bulb-off-symbolic" } else { "cp-bulb-on-symbolic" });
    };
    update(&button, manager.is_dark());
    let weak = button.downgrade();
    manager.connect_dark_notify(move |m| {
        if let Some(b) = weak.upgrade() {
            update(&b, m.is_dark());
        }
    });
    button.connect_clicked(|b| {
        let next = if adw::StyleManager::default().is_dark() { "light" } else { "dark" };
        let _ = b.activate_action("win.theme", Some(&next.to_variant()));
    });
    button
}

pub fn main_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let speed = gio::Menu::new();
    for (label, ms) in [("Alta (0,5 s)", "500"), ("Normal (1 s)", "1000"), ("Baixa (2 s)", "2000"), ("Pausada", "0")] {
        speed.append(Some(label), Some(&format!("win.interval::{ms}")));
    }
    menu.append_submenu(Some("Velocidade de atualização"), &speed);
    let theme = gio::Menu::new();
    for (label, id) in [("Seguir o sistema", "system"), ("Claro", "light"), ("Escuro", "dark")] {
        theme.append(Some(label), Some(&format!("win.theme::{id}")));
    }
    menu.append_submenu(Some("Tema"), &theme);
    menu.append(Some("Fechar para a bandeja"), Some("win.tray"));
    let about = gio::Menu::new();
    about.append(Some("Sobre o Linux Task Manager"), Some("win.about"));
    menu.append_section(None, &about);
    menu
}

thread_local! {
    /// Botões de três barras dos cabeçalhos das páginas: só aparecem no modo
    /// estreito (lateral escondida); fora dele o botão fica na lateral.
    static PAGE_TOGGLES: std::cell::RefCell<Vec<gtk::glib::WeakRef<gtk::ToggleButton>>> = Default::default();
    static PAGE_TOGGLES_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Botão de três barras (ação win.sidebar).
pub fn sidebar_toggle() -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .icon_name("open-menu-symbolic")
        .action_name("win.sidebar")
        .tooltip_text("Mostrar/ocultar a barra lateral")
        .build()
}

/// Mostra/esconde o botão de três barras dos cabeçalhos das páginas.
pub fn set_page_toggles_visible(visible: bool) {
    PAGE_TOGGLES_VISIBLE.with(|v| v.set(visible));
    PAGE_TOGGLES.with(|list| {
        list.borrow_mut().retain(|w| match w.upgrade() {
            Some(b) => {
                b.set_visible(visible);
                true
            }
            None => false,
        })
    });
}

pub fn build(title: Option<&gtk::Widget>, start: &[&gtk::Widget], end: &[&gtk::Widget]) -> adw::HeaderBar {
    let header = adw::HeaderBar::new();
    if let Some(t) = title {
        header.set_title_widget(Some(t));
    }
    // três barras no cabeçalho da página: só no modo estreito
    let sidebar = sidebar_toggle();
    sidebar.set_visible(PAGE_TOGGLES_VISIBLE.with(|v| v.get()));
    PAGE_TOGGLES.with(|l| l.borrow_mut().push(sidebar.downgrade()));
    header.pack_start(&sidebar);
    for w in start {
        header.pack_start(*w);
    }
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .menu_model(&main_menu())
        .tooltip_text("Menu principal")
        .primary(true)
        .build();
    header.pack_end(&menu);
    header.pack_end(&theme_button());
    for w in end {
        header.pack_end(*w);
    }
    header
}
