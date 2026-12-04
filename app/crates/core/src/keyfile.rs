//! Formato "key file" do freedesktop: atalhos `.desktop`, `metadata` do
//! Flatpak, entradas de autostart.
//! <https://specifications.freedesktop.org/desktop-entry-spec/latest/>

use std::collections::HashMap;

pub type Group = HashMap<String, String>;

#[derive(Clone, Debug, Default)]
pub struct KeyFile {
    groups: HashMap<String, Group>,
}

impl KeyFile {
    pub fn parse(text: &str) -> Self {
        let mut groups: HashMap<String, Group> = HashMap::new();
        let mut current: Option<String> = None;

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
                let name = line[1..line.len() - 1].to_string();
                groups.entry(name.clone()).or_default();
                current = Some(name);
                continue;
            }
            let (Some(group_name), Some(idx)) = (&current, line.find('=')) else {
                continue;
            };
            if idx == 0 {
                continue;
            }
            let key = line[..idx].trim().to_string();
            if let Some(group) = groups.get_mut(group_name) {
                // a primeira ocorrência vence (chaves duplicadas são inválidas na spec)
                group.entry(key).or_insert_with(|| unescape(line[idx + 1..].trim()));
            }
        }
        Self { groups }
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.get(name)
    }
}

/// `\s \n \t \r \\` viram o caractere; `\;` fica escapado para `split_list`.
fn unescape(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let replacement = match chars.peek() {
            Some('s') => " ",
            Some('n') => "\n",
            Some('t') => "\t",
            Some('r') => "\r",
            Some('\\') => "\\",
            Some(';') => "\\;",
            _ => {
                out.push('\\');
                continue;
            }
        };
        out.push_str(replacement);
        chars.next();
    }
    out
}

/// Valor localizado: para "pt_BR.UTF-8" tenta `Key[pt_BR]`, `Key[pt]`, `Key`.
pub fn localized<'a>(group: &'a Group, key: &str, locale: &str) -> Option<&'a str> {
    let lang_country = locale.split(['.', '@']).next().unwrap_or_default();
    let lang = lang_country.split('_').next().unwrap_or_default();
    for tag in [lang_country, lang] {
        if tag.is_empty() {
            continue;
        }
        if let Some(v) = group.get(&format!("{key}[{tag}]")).filter(|v| !v.is_empty()) {
            return Some(v);
        }
    }
    group.get(key).map(String::as_str)
}

/// Lista separada por ";" (Categories, OnlyShowIn…), respeitando `\;`.
pub fn split_list(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for c in value.chars() {
        match c {
            ';' if escaped => {
                cur.pop(); // remove a barra
                cur.push(';');
            }
            ';' => {
                let item = cur.trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
        escaped = c == '\\';
    }
    let item = cur.trim();
    if !item.is_empty() {
        out.push(item.to_string());
    }
    out
}

const MAIN_CATEGORIES: [&str; 13] = [
    "AudioVideo",
    "Audio",
    "Video",
    "Development",
    "Education",
    "Game",
    "Graphics",
    "Network",
    "Office",
    "Science",
    "Settings",
    "System",
    "Utility",
];

#[derive(Clone, Debug, Default)]
pub struct DesktopEntry {
    pub name: Option<String>,
    pub generic_name: Option<String>,
    pub comment: Option<String>,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub categories: Vec<String>,
    pub main_category: Option<String>,
    /// Falso com `NoDisplay=true` ou `Hidden=true`.
    pub visible: bool,
    pub startup_wm_class: Option<String>,
    /// Número de chaves: entre atalhos duplicados, o mais completo vence.
    pub key_count: usize,
}

fn non_empty(v: Option<&str>) -> Option<String> {
    v.filter(|s| !s.is_empty()).map(str::to_string)
}

/// Campos de um `.desktop` do tipo Application (outros tipos: `None`).
pub fn parse_desktop_entry(text: &str, locale: &str) -> Option<DesktopEntry> {
    let kf = KeyFile::parse(text);
    let e = kf.group("Desktop Entry")?;
    if e.get("Type").is_some_and(|t| !t.is_empty() && t != "Application") {
        return None;
    }
    let categories = split_list(e.get("Categories").map(String::as_str).unwrap_or_default());
    let main_category = categories.iter().find(|c| MAIN_CATEGORIES.contains(&c.as_str())).cloned();
    let get = |k: &str| non_empty(e.get(k).map(String::as_str));

    Some(DesktopEntry {
        name: non_empty(localized(e, "Name", locale)),
        generic_name: non_empty(localized(e, "GenericName", locale)),
        comment: non_empty(localized(e, "Comment", locale)),
        icon: get("Icon"),
        exec: get("Exec"),
        try_exec: get("TryExec"),
        categories,
        main_category,
        visible: e.get("NoDisplay").map(String::as_str) != Some("true") && e.get("Hidden").map(String::as_str) != Some("true"),
        startup_wm_class: get("StartupWMClass"),
        key_count: e.len(),
    })
}

/// Programa executado pela entrada: `TryExec`, ou o 1º token de `Exec`
/// ignorando `env VAR=valor -opções`.
pub fn exec_program(entry: &DesktopEntry) -> Option<String> {
    if let Some(t) = &entry.try_exec {
        return Some(t.clone());
    }
    let tokens = tokenize_exec(entry.exec.as_deref()?);
    let mut i = 0;
    if matches!(tokens.first().map(String::as_str), Some("env" | "/usr/bin/env")) {
        i += 1;
        while i < tokens.len() && (is_assignment(&tokens[i]) || tokens[i].starts_with('-')) {
            i += 1;
        }
    }
    tokens.get(i).cloned()
}

fn is_assignment(token: &str) -> bool {
    let Some(eq) = token.find('=') else { return false };
    let mut chars = token[..eq].chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Separa `Exec` em tokens: aspas duplas com escapes, como na spec.
pub fn tokenize_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = exec.chars();

    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                '"' => in_quotes = false,
                _ => cur.push(c),
            }
        } else {
            match c {
                '"' => {
                    in_quotes = true;
                    has_token = true;
                }
                ' ' | '\t' => {
                    if has_token || !cur.is_empty() {
                        tokens.push(std::mem::take(&mut cur));
                    }
                    has_token = false;
                }
                _ => cur.push(c),
            }
        }
    }
    if has_token || !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grupos_comentarios_escapes_primeira_chave() {
        let kf = KeyFile::parse("# c\n[A]\nk=v1\nk=v2\ns=a\\sb\\nc\n[B]\nx = y\n[\n");
        let a = kf.group("A").unwrap();
        assert_eq!(a["k"], "v1");
        assert_eq!(a["s"], "a b\nc");
        assert_eq!(kf.group("B").unwrap()["x"], "y");
    }

    #[test]
    fn localized_pt_br_pt_padrao() {
        let g: Group = [("Name", "Files"), ("Name[pt]", "Ficheiros"), ("Name[pt_BR]", "Arquivos")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(localized(&g, "Name", "pt_BR.UTF-8"), Some("Arquivos"));
        assert_eq!(localized(&g, "Name", "pt_PT"), Some("Ficheiros"));
        assert_eq!(localized(&g, "Name", "de_DE"), Some("Files"));
        assert_eq!(localized(&g, "Name", ""), Some("Files"));
    }

    #[test]
    fn split_list_respeita_escape() {
        assert_eq!(split_list("A;B\\;C;;"), ["A", "B;C"]);
        assert!(split_list("").is_empty());
    }

    #[test]
    fn desktop_entry_categoria_visibilidade_tipo() {
        let e =
            parse_desktop_entry("[Desktop Entry]\nType=Application\nName=X\nCategories=GTK;Network;WebBrowser;\nNoDisplay=true\n", "pt_BR")
                .unwrap();
        assert_eq!(e.main_category.as_deref(), Some("Network"));
        assert!(!e.visible);
        assert!(parse_desktop_entry("[Desktop Entry]\nType=Link\nName=L\n", "").is_none());
        assert!(parse_desktop_entry("sem grupo", "").is_none());
    }

    #[test]
    fn exec_program_tryexec_env_aspas() {
        let e = |exec: Option<&str>, try_exec: Option<&str>| DesktopEntry {
            exec: exec.map(str::to_string),
            try_exec: try_exec.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(exec_program(&e(Some("outro"), Some("/opt/a/bin"))).as_deref(), Some("/opt/a/bin"));
        assert_eq!(exec_program(&e(Some("env FOO=1 BAR=x firefox %u"), None)).as_deref(), Some("firefox"));
        assert_eq!(exec_program(&e(Some("\"/home/u/My Apps/x.AppImage\" %U"), None)).as_deref(), Some("/home/u/My Apps/x.AppImage"));
        assert_eq!(exec_program(&e(None, None)), None);
        assert_eq!(tokenize_exec(r#"a "b \"c\"" """#), ["a", "b \"c\"", ""]);
    }
}
