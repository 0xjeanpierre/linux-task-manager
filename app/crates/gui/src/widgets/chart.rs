//! Gráfico de linha/área em cairo, com histórico dos últimos 60 pontos.
//! A cor vem da propriedade CSS `color` (classes .chart .cpu/.mem/.disk/.net/
//! .gpu/.temp, ver [`KINDS`]), então acompanha o tema claro/escuro sem código extra.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gtk::prelude::*;

pub const POINTS: usize = 60;

/// Classes de cor do gráfico (uma por recurso, em `style.css`). `set_kind`
/// tira todas antes de pôr a nova: uma que sobrasse venceria pela ordem do CSS.
pub const KINDS: [&str; 6] = ["cpu", "mem", "disk", "net", "gpu", "temp"];

#[derive(Debug, Default)]
pub struct History {
    /// Série 0 com área preenchida; as demais só linha tracejada.
    pub series: Vec<VecDeque<f64>>,
    /// Escala fixa (ex.: 100 para %); `None` = automática.
    pub max: Option<f64>,
    /// Uma cor por série (linhas cheias, sem área), como num monitor de
    /// sensores; a cor de cada série é `PALETTE[i % len]`.
    pub multicolor: bool,
}

/// Cores das séries no modo `multicolor` (paleta GNOME).
pub const PALETTE: [(f64, f64, f64); 8] = [
    (0.878, 0.106, 0.141), // vermelho
    (1.000, 0.471, 0.000), // laranja
    (0.965, 0.827, 0.176), // amarelo
    (0.200, 0.820, 0.478), // verde
    (0.208, 0.518, 0.894), // azul
    (0.569, 0.255, 0.675), // roxo
    (0.153, 0.682, 0.682), // ciano
    (0.753, 0.380, 0.796), // rosa
];

impl History {
    pub fn new(series: usize, max: Option<f64>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self { series: vec![VecDeque::with_capacity(POINTS); series], max, multicolor: false }))
    }

    pub fn push(&mut self, values: &[f64]) {
        for (s, v) in self.series.iter_mut().zip(values) {
            if s.len() == POINTS {
                s.pop_front();
            }
            s.push_back(v.max(0.0));
        }
    }

    /// Topo da escala: fixo, ou o maior valor arredondado para cima
    /// (1, 2, 5 × 10ⁿ).
    pub fn scale(&self) -> f64 {
        if let Some(m) = self.max {
            return m;
        }
        let peak = self.series.iter().flatten().copied().fold(0.0, f64::max);
        if peak <= 0.0 {
            return 1.0;
        }
        let mag = 10f64.powf(peak.log10().floor());
        [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|v| *v >= peak).unwrap_or(peak)
    }
}

type Source = Rc<RefCell<Option<Rc<RefCell<History>>>>>;

#[derive(Clone)]
pub struct Chart {
    pub area: gtk::DrawingArea,
    source: Source,
}

impl Chart {
    /// `kind`: classe de cor ("cpu", "mem", "disk", "net"). `mini` sem grade.
    pub fn new(kind: &str, mini: bool) -> Self {
        let area = gtk::DrawingArea::new();
        area.add_css_class("chart");
        area.add_css_class(kind);
        if mini {
            area.add_css_class("mini");
        }
        let source: Source = Rc::new(RefCell::new(None));
        let src = source.clone();
        area.set_draw_func(move |area, cr, w, h| {
            let Some(hist) = src.borrow().clone() else { return };
            draw(area, cr, f64::from(w), f64::from(h), &hist.borrow(), mini);
        });
        Self { area, source }
    }

    pub fn set_history(&self, hist: &Rc<RefCell<History>>) {
        self.source.replace(Some(hist.clone()));
        self.area.queue_draw();
    }

    pub fn set_kind(&self, kind: &str) {
        for k in KINDS {
            self.area.remove_css_class(k);
        }
        self.area.add_css_class(kind);
    }

    pub fn redraw(&self) {
        if self.area.is_mapped() {
            self.area.queue_draw();
        }
    }
}

fn draw(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, hist: &History, mini: bool) {
    let c = area.color();
    let (r, g, b) = (f64::from(c.red()), f64::from(c.green()), f64::from(c.blue()));
    let rgba = |a: f64| cr.set_source_rgba(r, g, b, a);

    rgba(0.05);
    cr.rectangle(0.0, 0.0, w, h);
    let _ = cr.fill();

    if !mini {
        rgba(0.12);
        cr.set_line_width(1.0);
        for i in 1..10 {
            let x = (w * f64::from(i) / 10.0).round() + 0.5;
            cr.move_to(x, 0.0);
            cr.line_to(x, h);
        }
        for i in 1..5 {
            let y = (h * f64::from(i) / 5.0).round() + 0.5;
            cr.move_to(0.0, y);
            cr.line_to(w, y);
        }
        let _ = cr.stroke();
    }

    let top = hist.scale();
    let step = w / (POINTS - 1) as f64;
    for (i, s) in hist.series.iter().enumerate() {
        if s.is_empty() {
            continue;
        }
        let x0 = w - step * (s.len() - 1) as f64;
        let y = |v: f64| h - (v / top).clamp(0.0, 1.0) * (h - 1.0);
        cr.move_to(x0, y(s[0]));
        for (j, v) in s.iter().enumerate().skip(1) {
            cr.line_to(x0 + step * j as f64, y(*v));
        }
        cr.set_line_width(if mini { 1.0 } else { 1.5 });
        if hist.multicolor {
            let (r, g, b) = PALETTE[i % PALETTE.len()];
            cr.set_source_rgba(r, g, b, 1.0);
            let _ = cr.stroke();
        } else if i == 0 {
            let _ = cr.stroke_preserve();
            cr.line_to(w, h);
            cr.line_to(x0, h);
            cr.close_path();
            rgba(0.2);
            let _ = cr.fill();
            rgba(1.0);
            // contorno por cima do preenchimento
            cr.move_to(x0, y(s[0]));
            for (j, v) in s.iter().enumerate().skip(1) {
                cr.line_to(x0 + step * j as f64, y(*v));
            }
            let _ = cr.stroke();
        } else {
            rgba(1.0);
            cr.set_dash(&[4.0, 3.0], 0.0);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
        }
    }

    rgba(if mini { 0.45 } else { 0.6 });
    cr.set_line_width(1.0);
    cr.rectangle(0.5, 0.5, w - 1.0, h - 1.0);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historico_e_escala() {
        let h = History::new(2, None);
        let mut h = h.borrow_mut();
        assert_eq!(h.scale(), 1.0);
        h.push(&[3.0, 40.0]);
        assert_eq!(h.scale(), 50.0);
        h.push(&[700.0, 0.0]);
        assert_eq!(h.scale(), 1000.0);
        for _ in 0..100 {
            h.push(&[1.0, 1.0]);
        }
        assert_eq!(h.series[0].len(), POINTS);
        let fixed = History::new(1, Some(100.0));
        assert_eq!(fixed.borrow().scale(), 100.0);
    }

    /// Toda classe `.chart.<x>` do CSS precisa estar em `KINDS`, senão
    /// `set_kind` não a remove e a cor "gruda" ao trocar de recurso.
    #[test]
    fn kinds_cobre_o_css() {
        let css = include_str!("../../../../data/style.css");
        for part in css.split(".chart.").skip(1) {
            let class: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            if class == "mini" {
                continue;
            }
            assert!(KINDS.contains(&class.as_str()), "classe .chart.{class} fora de KINDS");
        }
    }
}
