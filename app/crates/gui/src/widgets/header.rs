//! Cabeçalhos: a barra do app (ícone, nome, tema e menu) e a barra de
//! ferramentas de cada página (título, busca e botões).

use adw::prelude::*;
use gtk::gio;

/// Lâmpada acesa no tema claro, apagada (contorno) no escuro "DIM".
pub fn theme_button() -> gtk::Button {
    let button = gtk::Button::builder().tooltip_text(t!("Alternar tema claro / escuro", "Toggle light / dark theme")).build();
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
    for (label, ms) in [
        (t!("Tempo real (0,1 s)", "Real time (0.1 s)"), "100"),
        (t!("Alta (0,5 s)", "High (0.5 s)"), "500"),
        (t!("Normal (1 s)", "Normal (1 s)"), "1000"),
        (t!("Baixa (2 s)", "Low (2 s)"), "2000"),
        (t!("Pausada", "Paused"), "0"),
    ] {
        speed.append(Some(label), Some(&format!("win.interval::{ms}")));
    }
    menu.append_submenu(Some(t!("Velocidade de atualização", "Update speed")), &speed);
    let theme = gio::Menu::new();
    for (label, id) in [(t!("Seguir o sistema", "Follow the system"), "system"), (t!("Claro", "Light"), "light"), (t!("Escuro", "Dark"), "dark")] {
        theme.append(Some(label), Some(&format!("win.theme::{id}")));
    }
    menu.append_submenu(Some(t!("Tema", "Theme")), &theme);
    let lang = gio::Menu::new();
    for (label, id) in [(t!("Seguir o sistema", "Follow the system"), "system"), ("Português (Brasil)", "pt-BR"), ("English (US)", "en-US")] {
        lang.append(Some(label), Some(&format!("win.language::{id}")));
    }
    menu.append_submenu(Some(t!("Idioma", "Language")), &lang);
    menu.append(Some(t!("Fechar para a bandeja", "Close to tray")), Some("win.tray"));
    let about = gio::Menu::new();
    about.append(Some(t!("Sobre o Linux Task Manager", "About Linux Task Manager")), Some("win.about"));
    menu.append_section(None, &about);
    menu
}

/// Botão de três barras (ação win.sidebar).
pub fn sidebar_toggle() -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .icon_name("open-menu-symbolic")
        .action_name("win.sidebar")
        .tooltip_text(t!("Mostrar/ocultar a barra lateral", "Show/hide the sidebar"))
        .build()
}

/// Barra de cima da janela, em toda a largura (como no Gerenciador de
/// Tarefas do Windows): ícone e nome do app à esquerda, tema e menu à
/// direita. Devolve também o botão de três barras, que só aparece no modo
/// estreito (lateral sobreposta); fora dele o botão fica na lateral. O ícone
/// do app vem junto para a sonda de layout (alinhado com os da lateral).
pub fn app_bar() -> (adw::HeaderBar, gtk::ToggleButton, gtk::Image) {
    let bar = adw::HeaderBar::new();
    bar.add_css_class("app-bar");
    // sem título centralizado: o nome do app fica à esquerda
    bar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let toggle = sidebar_toggle();
    toggle.set_visible(false);
    bar.pack_start(&toggle);
    let brand = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    brand.add_css_class("app-brand");
    let icon = gtk::Image::builder().icon_name(crate::APP_ID).pixel_size(16).build();
    brand.append(&icon);
    let name = gtk::Label::new(Some(crate::APP_NAME));
    name.add_css_class("app-name");
    brand.append(&name);
    bar.pack_start(&brand);
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .menu_model(&main_menu())
        .tooltip_text(t!("Menu principal", "Main menu"))
        .primary(true)
        .build();
    bar.pack_end(&menu);
    bar.pack_end(&theme_button());
    (bar, toggle, icon)
}

/// Barra de ferramentas de uma página, logo abaixo da barra do app: o título
/// da página (posto por `content_page`), depois a busca e os botões.
pub struct Head {
    pub tools: gtk::Box,
}

pub fn build(search: Option<&gtk::Widget>, start: &[&gtk::Widget], end: &[&gtk::Widget]) -> Head {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("toolbar");
    row.add_css_class("page-tools");
    for w in start {
        row.append(*w);
    }
    match search {
        Some(s) => {
            s.set_hexpand(true);
            row.append(s);
        }
        None => row.append(&gtk::Box::builder().hexpand(true).build()),
    }
    // `end` vem na ordem do pack_end (de fora para dentro)
    for w in end.iter().rev() {
        row.append(*w);
    }
    Head { tools: row }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_velocidade_inclui_tempo_real() {
        let menu = main_menu();
        let speed = menu.item_link(0, gio::MENU_LINK_SUBMENU).expect("submenu de velocidade");
        let items: Vec<(String, String)> = (0..speed.n_items())
            .map(|i| {
                let action = speed.item_attribute_value(i, "action", None).and_then(|v| v.get::<String>()).unwrap_or_default();
                let target = speed.item_attribute_value(i, "target", None).and_then(|v| v.get::<String>()).unwrap_or_default();
                (action, target)
            })
            .collect();
        assert_eq!(
            items,
            vec![
                ("win.interval".into(), "100".into()),
                ("win.interval".into(), "500".into()),
                ("win.interval".into(), "1000".into()),
                ("win.interval".into(), "2000".into()),
                ("win.interval".into(), "0".into()),
            ]
        );
    }
}
