//! Arquivos AppStream (`.metainfo.xml` / `.appdata.xml`) dos apps Flatpak.
//!
//! Só as 5 entidades padrão do XML e referências numéricas são resolvidas:
//! entidades declaradas em DOCTYPE nunca são expandidas ("billion laughs").

use quick_xml::XmlVersion;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::reader::Reader;

use crate::util::iso_date_from_unix;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metainfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub summary: Option<String>,
    pub developer: Option<String>,
    pub homepage: Option<String>,
    pub license: Option<String>,
    pub version: Option<String>,
    pub release_date: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Id,
    Name,
    Summary,
    DeveloperName,
    DeveloperNameOld,
    License,
    Homepage,
}

/// Elemento que pode vir repetido com `xml:lang`: vale o sem idioma; se só
/// houver traduções, o primeiro.
#[derive(Default)]
struct Pick {
    plain: Option<String>,
    first: Option<String>,
}

impl Pick {
    fn offer(&mut self, value: Option<String>, localized: bool) {
        if !localized && self.plain.is_none() {
            self.plain.clone_from(&value);
        }
        if self.first.is_none() {
            self.first = value;
        }
    }
    fn get(self) -> Option<String> {
        self.plain.or(self.first)
    }
}

struct Capture {
    field: Field,
    localized: bool,
    depth: usize,
    text: String,
}

fn local_name(e: &BytesStart) -> String {
    String::from_utf8_lossy(e.local_name().as_ref()).into_owned()
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    let a = e.try_get_attribute(name).ok()??;
    a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned())
}

fn resolve_ref(r: &BytesRef) -> Option<char> {
    if r.is_char_ref() {
        return r.resolve_char_ref().ok().flatten();
    }
    match r.as_ref() {
        b"lt" => Some('<'),
        b"gt" => Some('>'),
        b"amp" => Some('&'),
        b"quot" => Some('"'),
        b"apos" => Some('\''),
        _ => None, // entidade declarada no documento: ignorada
    }
}

/// Campos usados pelo painel, ou `None` se o XML for inválido ou não for um
/// componente AppStream.
pub fn parse_metainfo(xml: &str) -> Option<Metainfo> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<String> = Vec::new();
    let mut capture: Option<Capture> = None;

    let mut out = Metainfo::default();
    let (mut name, mut summary, mut dev, mut dev_old) = (Pick::default(), Pick::default(), Pick::default(), Pick::default());
    let mut seen_release = false;
    let mut root_ok = false;

    loop {
        let event = reader.read_event().ok()?;
        let (start, empty) = match &event {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };

        if let Some(e) = start {
            let tag = local_name(e);
            let depth = stack.len();
            let parent = stack.last().map(String::as_str);
            if depth == 0 {
                if tag != "component" && tag != "application" {
                    return None;
                }
                root_ok = true;
            }
            let field = match (depth, parent, tag.as_str()) {
                (1, _, "id") => Some(Field::Id),
                (1, _, "name") => Some(Field::Name),
                (1, _, "summary") => Some(Field::Summary),
                (1, _, "developer_name") => Some(Field::DeveloperNameOld),
                (1, _, "project_license") => Some(Field::License),
                (1, _, "url") if attr(e, "type").as_deref() == Some("homepage") => Some(Field::Homepage),
                (2, Some("developer"), "name") => Some(Field::DeveloperName),
                _ => None,
            };
            if depth == 2 && parent == Some("releases") && tag == "release" && !seen_release {
                seen_release = true;
                out.version = attr(e, "version");
                out.release_date =
                    attr(e, "date").or_else(|| attr(e, "timestamp").and_then(|t| t.parse::<i64>().ok()).map(iso_date_from_unix));
            }
            if let Some(field) = field {
                capture = Some(Capture {
                    field,
                    localized: e.try_get_attribute("xml:lang").ok().flatten().is_some(),
                    depth,
                    text: String::new(),
                });
            }
            if !empty {
                stack.push(tag);
                continue;
            }
        }

        match event {
            Event::Text(t) => {
                if let Some(c) = capture.as_mut() {
                    c.text.push_str(&t.decode().ok()?);
                }
            }
            Event::CData(t) => {
                if let Some(c) = capture.as_mut() {
                    c.text.push_str(&String::from_utf8_lossy(&t));
                }
            }
            Event::GeneralRef(r) => {
                if let (Some(c), Some(ch)) = (capture.as_mut(), resolve_ref(&r)) {
                    c.text.push(ch);
                }
            }
            Event::Empty(_) | Event::End(_) => {
                if matches!(event, Event::End(_)) {
                    stack.pop();
                }
                if capture.as_ref().is_some_and(|c| c.depth == stack.len()) {
                    let c = capture.take().expect("verificado acima");
                    let value = Some(c.text.trim().to_string()).filter(|v| !v.is_empty());
                    match c.field {
                        Field::Id => out.id = out.id.take().or(value),
                        Field::License => out.license = out.license.take().or(value),
                        Field::Homepage => out.homepage = out.homepage.take().or(value),
                        Field::Name => name.offer(value, c.localized),
                        Field::Summary => summary.offer(value, c.localized),
                        Field::DeveloperName => dev.offer(value, c.localized),
                        Field::DeveloperNameOld => dev_old.offer(value, c.localized),
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !root_ok {
        return None;
    }
    out.name = name.get();
    out.summary = summary.get();
    out.developer = dev.get().or(dev_old.get());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0"?>
<component type="desktop-application">
  <id>org.x.Y</id>
  <name xml:lang="de">Ix</name>
  <name>X &amp; Y</name>
  <summary>Sum &#233;</summary>
  <developer_name>Old Dev</developer_name>
  <url type="bugtracker">https://bugs</url>
  <url type="homepage">https://home</url>
  <releases><release version="3.0" timestamp="1700000000"/><release version="2.0"/></releases>
</component>"#;

    #[test]
    fn campos_sem_lang_e_entidades() {
        let m = parse_metainfo(XML).unwrap();
        assert_eq!(m.id.as_deref(), Some("org.x.Y"));
        assert_eq!(m.name.as_deref(), Some("X & Y"));
        assert_eq!(m.summary.as_deref(), Some("Sum é"));
        assert_eq!(m.developer.as_deref(), Some("Old Dev"));
        assert_eq!(m.homepage.as_deref(), Some("https://home"));
        assert_eq!(m.version.as_deref(), Some("3.0"));
        assert_eq!(m.release_date.as_deref(), Some("2023-11-14"));
    }

    #[test]
    fn developer_novo_vence_o_antigo() {
        let m = parse_metainfo(
            "<component><developer id=\"x\"><name>Novo</name></developer><developer_name>Antigo</developer_name></component>",
        )
        .unwrap();
        assert_eq!(m.developer.as_deref(), Some("Novo"));
    }

    #[test]
    fn formato_antigo_e_invalido() {
        assert_eq!(parse_metainfo("<application><id>a</id><name>A</name></application>").unwrap().name.as_deref(), Some("A"));
        assert_eq!(parse_metainfo("<<<não é xml"), None);
        assert_eq!(parse_metainfo("<other/>"), None);
        assert_eq!(parse_metainfo(""), None);
    }

    #[test]
    fn nao_expande_entidades_do_doctype() {
        let evil = r#"<?xml version="1.0"?><!DOCTYPE c [<!ENTITY a "AAAAAAAAAA"><!ENTITY b "&a;&a;&a;&a;&a;">]><component><name>&b;</name></component>"#;
        let m = parse_metainfo(evil);
        assert!(m.is_none() || !m.unwrap().name.unwrap_or_default().contains("AAAA"));
    }
}
