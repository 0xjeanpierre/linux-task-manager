//! Idioma da interface: português (pt-BR) ou inglês (en-US).
//!
//! O texto fica junto do código, nas duas línguas: `t!("Processos",
//! "Processes")` devolve um `&'static str` e `tf!("{n} itens", "{n} items")`
//! funciona como o `format!`. O compilador confere os dois formatos.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Preferência salva: "system", "pt-BR" ou "en-US".
pub fn apply(pref: &str) {
    let en = match pref {
        "pt-BR" => false,
        "en-US" => true,
        _ => !system_is_portuguese(),
    };
    ENGLISH.store(en, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Idioma do sistema, na ordem do gettext: LANGUAGE, LC_ALL, LC_MESSAGES, LANG.
pub fn system_is_portuguese() -> bool {
    portuguese_from(|k| std::env::var(k).ok())
}

fn portuguese_from(var: impl Fn(&str) -> Option<String>) -> bool {
    for key in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(v) = var(key).filter(|v| !v.is_empty()) {
            // LANGUAGE pode ser uma lista ("pt_BR:en"): vale o primeiro
            let first = v.split(':').next().unwrap_or("");
            if first == "C" || first.starts_with("C.") || first == "POSIX" {
                return false;
            }
            return first.starts_with("pt");
        }
    }
    false
}

/// Texto fixo nas duas línguas.
#[macro_export]
macro_rules! t {
    ($pt:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() { $en } else { $pt }
    };
}

/// `format!` nas duas línguas.
#[macro_export]
macro_rules! tf {
    ($pt:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_en() { format!($en $(, $arg)*) } else { format!($pt $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idioma_do_sistema() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.to_string());
        assert!(portuguese_from(env(&[("LANG", "pt_BR.UTF-8")])));
        assert!(!portuguese_from(env(&[("LANG", "en_US.UTF-8")])));
        assert!(portuguese_from(env(&[("LANGUAGE", "pt_BR:en"), ("LANG", "en_US.UTF-8")])));
        assert!(!portuguese_from(env(&[("LC_ALL", "C"), ("LANG", "pt_BR.UTF-8")])));
        assert!(portuguese_from(env(&[("LANGUAGE", ""), ("LANG", "pt_PT.UTF-8")])));
        assert!(!portuguese_from(env(&[])));
    }
}
