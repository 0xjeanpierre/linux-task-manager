//! Janelas abertas no X11 e o PID de cada uma (`_NET_CLIENT_LIST` +
//! `_NET_WM_PID`). Sem X (Wayland puro, sessão de texto) a lista fica vazia
//! e o agrupamento usa os cgroups `app-*.scope`.

use x11rb::connection::Connection;
use x11rb::cookie::Cookie;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, GetPropertyReply};
use x11rb::rust_connection::RustConnection;

use super::apps::Window;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        UTF8_STRING,
    }
}

struct Conn {
    conn: RustConnection,
    root: u32,
    atoms: Atoms,
}

/// Conexão persistente com o servidor X; reconecta sozinha se cair.
#[derive(Default)]
pub struct X11Windows {
    conn: Option<Conn>,
    tried: bool,
}

impl X11Windows {
    fn connect() -> Option<Conn> {
        std::env::var_os("DISPLAY")?;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(Conn { conn, root, atoms })
    }

    /// Janelas que aparecem na barra de tarefas. `None` se não há X.
    pub fn list(&mut self) -> Option<Vec<Window>> {
        if self.conn.is_none() {
            if self.tried && std::env::var_os("DISPLAY").is_none() {
                return None;
            }
            self.tried = true;
            self.conn = Self::connect();
        }
        let result = list_windows(self.conn.as_ref()?);
        if result.is_none() {
            self.conn = None; // tenta de novo na próxima amostra
        }
        result
    }
}

type PropCookie<'a> = Cookie<'a, RustConnection, GetPropertyReply>;

fn get<'a>(c: &'a Conn, win: u32, prop: impl Into<u32>, ty: impl Into<u32>, len: u32) -> Option<PropCookie<'a>> {
    c.conn.get_property(false, win, prop, ty, 0, len).ok()
}

fn reply(cookie: Option<PropCookie<'_>>) -> Option<GetPropertyReply> {
    cookie?.reply().ok()
}

fn list_windows(c: &Conn) -> Option<Vec<Window>> {
    let a = &c.atoms;
    let ids: Vec<u32> = c
        .conn
        .get_property(false, c.root, a._NET_CLIENT_LIST, AtomEnum::WINDOW, 0, 4096)
        .ok()?
        .reply()
        .ok()?
        .value32()
        .map(Iterator::collect)
        .unwrap_or_default();

    // Pede tudo de uma vez (pipeline) e só depois lê as respostas: uma ida e
    // volta ao servidor em vez de 6 por janela.
    let cookies: Vec<_> = ids
        .iter()
        .map(|&w| {
            (
                get(c, w, a._NET_WM_PID, AtomEnum::CARDINAL, 1),
                get(c, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 64),
                get(c, w, a._NET_WM_NAME, a.UTF8_STRING, 256),
                get(c, w, AtomEnum::WM_NAME, AtomEnum::ANY, 256),
                get(c, w, a._NET_WM_STATE, AtomEnum::ATOM, 32),
                get(c, w, a._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, 8),
            )
        })
        .collect();
    c.conn.flush().ok()?;

    let mut out = Vec::new();
    for (pid, class, net_name, name, state, kind) in cookies {
        // A janela pode ter fechado no meio do caminho (BadWindow): pula.
        let Some(pid) = reply(pid).and_then(|r| r.value32().and_then(|mut v| v.next())) else { continue };
        let has = |r: Option<GetPropertyReply>, atoms: &[u32]| {
            r.and_then(|r| r.value32().map(|mut v| v.any(|x| atoms.contains(&x)))).unwrap_or(false)
        };
        if has(reply(state), &[a._NET_WM_STATE_SKIP_TASKBAR])
            || has(reply(kind), &[a._NET_WM_WINDOW_TYPE_DESKTOP, a._NET_WM_WINDOW_TYPE_DOCK])
        {
            continue;
        }
        let (wm_instance, wm_class) = reply(class).map(|r| parse_wm_class(&r.value)).unwrap_or_default();
        let text = |r: Option<GetPropertyReply>| r.map(|r| String::from_utf8_lossy(&r.value).trim().to_string()).filter(|t| !t.is_empty());
        let title = text(reply(net_name)).or_else(|| text(reply(name)));
        out.push(Window { pid, wm_class, wm_instance, title });
    }
    Some(out)
}

/// `WM_CLASS` = "instância\0classe\0".
pub fn parse_wm_class(bytes: &[u8]) -> (Option<String>, Option<String>) {
    let mut parts = bytes.split(|b| *b == 0).map(|p| String::from_utf8_lossy(p).into_owned()).filter(|p| !p.is_empty());
    (parts.next(), parts.next())
}

#[cfg(test)]
mod tests {
    #[test]
    fn wm_class() {
        assert_eq!(super::parse_wm_class(b"Navigator\0firefox\0"), (Some("Navigator".into()), Some("firefox".into())));
        assert_eq!(super::parse_wm_class(b""), (None, None));
    }
}
