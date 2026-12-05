# Linux Task Manager — descrição técnica

Como o app é feito, de onde vêm os dados e por que algumas decisões foram tomadas. Para o uso no dia a dia, veja o [manual](manual.md).

## Objetivo

Juntar num app só o que o Gerenciador de Tarefas e o Painel de Controle do Windows fazem, para Linux (foco em Linux Mint / Ubuntu com Cinnamon). Os requisitos:

- **Nativo e leve:** sem servidor web nem navegador embutido, só com as bibliotecas que o sistema já tem.
- **Seguro:** roda sempre como o usuário, e nada que veio com o sistema é removido por acidente.
- **Familiar:** visual GTK 4 / libadwaita, em português.

## Tecnologias

| Peça | Escolha | Por quê |
|---|---|---|
| Linguagem | Rust (edição 2024, 1.92+) | Rápido, binário pequeno, sem coletor de lixo. |
| Interface | GTK 4.14 + libadwaita 1.5 (gtk4-rs 0.11, libadwaita-rs 0.9) | Já vêm no Mint 22 / Ubuntu 24.04; seguem o tema do sistema. |
| D-Bus | GIO (`gio::DBusConnection`) | Sem crates extras; integra com o loop do GTK. |
| Janelas → PID | x11rb | Agrupa processos por janela no X11. |
| Outras | nix, flate2, quick-xml, serde + toml, async-channel | Sinais e prioridade, `initial-status.gz`, AppStream, preferências, thread → interface. |
| Gráficos | `gtk::DrawingArea` + cairo | Sem biblioteca de gráficos. |

**Metas de leveza:**

| Meta | Medido |
|---|---|
| CPU com o app parado (atualização de 1 s) | < 1% de um núcleo |
| Memória própria | 55–70 MB |
| Abertura | 0,4 s |
| Pacote `.deb` | ~750 KB |

## Organização do código

```
app/
├── Cargo.toml              workspace; release com LTO, strip, panic=abort
├── crates/core/            biblioteca sem GTK (cp-core)
│   ├── src/host.rs         HostRoot: todo acesso a arquivos passa por aqui
│   ├── src/monitor/        amostragem: cpu, process, disk, net, users,
│   │                       apps (grupos), x11 (janelas), temp (hwmon), swap (zram/zswap)
│   ├── src/inventory/      programas: dpkg, flatpak, local, baseline ("veio com o sistema")
│   ├── src/protection.rs   regras do que pode ser removido
│   ├── src/autostart.rs    itens de inicialização (XDG autostart)
│   ├── src/services.rs     junção das listas do systemd, rótulos
│   ├── src/system.rs       os-release, CPU, memória, discos
│   └── tests/              testes com um /proc e um / falsos
├── crates/gui/             o app (binário linux-task-manager)
│   ├── src/window.rs       janela, barra lateral recolhível, ações globais
│   ├── src/pages/          uma página por arquivo + linhas das tabelas (GObject)
│   ├── src/widgets/        cabeçalho, menu Colunas, gráfico, peças de tabela
│   ├── src/sampler.rs      thread de amostragem
│   ├── src/systemd.rs      cliente D-Bus do systemd
│   ├── src/pkgkit.rs       cliente D-Bus do PackageKit
│   ├── src/privileged.rs   sinais/prioridade, com pkexec quando precisa
│   └── src/settings.rs     preferências em TOML
├── crates/helper/          linux-task-manager-helper (roda via pkexec)
├── data/                   style.css, ícones (GResource), .desktop, metainfo, polkit
└── scripts/                run-dev.sh, build-deb.sh
```

O **core** não conhece o GTK. Por isso quase toda a lógica é testada com arquivos falsos: `HostRoot::new(pasta_temporária)` faz o código ler `/proc`, `/sys`, `/var/lib/dpkg` etc. de dentro de uma pasta de teste.

## De onde vem cada dado

| Dado | Fonte |
|---|---|
| CPU total e por núcleo | `/proc/stat` (diferença entre duas leituras) |
| Velocidade da CPU | `/sys/devices/system/cpu/cpu*/cpufreq/` |
| Processos | `/proc/<pid>/stat`, `status` (dono, memória privada), `cmdline`, `io` (disco) |
| Apps com janela | X11: `_NET_CLIENT_LIST`, `_NET_WM_PID`, `WM_CLASS`; no Wayland, cgroups `app-*.scope` |
| Nome e ícone dos apps | arquivos `.desktop` (`gio::DesktopAppInfo`) |
| Memória e swap | `/proc/meminfo`, `/proc/swaps` |
| zram | `/sys/block/zram*/` (`disksize`, `mm_stat`, `comp_algorithm`) |
| zswap | `/sys/module/zswap/parameters/` + `Zswap`/`Zswapped` do `/proc/meminfo` |
| Discos | `/proc/diskstats`, `/sys/block/*`, `/proc/self/mountinfo` + `statvfs` |
| Rede | `/proc/net/dev`, `/sys/class/net/*`, `getifaddrs` |
| Temperatura | `/sys/class/hwmon/hwmon*/temp*_input`, `_label`, `_crit` |
| Inicialização | `/etc/xdg/autostart` + `~/.config/autostart`; dono do arquivo pelas listas do dpkg |
| Serviços | systemd pelo D-Bus: `ListUnitsByPatterns` + `ListUnitFilesByPatterns`, `MainPID` |
| Programas APT | `/var/lib/dpkg/status`, `info/*.list`, `extended_states` (manual × automático) |
| Programas Flatpak | árvore de instalação do Flatpak (sistema e usuário) + metainfo AppStream |
| Programas locais | `.desktop` que não pertencem a nenhum pacote |
| "Veio com o sistema" | `/var/log/installer/initial-status.gz` (cópia do dpkg no fim da instalação); para Flatpak e locais, a data de criação do arquivo comparada com a da instalação |

## Como a atualização funciona

1. Uma **thread de amostragem** lê o `/proc` no intervalo escolhido (0,1 / 0,5 / 1 / 2 s ou pausado) e monta uma imagem completa: processos, CPU, memória, discos, rede, temperaturas e swap.
2. A imagem vai para a interface por um canal de tamanho 1. Se a interface estiver ocupada, a imagem antiga é descartada em vez de acumular.
3. As páginas Processos e Desempenho só atualizam o modelo. As células se ligam às propriedades dos objetos das linhas e só são redesenhadas quando o valor muda.
4. **Serviços** consulta o systemd a cada 3 s, e só enquanto a página está visível. A lista de arquivos de unit, que é mais cara, é relida a cada 10 consultas.
5. **Programas** carrega o inventário numa thread na primeira vez que a página é aberta, para não atrasar a abertura do app.

## Segurança

**Regra geral:** o app roda sempre como o usuário, nunca como root. Cada ação privilegiada usa o caminho próprio do sistema:

| Ação | Caminho | Quem pede a senha |
|---|---|---|
| Iniciar/parar/ativar serviços do sistema | D-Bus do systemd com `ALLOW_INTERACTIVE_AUTHORIZATION` | systemd → polkit |
| Desinstalar pacotes APT | D-Bus do PackageKit (simulação primeiro) | PackageKit → polkit |
| Desinstalar Flatpak do sistema | `flatpak uninstall` | Flatpak → polkit |
| Finalizar/repriorizar processo de outro usuário | `pkexec linux-task-manager-helper` | polkit (ação `io.github.jpos.LinuxTaskManager.helper`, `auth_admin_keep`) |
| Inicialização, programas locais na pasta do usuário | arquivos do próprio usuário | ninguém (não precisa) |

**O helper** é um programa mínimo (só depende da libc) com uma lista fechada de operações:
- Aceita só `kill <pid> TERM|KILL|STOP|CONT` e `renice <pid> -20..19`.
- Recusa o PID 1, PIDs inexistentes e threads do kernel.
- A política do polkit aponta para o caminho exato dele (`/usr/libexec/linux-task-manager/`).

**Proteção contra remover o sistema:**
- Um item é **protegido** se veio com o sistema, é `Essential`, tem prioridade `required`/`important` ou é parte básica (`protection.rs`).
- Itens protegidos ficam fora da desinstalação, a menos que o usuário marque a opção de incluí-los.
- Antes de remover pacotes APT, o PackageKit simula a remoção. Se a lista final incluir algum pacote protegido que o usuário não escolheu, a remoção é **bloqueada**. Exemplo: remover `nemo` levaria `cinnamon` junto.
- Programas locais vão para a **Lixeira**, não são apagados.

**Confirmações extras** para itens críticos:
- **Processos:** sessão gráfica, systemd, dbus, polkit, rede, som.
- **Serviços:** dbus, polkit, tela de login, NetworkManager, systemd-*.
- **Inicialização:** configurações do Cinnamon, chaveiro, polkit, acessibilidade.

## Decisões de interface

- **Seguir o sistema:** tema e ícones vêm do sistema (Mint-Y, Adwaita). O tema escuro é cinza, nunca preto puro.
- **Tabelas virtualizadas** (`gtk::ColumnView`): aguentam os milhares de pacotes sem travar.
- **Colunas por tabela:** visibilidade e largura são salvas no `settings.toml`. Uma coluna que preenchia o espaço livre deixa de esticar quando o usuário a redimensiona.
- **Desempenho sem rolagem:** os gráficos ficam com o espaço que sobra e o texto de detalhes tem prioridade.
- **Seções recolhíveis na Temperatura:** cada sensor tem a própria cor, como num monitor de sensores.
- **Barra lateral recolhível:** o botão de três barras fica no canto esquerdo e o menu principal virou ⋮, para não haver dois ícones iguais.

## Desenvolvimento

| Variável de ambiente | Efeito |
|---|---|
| `CONTROL_PANEL_DEV=1` | Permite abrir uma segunda instância ao lado da instalada. |
| `CONTROL_PANEL_PAGE=<id>` | Abre direto numa página: `processes`, `performance`, `startup`, `services`, `programs` ou `system`. |
| `XDG_CONFIG_HOME=<pasta>` | Usa outra pasta de preferências (útil para testar sem mexer nas suas). |

**Exemplos de linha de comando** (sem interface):
- `crates/core/examples/monitor.rs`: uma amostra do monitor.
- `crates/core/examples/probe.rs`: inventário de programas.
- `crates/gui/examples/pk_simulate.rs`: simula uma desinstalação pelo PackageKit, sem remover nada.
- `crates/gui/examples/svc_user.rs`: ações num serviço de usuário.

**Qualidade:** `cargo test --workspace`, `cargo clippy --all-targets -- -D warnings` e `cargo fmt --check` (o `rustfmt.toml` usa linhas de até 140 colunas).

## Empacotamento

O `.deb` é gerado pelo `cargo-deb` a partir de `[package.metadata.deb]` em `crates/gui/Cargo.toml`:
- **Dependências:** calculadas pelo `dpkg-shlibdeps` (`libgtk-4-1`, `libadwaita-1-0`, `libc6`…) mais `pkexec`.
- **Recomendado e sugerido:** `packagekit` (recomendado, para desinstalar APT) e `flatpak` (sugerido).
- **Nome anterior:** `Conflicts`/`Replaces`/`Provides: control-panel` faz a instalação substituir o pacote antigo.
- **Preferências:** são copiadas de `~/.config/control-panel/` na primeira execução.

## Limitações conhecidas

- **Wayland:** o agrupamento por janela usa cgroups e é menos preciso que no X11.
- **Coluna Disco:** fica vazia para processos de outros usuários, por limitação do Linux sem root.
- **Gerenciadores de pacotes:** só APT/dpkg, Flatpak e programas locais (sem Snap, RPM ou pacman).
- **Inicialização:** não há "Adicionar programa", só ativar, desativar, restaurar e remover.
