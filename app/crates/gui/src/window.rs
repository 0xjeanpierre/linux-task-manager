//! Janela principal: barra lateral (Gerenciador de tarefas / Painel de
//! controle) + conteúdo da página escolhida.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::pages::connections::ConnectionsPage;
use crate::pages::logs::LogsPage;
use crate::pages::performance::PerformancePage;
use crate::pages::processes::ProcessesPage;
use crate::pages::programs::ProgramsPage;
use crate::pages::services::ServicesPage;
use crate::pages::startup::StartupPage;
use crate::pages::system::SystemPage;
use crate::pages::{Ctx, Page};
use crate::settings::{Settings, Theme};
use crate::tray::{self, Tray};
use crate::{APP_NAME, sampler};

fn apply_theme(theme: Theme) {
    adw::StyleManager::default().set_color_scheme(match theme {
        Theme::System => adw::ColorScheme::Default,
        Theme::Light => adw::ColorScheme::ForceLight,
        Theme::Dark => adw::ColorScheme::ForceDark,
    });
}

fn install_actions(ctx: &Rc<Ctx>) {
    let window = &ctx.window;
    let theme = ctx.settings.borrow().theme;
    let action = gio::SimpleAction::new_stateful("theme", Some(glib::VariantTy::STRING), &theme.id().to_variant());
    let c = ctx.clone();
    action.connect_activate(move |a, param| {
        let Some(id) = param.and_then(|p| p.get::<String>()) else { return };
        a.set_state(&id.to_variant());
        let theme = Theme::from_id(&id);
        apply_theme(theme);
        let mut s = c.settings.borrow_mut();
        s.theme = theme;
        s.save();
    });
    window.add_action(&action);

    // Idioma: o texto é montado na abertura, então troca reiniciando o app
    let language = ctx.settings.borrow().language.clone();
    let action = gio::SimpleAction::new_stateful("language", Some(glib::VariantTy::STRING), &language.to_variant());
    let c = ctx.clone();
    action.connect_activate(move |a, param| {
        let Some(id) = param.and_then(|p| p.get::<String>()) else { return };
        if a.state().and_then(|v| v.get::<String>()).as_deref() == Some(id.as_str()) {
            return;
        }
        a.set_state(&id.to_variant());
        {
            let mut s = c.settings.borrow_mut();
            s.language = id.clone();
            s.save();
        }
        // a mensagem já sai no idioma escolhido
        let was_en = cp_core::i18n::is_en();
        cp_core::i18n::apply(&id);
        let toast = adw::Toast::builder()
            .title(t!("O idioma muda ao reiniciar o app", "The language changes when the app restarts"))
            .button_label(t!("Reiniciar agora", "Restart now"))
            .action_name("win.restart")
            .timeout(0)
            .build();
        cp_core::i18n::apply(if was_en { "en-US" } else { "pt-BR" });
        c.toasts.add_toast(toast);
    });
    window.add_action(&action);
    let action = gio::SimpleAction::new("restart", None);
    let w = window.clone();
    action.connect_activate(move |_, _| {
        crate::RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
        WidgetExt::activate_action(&w, "win.quit", None).ok();
    });
    window.add_action(&action);

    let interval = ctx.settings.borrow().interval_ms.to_string();
    let action = gio::SimpleAction::new_stateful("interval", Some(glib::VariantTy::STRING), &interval.to_variant());
    let c = ctx.clone();
    action.connect_activate(move |a, param| {
        let Some(ms) = param.and_then(|p| p.get::<String>()).and_then(|s| s.parse::<u64>().ok()) else { return };
        a.set_state(&ms.to_string().to_variant());
        c.sampler.set_interval(ms);
        let mut s = c.settings.borrow_mut();
        s.interval_ms = ms;
        s.save();
    });
    window.add_action(&action);

    let action = gio::SimpleAction::new("about", None);
    let w = window.clone();
    action.connect_activate(move |_, _| {
        let about = adw::AboutDialog::builder()
            .application_name(APP_NAME)
            .application_icon(crate::APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments(t!("Gerenciador de tarefas e painel de controle para Linux, feito com GTK 4 e libadwaita.", "Task manager and control panel for Linux, built with GTK 4 and libadwaita."))
            .developer_name("Jean Pierre")
            .developers(["Jean Pierre https://github.com/0xjeanpierre"])
            .website("https://github.com/0xjeanpierre/linux-task-manager")
            .issue_url("https://github.com/0xjeanpierre/linux-task-manager/issues")
            .build();
        about.add_link(t!("GitHub do autor", "Author's GitHub"), "https://github.com/0xjeanpierre");
        about.add_link(t!("Projeto no GitHub", "Project on GitHub"), "https://github.com/0xjeanpierre/linux-task-manager");
        about.present(Some(&w));
    });
    window.add_action(&action);
}

/// Linha da lateral: traço de seleção, ícone e texto (escondido no modo só
/// ícones). O ícone fica sempre na mesma coluna, recolhida ou não.
fn sidebar_row(icon: &str, title: &str) -> (gtk::ListBoxRow, gtk::Image, gtk::Label) {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let pill = gtk::Box::builder().valign(gtk::Align::Center).build();
    pill.add_css_class("nav-pill");
    content.append(&pill);
    let image = gtk::Image::from_icon_name(icon);
    image.add_css_class("nav-icon");
    content.append(&image);
    let label = gtk::Label::builder().label(title).xalign(0.0).build();
    label.add_css_class("nav-label");
    content.append(&label);
    let row = gtk::ListBoxRow::builder().child(&content).tooltip_text(title).build();
    (row, image, label)
}

/// Largura da lateral recolhida (só ícones).
const RAIL_WIDTH: i32 = 56;
/// Largura mínima da lateral completa.
const FULL_WIDTH: i32 = 200;

pub fn activate(app: &adw::Application) {
    if let Some(w) = app.active_window() {
        w.present();
        return;
    }
    let settings = Rc::new(RefCell::new(Settings::load()));
    cp_core::i18n::apply(&settings.borrow().language);
    apply_theme(settings.borrow().theme);
    let (sampler, rx) = sampler::spawn(settings.borrow().interval_ms);

    let (width, height, maximized) = {
        let s = settings.borrow();
        (s.width, s.height, s.maximized)
    };
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(APP_NAME)
        .default_width(width)
        .default_height(height)
        .width_request(360)
        .height_request(400)
        .build();
    if maximized {
        window.maximize();
    }
    let toasts = adw::ToastOverlay::new();
    let ctx = Rc::new(Ctx {
        window: window.clone(),
        toasts: toasts.clone(),
        settings,
        sampler,
        current: RefCell::new(""),
        tray_feed: RefCell::default(),
    });
    let tray_icon: Rc<RefCell<Option<Tray>>> = Rc::default();
    install_actions(&ctx);

    let pages: Vec<Rc<dyn Page>> = vec![
        Rc::new(ProcessesPage::new(ctx.clone())),
        Rc::new(PerformancePage::new(ctx.clone())),
        Rc::new(StartupPage::new(ctx.clone())),
        Rc::new(ServicesPage::new(ctx.clone())),
        Rc::new(LogsPage::new(ctx.clone())),
        Rc::new(ConnectionsPage::new(ctx.clone())),
        Rc::new(ProgramsPage::new(ctx.clone())),
        Rc::new(SystemPage::new(ctx.clone())),
    ];

    // Barra lateral (como no Gerenciador de Tarefas do Windows): o botão de
    // três barras é a primeira linha, na mesma coluna dos ícones das páginas.
    let burger = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    burger.add_css_class("navigation-sidebar");
    burger.add_css_class("nav-burger");
    let (burger_row, burger_icon, burger_label) = sidebar_row("open-menu-symbolic", t!("Recolher/expandir a barra lateral", "Collapse/expand the sidebar"));
    burger_label.set_visible(false);
    burger.append(&burger_row);
    burger.connect_row_activated(|l, _| {
        let _ = WidgetExt::activate_action(l, "win.sidebar", None);
    });
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
    list.add_css_class("navigation-sidebar");
    let mut labels = Vec::new();
    let mut page_icons = Vec::new();
    for p in &pages {
        let (row, icon, label) = sidebar_row(p.icon(), p.title());
        list.append(&row);
        labels.push(label);
        page_icons.push(icon);
    }
    // "Painel de controle" começa em Programas: uma linha separa os grupos
    // (sem títulos, para os ícones não mudarem de altura ao expandir)
    let control_panel = pages.iter().position(|p| p.id() == "programs").unwrap_or(pages.len()) as i32;
    list.set_header_func(move |row, _| {
        let sep = (row.index() == control_panel).then(|| gtk::Separator::new(gtk::Orientation::Horizontal));
        if let Some(s) = &sep {
            s.add_css_class("nav-separator");
        }
        row.set_header(sep.as_ref());
    });
    let sidebar_view = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_view.append(&burger);
    sidebar_view.append(&gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build());
    sidebar_view.set_width_request(200);
    // barra do app, em toda a largura (o ☰ dela só aparece no modo estreito)
    let (app_bar, bar_toggle, app_icon) = crate::widgets::header::app_bar();

    // As páginas ficam numa NavigationView (são NavigationPage); a lateral
    // é recolhível pelo botão de três barras.
    let content = adw::NavigationView::new();
    // painel branco com o canto de cima arredondado, encaixado no "L" cinza
    // formado pela barra do app e pela lateral
    content.add_css_class("app-content");
    content.set_overflow(gtk::Overflow::Hidden);
    content.add(&pages[0].nav());
    let split = adw::OverlaySplitView::builder()
        .sidebar(&sidebar_view)
        .content(&content)
        .min_sidebar_width(200.0)
        .max_sidebar_width(240.0)
        .show_sidebar(true)
        .build();
    split.add_css_class("app-split");

    // Botão de três barras (win.sidebar, bool): na janela larga alterna
    // lateral completa ↔ só ícones (salvo); na estreita mostra/esconde a
    // lateral sobreposta.
    let expanded = Rc::new(Cell::new(ctx.settings.borrow().sidebar));
    let action = gio::SimpleAction::new_stateful("sidebar", None, &expanded.get().to_variant());
    let apply: Rc<dyn Fn()> = {
        let (split, view, expanded, action, win, content) = (
            split.clone(),
            sidebar_view.clone(),
            expanded.clone(),
            action.clone(),
            window.clone(),
            content.clone(),
        );
        Rc::new(move || {
            let narrow = split.is_collapsed();
            // sem espaço para lateral completa + página: fica só com ícones
            // (senão o conteúdo é empurrado para fora da janela)
            let (page_min, _, _, _) = content.measure(gtk::Orientation::Horizontal, -1);
            let width = if win.width() > 0 { win.width() } else { win.default_width() };
            let fits = width >= page_min + FULL_WIDTH;
            let is_rail = !narrow && (!expanded.get() || !fits);
            for label in &labels {
                label.set_visible(!is_rail);
            }
            bar_toggle.set_visible(narrow);
            let (min, max) = if is_rail { (RAIL_WIDTH, RAIL_WIDTH) } else { (FULL_WIDTH, 240) };
            view.set_width_request(min);
            split.set_min_sidebar_width(f64::from(min));
            split.set_max_sidebar_width(f64::from(max));
            if !narrow {
                split.set_show_sidebar(true);
            }
            let state = if narrow { split.shows_sidebar() } else { expanded.get() };
            action.set_state(&state.to_variant());
        })
    };
    let (c, s, e, ap) = (ctx.clone(), split.clone(), expanded.clone(), apply.clone());
    action.connect_change_state(move |_, value| {
        let want = value.and_then(|v| v.get::<bool>()).unwrap_or(true);
        if s.is_collapsed() {
            s.set_show_sidebar(want);
        } else {
            e.set(want);
            let mut st = c.settings.borrow_mut();
            st.sidebar = want;
            st.save();
        }
        ap();
    });
    window.add_action(&action);
    let ap = apply.clone();
    split.connect_collapsed_notify(move |s| {
        if s.is_collapsed() {
            s.set_show_sidebar(false);
        }
        ap();
    });
    let ap = apply.clone();
    split.connect_show_sidebar_notify(move |_| ap());
    apply();
    // Testes (tests/layout.sh): imprime largura da página vs. mínima dela
    if std::env::var_os("CONTROL_PANEL_LAYOUT_CHECK").is_some() {
        let (c, w, s) = (content.clone(), window.clone(), split.clone());
        let icons = [app_icon.clone(), burger_icon.clone(), page_icons[0].clone()];
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            let (min, _, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
            // centro (x) do ícone do app, do ☰ e do 1º ícone de página
            let centers: Vec<String> = icons
                .iter()
                .map(|i| i.compute_bounds(&w).map_or(-1, |b| (b.x() + b.width() / 2.0).round() as i32).to_string())
                .collect();
            println!(
                "layout content={} min={} window={} sidebar={} icons={}",
                c.width(),
                min,
                w.width(),
                if s.is_collapsed() { "overlay" } else if s.min_sidebar_width() <= f64::from(RAIL_WIDTH) { "rail" } else { "full" },
                centers.join(",")
            );
        });
    }
    // redimensionar a janela pode abrir/recolher a lateral automaticamente
    for prop in ["default-width", "maximized", "fullscreened"] {
        let ap = apply.clone();
        window.connect_notify_local(Some(prop), move |_, _| {
            let ap = ap.clone();
            glib::idle_add_local_once(move || ap());
        });
    }
    let ap_page = apply.clone();
    let (c, p, s, nv) = (ctx.clone(), pages.clone(), split.clone(), content.clone());
    list.connect_row_selected(move |_, row| {
        let Some(row) = row else { return };
        let Some(page) = p.get(row.index().max(0) as usize) else { return };
        c.current.replace(page.id());
        let nav = page.nav();
        if nv.visible_page().as_ref() != Some(&nav) {
            nv.replace(&[nav]);
        }
        if s.is_collapsed() {
            s.set_show_sidebar(false);
        }
        page.shown();
        let ap = ap_page.clone();
        glib::idle_add_local_once(move || ap());
        let mut st = c.settings.borrow_mut();
        if st.page != page.id() {
            st.page = page.id().to_string();
            st.save();
        }
    });
    // CONTROL_PANEL_PAGE=<id> abre direto numa página (testes)
    let start = std::env::var("CONTROL_PANEL_PAGE").unwrap_or_else(|_| ctx.settings.borrow().page.clone());
    let index = pages.iter().position(|p| p.id() == start).unwrap_or(0);
    list.select_row(list.row_at_index(index as i32).as_ref());

    let outer = adw::ToolbarView::new();
    outer.add_top_bar(&app_bar);
    outer.set_content(Some(&split));
    toasts.set_child(Some(&outer));
    window.set_content(Some(&toasts));
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        700.0,
        adw::LengthUnit::Sp,
    ));
    bp.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(bp);

    // Amostras do /proc → páginas
    let (p, c, icon) = (pages.clone(), ctx.clone(), tray_icon.clone());
    glib::spawn_future_local(async move {
        while let Ok(snap) = rx.recv().await {
            for page in &p {
                page.on_snapshot(&snap);
            }
            if let (Some(t), Some(feed)) = (icon.borrow().as_ref(), c.tray_feed.borrow().clone()) {
                t.set_feed(feed);
            }
        }
    });

    // Bandeja do sistema: com a opção ligada, fechar só esconde a janela
    let (tray_tx, tray_rx) = async_channel::unbounded::<tray::Cmd>();
    let quitting = Rc::new(std::cell::Cell::new(false));
    // Ctrl+Q: encerra de verdade (ignora "Fechar para a bandeja")
    let quit = gio::SimpleAction::new("quit", None);
    let (w, q) = (window.clone(), quitting.clone());
    quit.connect_activate(move |_, _| {
        q.set(true);
        w.close();
    });
    window.add_action(&quit);
    app.set_accels_for_action("win.quit", &["<Control>q"]);
    // O ícone fica na bandeja sempre; a opção só decide o que o X faz
    match Tray::spawn(tray_tx.clone()) {
        Ok(t) => {
            tray_icon.replace(Some(t));
        }
        Err(e) => eprintln!("bandeja do sistema indisponível: {e}"),
    }
    let enabled = ctx.settings.borrow().tray;
    let action = gio::SimpleAction::new_stateful("tray", None, &enabled.to_variant());
    let (c, icon) = (ctx.clone(), tray_icon.clone());
    action.connect_change_state(move |a, value| {
        let on = value.and_then(|v| v.get::<bool>()).unwrap_or(false);
        if on && icon.borrow().is_none() {
            c.toasts.add_toast(adw::Toast::new(t!("Bandeja do sistema indisponível nesta sessão", "System tray unavailable in this session")));
            return;
        }
        a.set_state(&on.to_variant());
        let mut s = c.settings.borrow_mut();
        s.tray = on;
        s.save();
    });
    window.add_action(&action);
    let (w, q) = (window.clone(), quitting.clone());
    glib::spawn_future_local(async move {
        while let Ok(cmd) = tray_rx.recv().await {
            match cmd {
                tray::Cmd::Show => w.present(),
                tray::Cmd::Quit => {
                    q.set(true);
                    w.close();
                }
            }
        }
    });

    let c = ctx.clone();
    window.connect_close_request(move |w| {
        let mut s = c.settings.borrow_mut();
        s.maximized = w.is_maximized();
        if !s.maximized {
            s.width = w.default_width();
            s.height = w.default_height();
        }
        s.save();
        let to_tray = s.tray && tray_icon.borrow().is_some();
        drop(s);
        if to_tray && !quitting.get() {
            w.set_visible(false);
            return glib::Propagation::Stop;
        }
        tray_icon.replace(None);
        glib::Propagation::Proceed
    });
    window.present();
}
