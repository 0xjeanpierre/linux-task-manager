//! Formato "control" do Debian (parecido com RFC 822), usado em
//! `/var/lib/dpkg/status`, `/var/lib/apt/extended_states` e no
//! `initial-status.gz` do instalador.
//!
//! Estrofes são separadas por linha em branco; linhas que começam com espaço
//! ou tab continuam o campo anterior; " ." representa uma linha vazia.

use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct Stanza {
    fields: HashMap<String, String>,
}

impl Stanza {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }
}

/// Iterador de estrofes sobre o texto (sem copiar o arquivo inteiro).
pub struct Stanzas<'a> {
    lines: std::str::Lines<'a>,
}

pub fn parse_stanzas(text: &str) -> Stanzas<'_> {
    Stanzas { lines: text.lines() }
}

impl Iterator for Stanzas<'_> {
    type Item = Stanza;

    fn next(&mut self) -> Option<Stanza> {
        let mut stanza = Stanza::default();
        let mut last_key: Option<String> = None;

        for line in self.lines.by_ref() {
            if line.trim().is_empty() {
                if !stanza.fields.is_empty() {
                    return Some(stanza);
                }
                last_key = None;
                continue;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                if let Some(value) = last_key.as_ref().and_then(|k| stanza.fields.get_mut(k)) {
                    let cont = &line[1..];
                    value.push('\n');
                    if cont.trim() != "." {
                        value.push_str(cont);
                    }
                }
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            match line.find(':') {
                Some(idx) if idx > 0 => {
                    let key = line[..idx].trim().to_string();
                    stanza.fields.insert(key.clone(), line[idx + 1..].trim().to_string());
                    last_key = Some(key);
                }
                _ => {}
            }
        }

        (!stanza.fields.is_empty()).then_some(stanza)
    }
}

/// Instalado quando o 3º token de `Status` é "installed".
pub fn is_installed(stanza: &Stanza) -> bool {
    stanza.get("Status").and_then(|s| s.split_whitespace().nth(2)) == Some("installed")
}

/// Primeira linha de `Description` (a "sinopse").
pub fn synopsis(description: Option<&str>) -> Option<String> {
    let first = description?.lines().next()?.trim();
    (!first.is_empty()).then(|| first.to_string())
}

/// Conjunto de "pacote:arquitetura" que o apt marcou como instalados
/// automaticamente (dependências), lido de `extended_states`.
pub fn parse_auto_installed(text: &str) -> HashSet<String> {
    parse_stanzas(text)
        .filter(|s| s.get("Auto-Installed") == Some("1"))
        .filter_map(|s| Some(format!("{}:{}", s.get("Package")?, s.get("Architecture").unwrap_or(""))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuacao_e_ponto() {
        let s = parse_stanzas("Package: a\nDescription: short\n long line\n .\n more\n").next().unwrap();
        assert_eq!(s.get("Package"), Some("a"));
        assert_eq!(s.get("Description"), Some("short\nlong line\n\nmore"));
        assert_eq!(synopsis(s.get("Description")).as_deref(), Some("short"));
    }

    #[test]
    fn separa_estrofes_e_aceita_crlf() {
        let names: Vec<String> =
            parse_stanzas("Package: a\r\n\r\nPackage: b\r\n\n\n").map(|s| s.get("Package").unwrap().to_string()).collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn installed_so_com_estado_installed() {
        let st = |status: &str| parse_stanzas(&format!("Status: {status}\n")).next().unwrap();
        assert!(is_installed(&st("install ok installed")));
        assert!(!is_installed(&st("deinstall ok config-files")));
        assert!(!is_installed(&st("install ok half-configured")));
        assert!(!is_installed(&parse_stanzas("Package: x\n").next().unwrap()));
    }

    #[test]
    fn auto_installed_por_pacote_e_arquitetura() {
        let auto = parse_auto_installed(
            "Package: x\nArchitecture: amd64\nAuto-Installed: 1\n\nPackage: y\nArchitecture: amd64\nAuto-Installed: 0\n",
        );
        assert!(auto.contains("x:amd64"));
        assert!(!auto.contains("y:amd64"));
        assert!(parse_auto_installed("").is_empty());
    }
}
