//! Acesso ao filesystem do host a partir de uma raiz: "/" no uso normal, um
//! diretório temporário nos testes.

use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct HostRoot {
    root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    pub name: String,
    pub is_dir: bool,
}

impl HostRoot {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// O próprio sistema.
    pub fn system() -> Self {
        Self::new("/")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Caminho do host (ex.: `/var/lib/dpkg/status`) → caminho local.
    /// `..` nunca sobe acima da raiz.
    pub fn local(&self, host_path: &str) -> PathBuf {
        let mut out = self.root.clone();
        let mut depth = 0usize;
        for component in Path::new(host_path).components() {
            match component {
                Component::Normal(part) => {
                    out.push(part);
                    depth += 1;
                }
                Component::ParentDir if depth > 0 => {
                    out.pop();
                    depth -= 1;
                }
                _ => {}
            }
        }
        out
    }

    /// Conteúdo como texto (bytes inválidos em UTF-8 viram �). `None` se o
    /// arquivo não existir ou não puder ser lido.
    pub fn read_string(&self, host_path: &str) -> Option<String> {
        let bytes = fs::read(self.local(host_path)).ok()?;
        Some(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }

    pub fn read_bytes(&self, host_path: &str) -> Option<Vec<u8>> {
        fs::read(self.local(host_path)).ok()
    }

    /// Metadados seguindo symlinks.
    pub fn metadata(&self, host_path: &str) -> Option<Metadata> {
        fs::metadata(self.local(host_path)).ok()
    }

    /// Metadados do próprio link, sem segui-lo.
    pub fn symlink_metadata(&self, host_path: &str) -> Option<Metadata> {
        fs::symlink_metadata(self.local(host_path)).ok()
    }

    pub fn exists(&self, host_path: &str) -> bool {
        self.symlink_metadata(host_path).is_some()
    }

    /// Entradas de um diretório, em ordem alfabética (resultado estável entre
    /// execuções). Diretório ausente ou ilegível: lista vazia.
    pub fn read_dir(&self, host_path: &str) -> Vec<DirEntryInfo> {
        let Ok(entries) = fs::read_dir(self.local(host_path)) else {
            return Vec::new();
        };
        let mut out: Vec<DirEntryInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                Some(DirEntryInfo { name, is_dir })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_nao_escapa_da_raiz() {
        let h = HostRoot::new("/tmp/raiz");
        assert_eq!(h.local("/var/lib/dpkg/status"), PathBuf::from("/tmp/raiz/var/lib/dpkg/status"));
        assert_eq!(h.local("/../../etc/passwd"), PathBuf::from("/tmp/raiz/etc/passwd"));
        assert_eq!(h.local("/a/b/../../../c"), PathBuf::from("/tmp/raiz/c"));
        assert_eq!(h.local("relativo//x/./y"), PathBuf::from("/tmp/raiz/relativo/x/y"));
        assert_eq!(HostRoot::system().local("/proc/stat"), PathBuf::from("/proc/stat"));
    }
}
