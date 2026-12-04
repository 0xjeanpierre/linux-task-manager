//! Desinstalação em três passos:
//!  1. plano: itens do sistema ficam de fora, salvo opção explícita;
//!  2. simulação no PackageKit: mostra os dependentes que sairiam junto e
//!     bloqueia se algum deles for do sistema (ex.: remover o nemo levaria
//!     o cinnamon);
//!  3. remoção real (senha pelo polkit). Flatpak pelo próprio flatpak;
//!     programas locais vão para a Lixeira.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use cp_core::inventory::{Item, Scope, Source};
use cp_core::protection::{RemovalPlan, app_folder, is_protected, removal_plan};
use gtk::{gio, glib};

use super::Ctx;
use crate::pkgkit::{self, INFO_INSTALLING, Package};

fn home() -> Option<String> {
    std::env::var("HOME").ok().filter(|h| h.starts_with('/') && h.len() > 1)
}

fn in_home(path: &str) -> bool {
    home().is_some_and(|h| path.starts_with(&format!("{}/", h.trim_end_matches('/'))))
}

fn section(title: &str, lines: &[String], css: Option<&str>) -> gtk::Box {
    const MAX: usize = 12;
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let t = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    t.add_css_class("heading");
    let mut text = lines.iter().take(MAX).cloned().collect::<Vec<_>>().join("\n");
    if lines.len() > MAX {
        text.push_str(&format!("\n… e mais {}", lines.len() - MAX));
    }
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).selectable(true).build();
    if let Some(c) = css {
        t.add_css_class(c);
        l.add_css_class(c);
    }
    b.append(&t);
    b.append(&l);
    b
}

/// O que acontece com um programa local.
struct LocalAction {
    name: String,
    trash: Vec<String>,
    /// Pasta que precisa de administrador (fora da home): só instrução.
    manual: Option<String>,
}

fn local_action(item: &Item, folders: bool) -> LocalAction {
    let mut trash = Vec::new();
    let mut manual = None;
    let desktop = item.details.desktop_file.clone();
    if let Some(d) = &desktop {
        if in_home(d) {
            trash.push(d.clone());
        } else {
            manual = Some(d.clone());
        }
    }
    if let Some(exe) = item.details.executable.as_deref().filter(|e| e.starts_with('/')) {
        let appimage = item.details.format.as_deref() == Some("AppImage");
        match app_folder(exe, home().as_deref()) {
            Some(dir) if in_home(&dir) && (folders || appimage) => {
                if folders {
                    trash.push(dir);
                } else {
                    trash.push(exe.to_string());
                }
            }
            Some(dir) if !in_home(&dir) => manual = Some(dir),
            None if appimage && in_home(exe) => trash.push(exe.to_string()),
            _ => {}
        }
    }
    LocalAction { name: item.name.clone(), trash, manual }
}

fn commands(plan: &RemovalPlan, folders: bool) -> String {
    let mut lines = plan.shell_commands(false);
    for item in &plan.local {
        let a = local_action(item, folders);
        for t in &a.trash {
            lines.push(format!("gio trash '{}'", t.replace('\'', "'\\''")));
        }
        if let Some(m) = &a.manual {
            lines.push(format!("sudo rm -r '{}'", m.replace('\'', "'\\''")));
        }
    }
    lines.join("\n")
}

fn render(body: &gtk::Box, plan: &RemovalPlan, folders: bool) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let names = |v: &[(&Item, String)]| v.iter().map(|(i, t)| format!("{}  ({t})", i.name)).collect::<Vec<_>>();
    if !plan.apt.is_empty() {
        body.append(&section(&format!("Pacotes APT ({})", plan.apt.len()), &names(&plan.apt), None));
    }
    if !plan.flatpak.is_empty() {
        body.append(&section(&format!("Flatpak ({})", plan.flatpak.len()), &names(&plan.flatpak), None));
    }
    if !plan.local.is_empty() {
        let lines: Vec<String> = plan
            .local
            .iter()
            .map(|i| {
                let a = local_action(i, folders);
                let mut s = format!("{} — {} item(ns) para a Lixeira", a.name, a.trash.len());
                if let Some(m) = a.manual {
                    s.push_str(&format!("; {m} precisa ser removido como administrador"));
                }
                s
            })
            .collect();
        body.append(&section(&format!("Programas locais ({})", plan.local.len()), &lines, None));
    }
    let list = |v: &[&Item]| v.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
    if !plan.protected.is_empty() {
        body.append(&section(
            &format!("Ficarão de fora: vieram com o sistema ({})", plan.protected.len()),
            &list(&plan.protected),
            Some("protected-list"),
        ));
    }
    if !plan.preinstalled.is_empty() || !plan.core.is_empty() {
        let mut v = list(&plan.preinstalled);
        v.extend(list(&plan.core));
        v.sort();
        v.dedup();
        body.append(&section("Atenção: itens do sistema incluídos", &v, Some("protected-list")));
    }
    if !plan.invalid.is_empty() {
        body.append(&section("Ignorados (nome inválido)", &list(&plan.invalid), None));
    }
    let cmd = commands(plan, folders);
    if !cmd.is_empty() {
        let label = gtk::Label::builder().label(&cmd).xalign(0.0).wrap(true).selectable(true).build();
        label.add_css_class("monospace");
        let copy = gtk::Button::builder().label("Copiar").halign(gtk::Align::Start).build();
        let c = cmd.clone();
        copy.connect_clicked(move |b| b.clipboard().set_text(&c));
        let inner = gtk::Box::new(gtk::Orientation::Vertical, 6);
        inner.append(&label);
        inner.append(&copy);
        let exp = gtk::Expander::builder().label("Comandos equivalentes (terminal)").child(&inner).build();
        body.append(&exp);
    }
}

/// Widgets do diálogo de progresso: diálogo, texto, barra e spinner.
type ProgressWidgets = (adw::Dialog, gtk::Label, gtk::ProgressBar, gtk::Spinner);

/// Diálogo de progresso (sem botão de fechar enquanto trabalha).
#[derive(Clone)]
struct Progress {
    window: adw::ApplicationWindow,
    state: Rc<RefCell<Option<ProgressWidgets>>>,
}

impl Progress {
    fn new(window: &adw::ApplicationWindow) -> Self {
        Self { window: window.clone(), state: Rc::default() }
    }

    fn show(&self, text: &str, fraction: Option<f64>) {
        if self.state.borrow().is_none() {
            let label = gtk::Label::builder().wrap(true).build();
            let bar = gtk::ProgressBar::new();
            let spinner = gtk::Spinner::builder().spinning(true).width_request(32).height_request(32).build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
            content.set_margin_top(24);
            content.set_margin_bottom(24);
            content.set_margin_start(24);
            content.set_margin_end(24);
            let title = gtk::Label::new(Some("Desinstalando"));
            title.add_css_class("title-3");
            content.append(&title);
            content.append(&spinner);
            content.append(&label);
            content.append(&bar);
            let dialog = adw::Dialog::builder().child(&content).content_width(420).can_close(false).build();
            dialog.present(Some(&self.window));
            self.state.replace(Some((dialog, label, bar, spinner)));
        }
        if let Some((_, label, bar, spinner)) = self.state.borrow().as_ref() {
            label.set_label(text);
            bar.set_visible(fraction.is_some());
            spinner.set_visible(fraction.is_none());
            bar.set_fraction(fraction.unwrap_or(0.0));
        }
    }

    fn fraction(&self, pct: u32) {
        if let Some((_, _, bar, _)) = self.state.borrow().as_ref() {
            if pct <= 100 {
                bar.set_fraction(f64::from(pct) / 100.0);
            } else {
                bar.pulse();
            }
        }
    }

    fn close(&self) {
        if let Some((dialog, ..)) = self.state.take() {
            dialog.force_close();
        }
    }
}

pub fn start(ctx: Rc<Ctx>, selected: Vec<Item>, all: Rc<Vec<Item>>, native: Option<String>, on_done: Rc<dyn Fn()>) {
    glib::spawn_future_local(run(ctx, selected, all, native, on_done));
}

async fn run(ctx: Rc<Ctx>, selected: Vec<Item>, all: Rc<Vec<Item>>, native: Option<String>, on_done: Rc<dyn Fn()>) {
    let include = Rc::new(Cell::new(false));
    let folders = Rc::new(Cell::new(false));
    let n = selected.len();
    let dialog = adw::AlertDialog::new(
        Some(&if n == 1 { format!("Desinstalar “{}”?", selected[0].name) } else { format!("Desinstalar {n} itens?") }),
        Some("Confira o que será feito. Pacotes do sistema pedem sua senha de administrador."),
    );
    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    let options = gtk::ListBox::new();
    options.add_css_class("boxed-list");
    options.set_selection_mode(gtk::SelectionMode::None);
    let include_row = adw::SwitchRow::builder()
        .title("Incluir também itens do sistema")
        .subtitle("Não recomendado: pode quebrar a área de trabalho ou o sistema")
        .build();
    let folders_row = adw::SwitchRow::builder()
        .title("Mover também as pastas dos programas locais para a Lixeira")
        .subtitle("Por padrão vão só o atalho e o AppImage")
        .build();
    let has_protected = selected.iter().any(is_protected);
    let has_folders = selected.iter().any(|i| {
        i.source == Source::Local
            && i.details.executable.as_deref().and_then(|e| app_folder(e, home().as_deref())).is_some_and(|d| in_home(&d))
    });
    include_row.set_visible(has_protected);
    folders_row.set_visible(has_folders);
    options.append(&include_row);
    options.append(&folders_row);
    options.set_visible(has_protected || has_folders);

    let refresh = {
        let (body, dialog, selected, native, include, folders) =
            (body.clone(), dialog.clone(), selected.clone(), native.clone(), include.clone(), folders.clone());
        move || {
            let refs: Vec<&Item> = selected.iter().collect();
            let plan = removal_plan(&refs, native.as_deref(), include.get());
            render(&body, &plan, folders.get());
            dialog.set_response_enabled("remove", !plan.is_empty());
        }
    };
    let r = refresh.clone();
    let inc = include.clone();
    include_row.connect_active_notify(move |row| {
        inc.set(row.is_active());
        r();
    });
    let r = refresh.clone();
    let fol = folders.clone();
    folders_row.connect_active_notify(move |row| {
        fol.set(row.is_active());
        r();
    });

    let outer = gtk::Box::new(gtk::Orientation::Vertical, 14);
    outer.append(&body);
    outer.append(&options);
    let scroller = gtk::ScrolledWindow::builder()
        .child(&outer)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(420)
        .build();
    dialog.set_extra_child(Some(&scroller));
    dialog.add_responses(&[("cancel", "Cancelar"), ("remove", "Desinstalar")]);
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    refresh();
    if dialog.choose_future(Some(&ctx.window)).await != "remove" {
        return;
    }

    let refs: Vec<&Item> = selected.iter().collect();
    let plan = removal_plan(&refs, native.as_deref(), include.get());
    let apt: Vec<String> = plan.apt.iter().map(|(_, t)| t.clone()).collect();
    let flatpaks: Vec<(Scope, String)> = plan.flatpak.iter().map(|(i, r)| (i.scope, r.clone())).collect();
    let locals: Vec<LocalAction> = plan.local.iter().map(|i| local_action(i, folders.get())).collect();
    drop(plan);

    let progress = Progress::new(&ctx.window);
    let mut done = 0usize;
    let mut errors: Vec<String> = Vec::new();

    if !apt.is_empty() {
        match remove_apt(&ctx, &progress, &apt, &all, include.get()).await {
            Ok(Some(count)) => done += count,
            Ok(None) => {}
            Err(e) => errors.push(format!("APT: {e}")),
        }
    }
    for scope in [Scope::System, Scope::User] {
        let refs: Vec<&str> = flatpaks.iter().filter(|(s, _)| *s == scope).map(|(_, r)| r.as_str()).collect();
        if refs.is_empty() {
            continue;
        }
        progress.show("Removendo apps Flatpak…", None);
        match flatpak_uninstall(scope, &refs).await {
            Ok(()) => done += refs.len(),
            Err(e) => errors.push(format!("Flatpak: {e}")),
        }
    }
    for a in &locals {
        progress.show(&format!("Movendo {} para a Lixeira…", a.name), None);
        let mut ok = !a.trash.is_empty();
        for path in &a.trash {
            if let Err(e) = gio::File::for_path(path).trash_future(glib::Priority::DEFAULT).await {
                errors.push(format!("{}: {e}", a.name));
                ok = false;
                break;
            }
        }
        if let Some(m) = &a.manual {
            errors.push(format!("{}: remova {m} como administrador (veja os comandos)", a.name));
        }
        if ok {
            done += 1;
        }
    }
    progress.close();

    if errors.is_empty() {
        ctx.toast(&format!("Desinstalação concluída ({done} item(ns))"));
    } else {
        let d = adw::AlertDialog::new(Some("Nem tudo foi desinstalado"), Some(&errors.join("\n")));
        d.add_response("ok", "Fechar");
        d.present(Some(&ctx.window));
    }
    on_done();
}

/// Retorna quantos pacotes saíram; `None` se o usuário desistiu ou a
/// remoção foi bloqueada pela proteção.
async fn remove_apt(ctx: &Rc<Ctx>, progress: &Progress, targets: &[String], all: &[Item], include: bool) -> Result<Option<usize>, String> {
    progress.show("Verificando o que será removido…", None);
    let resolved = pkgkit::resolve(targets).await;
    let mut ids: Vec<String> = resolved.inspect_err(|_| progress.close())?.into_iter().map(|p| p.id).collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        progress.close();
        return Err("os pacotes não foram encontrados no PackageKit".into());
    }
    let simulated = pkgkit::remove(&ids, true, |_| {}).await;
    progress.close();
    let affected = simulated?;
    let removing: Vec<&Package> = affected.iter().filter(|p| p.info != INFO_INSTALLING).collect();
    let wanted: HashSet<&str> = targets.iter().map(|t| t.split(':').next().unwrap_or(t)).collect();
    let extra: Vec<&&Package> = removing.iter().filter(|p| !wanted.contains(p.name())).collect();
    let item_of = |p: &Package| {
        all.iter().find(|i| i.source == Source::Apt && i.package == p.name() && i.arch.as_deref().is_none_or(|a| a == p.arch()))
    };
    let protected_extra: Vec<String> =
        extra.iter().filter(|p| item_of(p).is_some_and(is_protected)).map(|p| p.name().to_string()).collect();

    if !extra.is_empty() {
        let blocked = !protected_extra.is_empty() && !include;
        let body = if blocked {
            "Entre eles há itens que vieram com o sistema (em vermelho). Por segurança a remoção foi bloqueada. \
             Se tiver certeza, desinstale de novo e marque «Incluir também itens do sistema»."
                .to_string()
        } else {
            format!("Para desinstalar o que você marcou, também serão removidos {} pacotes que dependem deles.", extra.len())
        };
        let dialog = adw::AlertDialog::new(Some("A remoção leva junto outros pacotes"), Some(&body));
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let ok: Vec<String> = extra.iter().map(|p| p.name().to_string()).filter(|n| !protected_extra.contains(n)).collect();
        if !ok.is_empty() {
            content.append(&section("Dependentes", &ok, None));
        }
        if !protected_extra.is_empty() {
            content.append(&section("Vieram com o sistema", &protected_extra, Some("protected-list")));
        }
        let scroller = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(360)
            .build();
        dialog.set_extra_child(Some(&scroller));
        if blocked {
            dialog.add_response("cancel", "Entendi");
        } else {
            dialog.add_responses(&[("cancel", "Cancelar"), ("remove", "Remover todos")]);
            dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
        }
        dialog.set_close_response("cancel");
        if dialog.choose_future(Some(&ctx.window)).await != "remove" {
            return Ok(None);
        }
    }

    progress.show("Removendo pacotes… O sistema pode pedir sua senha.", Some(0.0));
    let p = progress.clone();
    pkgkit::remove(&ids, false, move |pct| p.fraction(pct)).await?;
    Ok(Some(removing.len()))
}

async fn flatpak_uninstall(scope: Scope, refs: &[&str]) -> Result<(), String> {
    // sem --noninteractive: deixa o flatpak pedir a senha pelo polkit
    let mut argv: Vec<&std::ffi::OsStr> = vec!["flatpak".as_ref(), "uninstall".as_ref(), "-y".as_ref()];
    argv.push(if scope == Scope::User { "--user".as_ref() } else { "--system".as_ref() });
    argv.extend(refs.iter().map(|r| std::ffi::OsStr::new(*r)));
    let proc = gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_PIPE)
        .map_err(|e| e.to_string())?;
    let (_, err) = proc.communicate_utf8_future(None).await.map_err(|e| e.to_string())?;
    if proc.exit_status() == 0 { Ok(()) } else { Err(err.map(|e| e.trim().to_string()).unwrap_or_default()) }
}
