//! Fontes da aba Logs: journal do systemd (`journalctl -o json`), o
//! arquivo `/var/log/syslog` e o buffer do kernel (`dmesg -T`).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::process::Command;

use gtk::glib;

pub const SYSLOG: &str = "/var/log/syslog";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Journal,
    Syslog,
    Dmesg,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Journal, Source::Syslog, Source::Dmesg];
    pub fn label(self) -> &'static str {
        match self {
            Source::Journal => "Journal (systemd)",
            Source::Syslog => "Syslog (/var/log/syslog)",
            Source::Dmesg => "Kernel (dmesg -T)",
        }
    }
    /// O syslog em texto não traz o nível de cada linha.
    pub fn has_levels(self) -> bool {
        self != Source::Syslog
    }
}

/// Uma linha do journal, já com os campos que a tabela mostra.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Microssegundos desde 1970 (UTC).
    pub time_us: i64,
    /// Data já em texto (syslog e dmesg); vazio = formatar `time_us`.
    pub time_text: String,
    /// 0 (emerg) … 7 (debug); 6 (info) quando ausente.
    pub priority: u8,
    /// Programa que gerou (SYSLOG_IDENTIFIER, ou _COMM).
    pub source: String,
    /// Unidade do systemd, quando houver.
    pub unit: String,
    pub message: String,
}

/// O que buscar: os últimos `limit` registros com nível ≤ `max_priority`
/// e, se `search` não for vazio, que contenham o texto (sem diferenciar
/// maiúsculas; procura no journal inteiro, não só nos já carregados).
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub source: Source,
    pub limit: u32,
    pub max_priority: u8,
    pub search: String,
    /// Botão "Limpar": só registros a partir deste instante (µs desde 1970).
    pub since_us: Option<i64>,
}

pub fn priority_name(p: u8) -> &'static str {
    match p {
        0 => t!("Emergência", "Emergency"),
        1 => t!("Alerta", "Alert"),
        2 => t!("Crítico", "Critical"),
        3 => t!("Erro", "Error"),
        4 => t!("Aviso", "Warning"),
        5 => t!("Notícia", "Notice"),
        6 => t!("Info", "Info"),
        _ => t!("Depuração", "Debug"),
    }
}

/// Argumentos do journalctl (mais novos primeiro).
pub fn args(q: &Query) -> Vec<String> {
    let mut a: Vec<String> = ["--no-pager", "-o", "json", "-r"].map(String::from).to_vec();
    a.push(format!("--lines={}", q.limit.max(1)));
    if q.max_priority < 7 {
        a.push(format!("--priority=0..{}", q.max_priority));
    }
    if let Some(us) = q.since_us {
        a.push(format!("--since=@{}", us / 1_000_000));
    }
    let s = q.search.trim();
    if !s.is_empty() {
        // texto literal, não regex: escapa os metacaracteres do PCRE2
        let mut re = String::new();
        for c in s.chars() {
            if "\\.^$|?*+()[]{}".contains(c) {
                re.push('\\');
            }
            re.push(c);
        }
        a.push(format!("--grep={re}"));
        a.push("--case-sensitive=false".into());
    }
    a
}

fn text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        // campos binários vêm como lista de bytes
        serde_json::Value::Array(b) => {
            let bytes: Vec<u8> = b.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => None,
    }
}

pub fn parse_line(line: &str) -> Option<Entry> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let field = |k: &str| v.get(k).and_then(text);
    Some(Entry {
        time_us: field("__REALTIME_TIMESTAMP")?.parse().ok()?,
        time_text: String::new(),
        priority: field("PRIORITY").and_then(|p| p.parse().ok()).unwrap_or(6),
        source: field("SYSLOG_IDENTIFIER").or_else(|| field("_COMM")).unwrap_or_default(),
        unit: field("_SYSTEMD_UNIT").or_else(|| field("_SYSTEMD_USER_UNIT")).unwrap_or_default(),
        message: field("MESSAGE").unwrap_or_default().trim_end().to_string(),
    })
}

/// Linha do syslog: `2026-11-29T00:00:03.479071-03:00 host prog[pid]: msg`.
pub fn parse_syslog(line: &str) -> Option<Entry> {
    let (stamp, rest) = line.split_once(' ')?;
    let (_host, rest) = rest.split_once(' ')?;
    let (tag, message) = rest.split_once(": ").unwrap_or(("", rest));
    let time_text = match (stamp.get(0..10), stamp.get(11..19)) {
        (Some(d), Some(t)) if stamp.as_bytes().get(10) == Some(&b'T') => {
            let p: Vec<&str> = d.split('-').collect();
            if p.len() == 3 {
                // dd/mm/aaaa ou mm/dd/yyyy, conforme o idioma
                let (a, b) = if cp_core::i18n::is_en() { (p[1], p[2]) } else { (p[2], p[1]) };
                format!("{a}/{b}/{} {t}", p[0])
            } else {
                stamp.to_string()
            }
        }
        _ => stamp.to_string(),
    };
    let time_us = glib::DateTime::from_iso8601(stamp, None).map(|d| d.to_unix() * 1_000_000).unwrap_or(0);
    Some(Entry {
        time_us,
        time_text,
        priority: 6,
        source: tag.split('[').next().unwrap_or(tag).to_string(),
        unit: String::new(),
        message: message.trim_end().to_string(),
    })
}

/// Linha do `dmesg -x`: `kern  :info  : [  123.456789] msg`. O instante vem
/// de `boot_us` (hora do boot) + segundos desde o boot, e é mostrado como no
/// `dmesg -T`. Não usamos o `-T` do próprio dmesg: depois de suspender ele
/// erra a hora (fica horas à frente) e o "Limpar" não filtrava nada.
pub fn parse_dmesg(line: &str, boot_us: i64) -> Option<Entry> {
    let (facility, rest) = line.split_once(':')?;
    let (level, rest) = rest.split_once(':')?;
    let rest = rest.trim_start();
    let (secs, message) = match rest.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((t, m)) => (t.trim().parse::<f64>().ok(), m),
        None => (None, rest),
    };
    let priority = match level.trim() {
        "emerg" => 0,
        "alert" => 1,
        "crit" => 2,
        "err" => 3,
        "warn" => 4,
        "notice" => 5,
        "info" => 6,
        _ => 7,
    };
    let time_us = secs.map(|s| boot_us + (s * 1e6) as i64).unwrap_or(0);
    Some(Entry {
        time_us,
        time_text: if secs.is_some() { dmesg_text(time_us) } else { String::new() },
        priority,
        source: facility.trim().to_string(),
        unit: String::new(),
        message: message.trim_end().to_string(),
    })
}

/// Hora local no estilo do `dmesg -T`: `Thu Dec  3 13:36:17 2026`.
fn dmesg_text(us: i64) -> String {
    glib::DateTime::from_unix_local(us / 1_000_000)
        .ok()
        .and_then(|d| {
            const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let day = DAYS.get(d.day_of_week() as usize - 1)?;
            let mon = MONTHS.get(d.month() as usize - 1)?;
            Some(format!("{day} {mon} {:2} {:02}:{:02}:{:02} {}", d.day_of_month(), d.hour(), d.minute(), d.second(), d.year()))
        })
        .unwrap_or_default()
}

/// Hora do boot (µs desde 1970): agora − tempo ligado (`/proc/uptime`, que
/// conta como o relógio do dmesg).
fn boot_time_us() -> i64 {
    let up = std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok());
    glib::real_time() - (up.unwrap_or(0.0) * 1e6) as i64
}

fn matches(line: &str, needle_lower: &str) -> bool {
    needle_lower.is_empty() || line.to_lowercase().contains(needle_lower)
}

/// Últimas `limit` linhas de `lines` que contêm o texto (mais novas primeiro).
fn last_matching<'a>(lines: impl Iterator<Item = &'a str>, q: &Query, parse: impl Fn(&str) -> Option<Entry>) -> Vec<Entry> {
    let needle = q.search.trim().to_lowercase();
    let mut keep: VecDeque<Entry> = VecDeque::new();
    for line in lines {
        if !matches(line, &needle) {
            continue;
        }
        let Some(e) = parse(line) else { continue };
        if e.priority > q.max_priority || q.since_us.is_some_and(|s| e.time_us < s) {
            continue;
        }
        if keep.len() == q.limit.max(1) as usize {
            keep.pop_front();
        }
        keep.push_back(e);
    }
    keep.into_iter().rev().collect()
}

/// Syslog: sem busca lê só o fim do arquivo; com busca varre o arquivo todo.
pub fn read_syslog(path: &str, q: &Query) -> Result<Vec<Entry>, String> {
    let mut file = std::fs::File::open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            tf!("Sem permissão para ler {path} (o usuário precisa estar no grupo \"adm\").", "No permission to read {path} (the user must be in the \"adm\" group).")
        } else {
            format!("{path}: {e}")
        }
    })?;
    let limit = q.limit.max(1) as usize;
    if q.search.trim().is_empty() {
        // volta do fim em blocos até ter linhas suficientes
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let mut start = len;
        let mut buf: Vec<u8> = Vec::new();
        while start > 0 && buf.iter().filter(|b| **b == b'\n').count() <= limit {
            let step = (64 * 1024).min(start);
            start -= step;
            let mut chunk = vec![0; step as usize];
            file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            file.read_exact(&mut chunk).map_err(|e| e.to_string())?;
            chunk.extend_from_slice(&buf);
            buf = chunk;
        }
        let text = String::from_utf8_lossy(&buf);
        let mut lines: Vec<&str> = text.lines().collect();
        if start > 0 && !lines.is_empty() {
            lines.remove(0); // primeira linha do bloco pode estar cortada
        }
        return Ok(last_matching(lines.into_iter(), q, parse_syslog));
    }
    let mut all = Vec::new();
    let needle = q.search.trim().to_lowercase();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { continue };
        if matches(&line, &needle) {
            all.push(line);
        }
    }
    Ok(last_matching(all.iter().map(String::as_str), q, parse_syslog))
}

pub fn read_dmesg(q: &Query) -> Result<Vec<Entry>, String> {
    let out = Command::new("dmesg").arg("-x").output().map_err(|e| format!("dmesg: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.contains("ermission") || err.contains("Operation not permitted") {
            tf!("{err}\nO kernel restringe o dmesg (kernel.dmesg_restrict = 1).", "{err}\nThe kernel restricts dmesg (kernel.dmesg_restrict = 1).")
        } else {
            err
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let boot = boot_time_us();
    Ok(last_matching(text.lines(), q, |l| parse_dmesg(l, boot)))
}

/// Lê a fonte pedida (bloqueante: chamar fora da thread do GTK).
pub fn read(q: &Query) -> Result<Vec<Entry>, String> {
    match q.source {
        Source::Journal => read_journal(q),
        Source::Syslog => read_syslog(SYSLOG, q),
        Source::Dmesg => read_dmesg(q),
    }
}

fn read_journal(q: &Query) -> Result<Vec<Entry>, String> {
    let out = Command::new("journalctl").args(args(q)).output().map_err(|e| format!("journalctl: {e}"))?;
    // sem resultados na busca o journalctl sai com 1 e nada no stdout
    if !out.status.success() && out.stdout.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return if err.is_empty() || err.contains("No entries") { Ok(Vec::new()) } else { Err(err) };
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_line).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_linha_json() {
        let l = r#"{"__REALTIME_TIMESTAMP":"1764770000000000","PRIORITY":"3","SYSLOG_IDENTIFIER":"kernel","MESSAGE":"usb 1-3: falhou\n"}"#;
        let e = parse_line(l).unwrap();
        assert_eq!(e.time_us, 1_764_770_000_000_000);
        assert_eq!(e.priority, 3);
        assert_eq!(e.source, "kernel");
        assert_eq!(e.message, "usb 1-3: falhou");
    }

    #[test]
    fn mensagem_binaria_e_campos_ausentes() {
        let l = r#"{"__REALTIME_TIMESTAMP":"5","_COMM":"app","MESSAGE":[111,105,255]}"#;
        let e = parse_line(l).unwrap();
        assert_eq!(e.priority, 6);
        assert_eq!(e.source, "app");
        assert!(e.message.starts_with("oi"));
        assert!(parse_line("lixo").is_none());
        assert!(parse_line(r#"{"MESSAGE":"sem data"}"#).is_none());
    }

    #[test]
    fn argumentos() {
        let q = Query { source: Source::Journal, limit: 200, max_priority: 7, search: String::new(), since_us: None };
        assert_eq!(args(&q), ["--no-pager", "-o", "json", "-r", "--lines=200"]);
        let q = Query { source: Source::Journal, limit: 50, max_priority: 3, search: " a.b (x) ".into(), since_us: None };
        let a = args(&q);
        assert!(a.contains(&"--priority=0..3".to_string()));
        assert!(a.contains(&r"--grep=a\.b \(x\)".to_string()));
        assert!(a.contains(&"--case-sensitive=false".to_string()));
    }

    /// Usa o journal real (rodado pela suíte tests/run.sh).
    #[test]
    #[ignore = "precisa do journal e do logger"]
    fn busca_no_journal_real() {
        let token = format!("ltm-teste-{}", std::process::id());
        let ok = Command::new("logger").args(["-t", "ltm-teste", &format!("Mensagem {token} (a.b)")]).status().unwrap();
        assert!(ok.success());
        let q =
            Query { source: Source::Journal, limit: 5, max_priority: 7, search: format!("{} (A.B)", token.to_uppercase()), since_us: None };
        let mut found = Vec::new();
        for _ in 0..20 {
            found = read(&q).unwrap();
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(found.len(), 1, "busca sem diferenciar maiúsculas e com texto literal");
        assert_eq!(found[0].source, "ltm-teste");
        assert!(found[0].message.contains(&token));
        // limite N: nunca mais que o pedido
        let q = Query { source: Source::Journal, limit: 3, max_priority: 7, search: String::new(), since_us: None };
        assert!(read(&q).unwrap().len() <= 3);
        // nada encontrado não é erro
        let q = Query { source: Source::Journal, limit: 3, max_priority: 7, search: "zz-nao-existe-zz-9f8e".into(), since_us: None };
        assert_eq!(read(&q).unwrap(), Vec::new());
    }

    #[test]
    fn le_syslog_e_dmesg() {
        let e = parse_syslog("2026-11-29T00:00:03.479071-03:00 aspire systemd[1]: rsyslog.service: ok").unwrap();
        assert_eq!(e.time_text, "29/11/2026 00:00:03");
        assert_eq!(e.source, "systemd");
        assert_eq!(e.message, "rsyslog.service: ok");
        let boot = glib::DateTime::from_local(2026, 12, 3, 13, 0, 0.0).unwrap().to_unix() * 1_000_000;
        let d = parse_dmesg("kern  :err   : [ 2177.500000] usb 1-3: falhou", boot).unwrap();
        assert_eq!((d.priority, d.source.as_str()), (3, "kern"));
        assert_eq!(d.time_text, "Thu Dec  3 13:36:17 2026");
        assert_eq!(d.message, "usb 1-3: falhou");
    }

    #[test]
    fn syslog_ultimos_n_e_busca() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("syslog");
        let mut text = String::new();
        for i in 0..5000 {
            text.push_str(&format!("2026-12-03T10:00:00.0-03:00 h prog[1]: linha {i}{}\n", if i % 1000 == 7 { " ALVO" } else { "" }));
        }
        std::fs::write(&p, text).unwrap();
        let path = p.to_str().unwrap();
        let q = Query { source: Source::Syslog, limit: 3, max_priority: 7, search: String::new(), since_us: None };
        let got: Vec<String> = read_syslog(path, &q).unwrap().into_iter().map(|e| e.message).collect();
        assert_eq!(got, ["linha 4999", "linha 4998", "linha 4997"]);
        let q = Query { search: "alvo".into(), limit: 2, ..q };
        let got: Vec<String> = read_syslog(path, &q).unwrap().into_iter().map(|e| e.message).collect();
        assert_eq!(got, ["linha 4007 ALVO", "linha 3007 ALVO"]);
    }

    /// Syslog e dmesg reais (rodado pela suíte tests/run.sh).
    #[test]
    #[ignore = "precisa de /var/log/syslog e dmesg legíveis"]
    fn busca_no_journal_real_syslog_e_dmesg() {
        for source in [Source::Syslog, Source::Dmesg] {
            let q = Query { source, limit: 5, max_priority: 7, search: String::new(), since_us: None };
            let got = read(&q).unwrap_or_else(|e| panic!("{source:?}: {e}"));
            assert!(!got.is_empty() && got.len() <= 5, "{source:?}: {} linhas", got.len());
            assert!(got.iter().all(|e| !e.time_text.is_empty()), "{source:?}: data com -T");
            // depois de suspender, o `dmesg -T` punha horas no futuro e o "Limpar" não filtrava
            let now = glib::real_time() + 2_000_000;
            assert!(got.iter().all(|e| e.time_us <= now), "{source:?}: registro no futuro: {:?}", got[0].time_text);
            let q = Query { search: "zz-nao-existe-zz-9f8e".into(), ..q };
            assert!(read(&q).unwrap().is_empty());
        }
    }

    #[test]
    fn limpar_filtra_por_horario() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("syslog");
        std::fs::write(
            &p,
            "2026-12-03T10:00:00.1-03:00 h a: antes\n2026-12-03T10:00:05.0-03:00 h a: no segundo\n2026-12-03T10:00:09.0-03:00 h a: depois\n",
        )
        .unwrap();
        let since = glib::DateTime::from_iso8601("2026-12-03T10:00:05-03:00", None).unwrap().to_unix() * 1_000_000;
        let q = Query { source: Source::Syslog, limit: 10, max_priority: 7, search: String::new(), since_us: Some(since) };
        let got: Vec<String> = read_syslog(p.to_str().unwrap(), &q).unwrap().into_iter().map(|e| e.message).collect();
        assert_eq!(got, ["depois", "no segundo"]);
        // dmesg: o instante é boot + segundos, comparável com o "Limpar"
        let boot = 1_800_000_000_000_000;
        let d = parse_dmesg("kern  :info  : [   10.250000] x", boot).unwrap();
        assert_eq!(d.time_us, boot + 10_250_000);
        let q = Query { source: Source::Journal, limit: 1, max_priority: 7, search: String::new(), since_us: Some(1_700_000_000_123_456) };
        assert!(args(&q).contains(&"--since=@1700000000".to_string()));
    }
}
