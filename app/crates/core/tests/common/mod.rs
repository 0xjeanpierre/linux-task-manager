//! Host falso em diretório temporário: o mesmo cenário da suíte da versão
//! web (control-panel-linux/app/tests/helpers/fake-host.js).

#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::time::{Duration, SystemTime};

use cp_core::HostRoot;
use flate2::Compression;
use flate2::write::GzEncoder;
use tempfile::TempDir;

pub const HOME: &str = "/home/tester";
pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Fim da instalação "original" (mtime do initial-status.gz): 2020-01-01.
pub fn installed_at() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_577_836_800)
}

const STATUS: &str = "Package: hello
Status: install ok installed
Priority: optional
Section: utils
Installed-Size: 100
Maintainer: Fulano de Tal <fulano@example.org>
Architecture: amd64
Version: 2.10-3
Homepage: https://example.org/hello
Description: example package based on GNU hello
 The GNU hello program produces a familiar, friendly greeting.
 .
 Second paragraph.

Package: libfoo1
Status: install ok installed
Priority: optional
Section: libs
Installed-Size: 50
Maintainer: Someone <s@example.org>
Architecture: amd64
Multi-Arch: same
Source: foo
Version: 1.0-1
Description: foo library

Package: removed-pkg
Status: deinstall ok config-files
Architecture: all
Version: 0.1
Description: removed but with config files
";

const EXTENDED_STATES: &str = "Package: libfoo1
Architecture: amd64
Auto-Installed: 1

Package: hello
Architecture: amd64
Auto-Installed: 0
";

/// Instalação original: libfoo1 veio com o sistema, hello foi instalado depois.
const INITIAL_STATUS: &str = "Package: libfoo1
Status: install ok installed
Architecture: amd64
Version: 0.9-1

Package: old-tool
Status: deinstall ok config-files
Architecture: amd64
Version: 1.0
";

const HELLO_DESKTOP: &str = "[Desktop Entry]
Type=Application
Name=Hello
Name[pt_BR]=Olá
Comment=Says hello
Comment[pt_BR]=Diz olá
Exec=hello
Icon=hello
Categories=GTK;Utility;
";

const METAINFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>org.example.App</id>
  <name>Example App</name>
  <name xml:lang="pt_BR">App de Exemplo</name>
  <summary>Does things &amp; stuff</summary>
  <developer id="org.example"><name>Example Devs</name></developer>
  <project_license>GPL-3.0-or-later</project_license>
  <url type="homepage">https://example.org/app</url>
  <releases>
    <release version="2.1.0" date="2026-10-01"/>
    <release version="2.0.0" date="2026-01-01"/>
  </releases>
</component>
"#;

pub struct FakeHost {
    pub dir: TempDir,
}

impl FakeHost {
    pub fn host(&self) -> HostRoot {
        HostRoot::new(self.dir.path())
    }
    pub fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(rel.trim_start_matches('/'))
    }
    pub fn set_mtime(&self, rel: &str, t: SystemTime) {
        fs::File::options().write(true).open(self.path(rel)).unwrap().set_modified(t).unwrap();
    }
}

fn write(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn link(root: &Path, rel: &str, target: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    symlink(target, p).unwrap();
}

pub fn create() -> FakeHost {
    let dir = tempfile::Builder::new().prefix("cp-fake-host-").tempdir().unwrap();
    let r = dir.path();
    let home = HOME.trim_start_matches('/');

    write(r, "etc/os-release", "PRETTY_NAME=\"Fake Linux 1.0\"\nNAME=\"Fake\"\nID=fake\nID_LIKE=\"debian\"\nVERSION=\"1.0 (Test)\"\n");
    write(r, "etc/hostname", "fakehost\n");

    // dpkg / apt
    write(r, "var/lib/dpkg/status", STATUS);
    write(r, "var/lib/apt/extended_states", EXTENDED_STATES);
    write(
        r,
        "var/lib/dpkg/info/hello.list",
        "/.\n/usr\n/usr/bin\n/usr/bin/hello\n/usr/share/applications/hello.desktop\n/etc/xdg/autostart/hello-tray.desktop\n/opt\n/opt/hello-extra\n/opt/hello-extra/bin\n",
    );
    write(r, "var/lib/dpkg/info/libfoo1:amd64.list", "/usr/lib/x86_64-linux-gnu/libfoo.so.1\n");
    write(r, "usr/share/applications/hello.desktop", HELLO_DESKTOP);

    // instalador
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(INITIAL_STATUS.as_bytes()).unwrap();
    write(r, "var/log/installer/initial-status.gz", gz.finish().unwrap());
    write(r, "var/log/installer/media-info", "Fake Linux 1.0 - Release amd64 20200101\n");

    // .desktop sem dono no dpkg (programa em /opt) e um atalho para binário do apt em /opt
    write(
        r,
        "usr/share/applications/orphan.desktop",
        "[Desktop Entry]\nType=Application\nName=Orphan\nExec=/opt/Orphan/orphan %U\nIcon=orphan\n",
    );
    write(r, "usr/share/applications/extra.desktop", "[Desktop Entry]\nType=Application\nName=Extra\nExec=/opt/hello-extra/bin/extra\n");

    // usuário
    let apps = format!("{home}/.local/share/applications");
    write(
        r,
        &format!("{apps}/tool.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Tool\nComment=A portable tool\nExec=\"{HOME}/Apps/Tool.AppImage\" %U\nIcon={HOME}/.local/share/icons/tool.png\nCategories=Development;\nTerminal=false\n"
        ),
    );
    write(
        r,
        &format!("{apps}/panel-tool.desktop"),
        format!("[Desktop Entry]\nType=Application\nName=Tool\nExec={HOME}/Apps/Tool.AppImage\n"),
    );
    write(
        r,
        &format!("{apps}/launcher-hello.desktop"),
        "[Desktop Entry]\nType=Application\nName=Hello launcher\nExec=env LANG=C hello --greet\n",
    );
    write(r, &format!("{apps}/hidden.desktop"), "[Desktop Entry]\nType=Application\nName=Hidden\nExec=/opt/x/hidden\nNoDisplay=true\n");
    write(r, &format!("{apps}/link.desktop"), "[Desktop Entry]\nType=Link\nName=Some link\nURL=https://example.org\n");
    write(
        r,
        &format!("{apps}/wine/Programs/notepad.desktop"),
        "[Desktop Entry]\nType=Application\nName=Notepad++\nExec=/home/tester/.wine/notepad.exe\n",
    );
    write(r, &format!("{home}/.local/share/icons/tool.png"), PNG);
    fs::create_dir_all(r.join(format!("{home}/.local/share/flatpak"))).unwrap();

    // flatpak de sistema (symlinks relativos current/active, como o flatpak cria)
    let app = "var/lib/flatpak/app/org.example.App";
    link(r, &format!("{app}/current"), "x86_64/stable");
    link(r, &format!("{app}/x86_64/stable/active"), "abc123");
    write(
        r,
        &format!("{app}/x86_64/stable/abc123/metadata"),
        "[Application]\nname=org.example.App\nruntime=org.example.Platform/x86_64/24.08\nsdk=org.example.Sdk/x86_64/24.08\n",
    );
    write(
        r,
        &format!("{app}/x86_64/stable/abc123/export/share/applications/org.example.App.desktop"),
        "[Desktop Entry]\nType=Application\nName=Example App\nExec=/usr/bin/flatpak run org.example.App\nIcon=org.example.App\nCategories=Office;\n",
    );
    write(r, &format!("{app}/x86_64/stable/abc123/files/share/metainfo/org.example.App.metainfo.xml"), METAINFO);
    let rt = "var/lib/flatpak/runtime/org.example.Platform/x86_64/24.08";
    link(r, &format!("{rt}/active"), "def456");
    write(r, &format!("{rt}/def456/metadata"), "[Runtime]\nname=org.example.Platform\n");
    write(r, "var/lib/flatpak/.changed", "");

    // /proc falso
    write(
        r,
        "proc/meminfo",
        "MemTotal:       16000000 kB\nMemFree:         1000000 kB\nMemAvailable:    8000000 kB\nSwapTotal:       2000000 kB\nSwapFree:        1500000 kB\n",
    );
    write(r, "proc/uptime", "3600.50 7000.00\n");

    let host = FakeHost { dir };
    host.set_mtime("var/log/installer/initial-status.gz", installed_at());
    host
}
