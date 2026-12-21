//! Ícone na bandeja do sistema (StatusNotifierItem via D-Bus, crate `ksni`).
//! No GNOME depende da extensão "AppIndicator"; KDE, XFCE, Cinnamon etc.
//! têm suporte nativo.

use ksni::blocking::{Handle, TrayMethods};

use crate::{APP_ID, APP_NAME};

/// Pedidos do ícone para a janela (thread do D-Bus → thread do GTK).
pub enum Cmd {
    Show,
    Quit,
}

/// Dados da miniatura: série de valores (mais antigo → mais novo).
#[derive(Clone, Debug, PartialEq)]
pub struct Feed {
    /// "cpu", "mem", "disk", "net" ou "temp" (define a cor).
    pub kind: &'static str,
    pub values: Vec<f64>,
    /// Topo da escala.
    pub max: f64,
    /// Dica ao passar o mouse.
    pub label: String,
}

struct AppTray {
    tx: async_channel::Sender<Cmd>,
    feed: Option<Feed>,
}

const SIZE: usize = 32;

fn color(kind: &str) -> (u8, u8, u8) {
    match kind {
        "cpu" => (0x62, 0xa0, 0xea),
        "mem" => (0x91, 0x41, 0xac),
        "disk" => (0x33, 0xd1, 0x7a),
        "net" => (0xff, 0x78, 0x00),
        "gpu" => (0x21, 0x90, 0xa4),
        _ => (0xe0, 0x1b, 0x24),
    }
}

/// Gráfico de área 32×32 em ARGB32 (ordem de bytes A, R, G, B).
fn render(feed: &Feed) -> ksni::Icon {
    let (r, g, b) = color(feed.kind);
    let mut px = vec![[0u8; 4]; SIZE * SIZE];
    let set = |px: &mut Vec<[u8; 4]>, x: usize, y: usize, c: [u8; 4]| px[y * SIZE + x] = c;
    // fundo escuro com borda na cor do recurso
    for y in 0..SIZE {
        for x in 0..SIZE {
            let edge = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            set(&mut px, x, y, if edge { [255, r, g, b] } else { [235, 0x24, 0x24, 0x24] });
        }
    }
    let inner = SIZE - 2;
    let max = if feed.max > 0.0 { feed.max } else { 1.0 };
    // um ponto por coluna: as últimas `inner` amostras, alinhadas à direita
    let start = feed.values.len().saturating_sub(inner);
    let vals = &feed.values[start..];
    let offset = inner - vals.len();
    for (i, v) in vals.iter().enumerate() {
        let x = 1 + offset + i;
        let h = ((v / max).clamp(0.0, 1.0) * inner as f64).round() as usize;
        for k in 0..h {
            let y = SIZE - 2 - k;
            let top = k + 1 == h;
            set(&mut px, x, y, if top { [255, r, g, b] } else { [255, r / 2 + 20, g / 2 + 20, b / 2 + 20] });
        }
    }
    ksni::Icon { width: SIZE as i32, height: SIZE as i32, data: px.concat() }
}

impl ksni::Tray for AppTray {
    fn id(&self) -> String {
        APP_ID.into()
    }
    fn title(&self) -> String {
        APP_NAME.into()
    }
    fn icon_name(&self) -> String {
        // sem dados ainda: ícone do app
        if self.feed.is_some() { String::new() } else { APP_ID.into() }
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.feed.as_ref().map(render).into_iter().collect()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let description = self.feed.as_ref().map(|f| f.label.clone()).unwrap_or_default();
        ksni::ToolTip { title: APP_NAME.into(), description, ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send_blocking(Cmd::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: t!("Mostrar", "Show").into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send_blocking(Cmd::Show);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: t!("Sair", "Quit").into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send_blocking(Cmd::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct Tray(Handle<AppTray>);

impl Tray {
    /// Falha se não houver um host de bandeja (StatusNotifierWatcher).
    pub fn spawn(tx: async_channel::Sender<Cmd>) -> Result<Self, String> {
        AppTray { tx, feed: None }.spawn().map(Tray).map_err(|e| e.to_string())
    }
}

impl Tray {
    /// Atualiza a miniatura (só avisa o painel se algo mudou).
    pub fn set_feed(&self, feed: Feed) {
        self.0.update(|t| {
            if t.feed.as_ref() != Some(&feed) {
                t.feed = Some(feed);
            }
        });
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miniatura_tem_32x32_argb() {
        let feed = Feed { kind: "cpu", values: vec![0.0, 50.0, 100.0], max: 100.0, label: String::new() };
        let icon = render(&feed);
        assert_eq!(icon.data.len(), SIZE * SIZE * 4);
        // última coluna interna cheia até o topo (100%)
        let at = |x: usize, y: usize| &icon.data[(y * SIZE + x) * 4..][..4];
        let (r, g, b) = color("cpu");
        assert_eq!(at(SIZE - 2, 1), &[255, r, g, b]);
        assert_eq!(color("cpu"), (0x62, 0xa0, 0xea), "CPU: azul claro, igual ao .chart do style.css");
    }
}
