//! Preferências do usuário em `~/.config/linux-task-manager/settings.toml`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn id(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
    pub fn from_id(id: &str) -> Self {
        match id {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Intervalo de atualização em ms; 0 = pausado.
    pub interval_ms: u64,
    pub page: String,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// Barra lateral visível (botão de três barras).
    pub sidebar: bool,
    /// Fechar a janela esconde na bandeja do sistema em vez de sair.
    pub tray: bool,
    /// Último recurso clicado em Desempenho ("cpu", "mem", "disk:sda"…),
    /// mostrado como miniatura na bandeja.
    pub tray_resource: String,
    /// Idioma da interface: "system", "pt-BR" ou "en-US".
    pub language: String,
    /// tabela → coluna → visível.
    pub columns: BTreeMap<String, BTreeMap<String, bool>>,
    /// tabela → coluna → largura escolhida pelo usuário (px).
    pub widths: BTreeMap<String, BTreeMap<String, i32>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            interval_ms: 1000,
            page: "processes".into(),
            width: 1100,
            height: 720,
            maximized: false,
            sidebar: true,
            tray: true,
            tray_resource: String::new(),
            language: "system".into(),
            columns: BTreeMap::new(),
            widths: BTreeMap::new(),
        }
    }
}

pub type Shared = Rc<RefCell<Settings>>;

pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let new = base.join("linux-task-manager").join("settings.toml");
    // nome anterior do app: leva as preferências junto, uma vez
    let old = base.join("control-panel").join("settings.toml");
    if !new.exists() && old.exists() {
        let _ = std::fs::create_dir_all(new.parent()?);
        let _ = std::fs::copy(&old, &new);
    }
    Some(new)
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn load() -> Self {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    /// Grava de forma atômica (arquivo temporário + rename).
    pub fn save(&self) {
        let Some(path) = path() else { return };
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(path.parent().expect("caminho com pasta"))?;
            let tmp = path.with_extension("toml.tmp");
            std::fs::write(&tmp, toml::to_string_pretty(self).map_err(std::io::Error::other)?)?;
            std::fs::rename(tmp, &path)
        })();
        if let Err(e) = result {
            eprintln!("não foi possível salvar {}: {e}", path.display());
        }
    }

    pub fn column_visible(&self, table: &str, column: &str, default: bool) -> bool {
        self.columns.get(table).and_then(|t| t.get(column)).copied().unwrap_or(default)
    }

    pub fn set_column_visible(&mut self, table: &str, column: &str, visible: bool) {
        self.columns.entry(table.to_string()).or_default().insert(column.to_string(), visible);
    }

    pub fn column_width(&self, table: &str, column: &str) -> Option<i32> {
        self.widths.get(table).and_then(|t| t.get(column)).copied().filter(|w| *w > 0)
    }

    pub fn set_column_width(&mut self, table: &str, column: &str, width: i32) {
        self.widths.entry(table.to_string()).or_default().insert(column.to_string(), width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_e_volta_e_arquivo_parcial() {
        let mut s = Settings { theme: Theme::Dark, interval_ms: 2000, ..Default::default() };
        s.set_column_visible("processes", "pid", false);
        let back = Settings::parse(&toml::to_string_pretty(&s).unwrap());
        assert_eq!(back, s);
        assert!(!back.column_visible("processes", "pid", true));
        assert!(back.column_visible("processes", "cpu", true));

        let rt = Settings { interval_ms: 100, ..Default::default() };
        assert_eq!(Settings::parse(&toml::to_string_pretty(&rt).unwrap()).interval_ms, 100);

        // campos ausentes e desconhecidos: padrão
        let partial = Settings::parse("theme = \"light\"\nfuturo = 1\n");
        assert_eq!(partial.theme, Theme::Light);
        assert_eq!(partial.interval_ms, 1000);
        assert_eq!(Settings::parse("isso não é toml ["), Settings::default());
    }
}
