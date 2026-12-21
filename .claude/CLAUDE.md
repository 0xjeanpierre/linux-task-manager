# Linux Task Manager — instruções do projeto

App nativo para Linux (Rust + GTK 4 + libadwaita): gerenciador de tarefas e
painel de controle no espírito do Windows. Repositório público:
https://github.com/0xjeanpierre/linux-task-manager (branch `main`). Autor:
Jean Pierre (https://github.com/0xjeanpierre).

O usuário conversa em português do Brasil: responda em pt-BR.

## Regras de trabalho (pedidas pelo usuário)

- **Caminhos absolutos** em todo comando que o usuário for colar no terminal
  (ele roda de `~`). Ex.: `make -C /home/jpos/projects/mine/control-panel-desktop update`.
- **Suíte antes de qualquer `.deb`**: `tests/run.sh` precisa passar.
  `app/scripts/build-deb.sh` já roda a suíte e aborta se falhar. Só instale se
  o build saiu com código 0 (um build falho deixa o `.deb` antigo em
  `app/target/debian/`, que seria reinstalado sem aviso).
- **Instalar na máquina do usuário** (pkexec abre a janela de senha; se ele
  dispensar, avise que não instalou):
  ```bash
  cp /home/jpos/projects/mine/control-panel-desktop/app/target/debian/linux-task-manager_0.1.0-1_amd64.deb /tmp/ \
    && pkexec apt install --reinstall -y /tmp/linux-task-manager_0.1.0-1_amd64.deb
  pkill -f '^(/usr/bin/)?linux-task-manager$'; sleep 1; setsid -f /usr/bin/linux-task-manager
  ```
  `pkill -x` não funciona (nome > 15 caracteres), `pkill -f linux-task-manager` mata o próprio shell e uma instância aberta sem o caminho completo não casa com `^/usr/bin/…`: abra sempre por `/usr/bin/linux-task-manager`, e o reinício sem matar a antiga só ativa a janela velha (app único).
  Confira com
  `cmp app/target/release/linux-task-manager /usr/bin/linux-task-manager`.
- **Publicar** ("compile, instale e publique"): `app/scripts/release.sh`
  (build + suíte + copia o `.deb` para `packages/` + `SHA256SUMS` + atualiza a
  tabela MD5/SHA-1/SHA-256 do README entre `<!-- deb:begin -->` e
  `<!-- deb:end -->`), instalar, depois `git add -A && git commit && git push`.
  Conferir o hash baixado de raw.githubusercontent.com (cache: use `?x=$RANDOM`).
- Commit e push só quando pedido; mensagens em português, terminando com a
  linha `Co-Authored-By` que o sistema indicar.
- Novos comportamentos de interface ganham teste em `tests/` (prefira sondas
  dentro do app a comparar capturas de tela, que é instável).

## Privacidade nas capturas (o repositório é público)

Antes de publicar capturas, olhe cada uma. Já foi preciso:
- **Rede**: embaçar IPv4/IPv6 (`convert perf-net.png -region 195x48+985+688 -blur 0x8`).
- **Disco**: embaçar o nº de série (`-region 125x22+1052+623 -blur 0x7`).
- **Logs**: o journal tem MACs, usuário e comandos sudo — capture com a busca
  "Started" (só mensagens neutras do systemd).
- **Conexões**: a lista tem o IP da rede local — capture com a busca "127.0.0".
Os offsets valem para a janela 1200×760 recortada sem a sombra;
confira recortando a região depois. Roteiro: `.claude/scripts/screenshots.sh`.

## Comandos

| Tarefa | Comando |
|---|---|
| Rodar dev (ao lado da instalada) | `app/scripts/run-dev.sh` |
| Abrir numa página | `CONTROL_PANEL_PAGE=<id> ...` (ids: processes, performance, startup, services, logs, connections, programs, system) |
| Suíte completa | `tests/run.sh /home/jpos/projects/mine/control-panel-desktop/app/target/release/linux-task-manager` |
| Gerar `.deb` (com suíte) | `app/scripts/build-deb.sh` |
| Publicar `.deb` no repo | `app/scripts/release.sh` |
| Atualizar a máquina (build+instala+reabre) | `make -C /home/jpos/projects/mine/control-panel-desktop update` |

Variáveis de ambiente úteis: `CONTROL_PANEL_DEV=1` (instância extra,
NON_UNIQUE), `CONTROL_PANEL_PAGE=<id>`, `XDG_CONFIG_HOME=<dir>` (preferências
isoladas), `CONTROL_PANEL_LAYOUT_CHECK` (sonda de layout usada por `tests/layout.sh`).

`tests/run.sh`: cargo test, testes `#[ignore]` com logs reais e conexões
reais (comparadas com o `ss`), clippy `-D warnings`, `tests/tray_cycle.sh`
(bandeja, X11), `tests/layout.sh` (8 páginas × 760/1000/1400 px × lateral
aberta/fechada) e `tests/connections.sh` (porta abre e fecha; sonda
`CONTROL_PANEL_CONN_PROBE=<porta>`).
Helpers X11 em `tests/lib/`: `x11_click.py <win> x y` (move o ponteiro antes;
traga a janela com `wmctrl -i -a`), `x11_key.py ctrl+q`, `x11_iconify.py`.
Sessão do usuário: Cinnamon em X11, bandeja via xapp-sn-watcher.

## Estrutura

- `app/crates/core` (`cp-core`): leitura do sistema (`/proc`, `/sys`), sem GTK.
  `monitor/` amostra processos, CPU, memória, discos, rede, temperatura e GPU.
- `app/crates/gui` (binário `linux-task-manager`): GTK 4 / libadwaita.
  `pages/` uma página por arquivo; `widgets/header.rs` cabeçalho padrão.
- `app/crates/helper`: ações privilegiadas via pkexec/polkit.
- `setup.sh` (raiz): `curl … | bash` apenas baixa o `.deb` de `packages/`, confere
  o SHA-256 e instala (compilação é manual).
- `packages/`: `.deb` publicado + `SHA256SUMS`. `docs/img/`: capturas do README.

## Decisões de design (não desfazer sem pedir)

- **Idioma**: pt-BR e en-US, opção em ⋮ → Idioma (Seguir o sistema / Português
  (Brasil) / English (US)); trocar pede reinício ("Reiniciar agora", reexecuta o
  binário). Todo texto visível usa `t!("pt", "en")` ou `tf!("pt {x}", "en {x}", …)`
  (macros em `core/src/i18n.rs`, compilador confere os dois). Números e datas
  seguem o idioma (`format::decimal`, `format::thousands`, `format::date_pattern`).
  `t!` não vale em `const`/padrão de `match`. O sistema do usuário é
  `LANG=en_US.UTF-8`, mas ele usa o app em português.
- **Layout no estilo do Gerenciador de Tarefas do Windows**: uma barra do app
  em toda a largura (ícone + "Linux Task Manager" à esquerda, 💡 e ⋮ à direita;
  `header::app_bar`). Ela e a lateral formam um "L" cinza (`@sidebar_bg_color`,
  também em `:backdrop`); o conteúdo é um painel com o canto superior esquerdo
  arredondado (`.app-content`; não use `content-pane`, que é classe do
  libadwaita). Cada página tem uma barra só: título em negrito à esquerda,
  depois busca e botões (`header::build` → `Head { tools }`; `content_page`
  põe o título).
- **Bandeja**: o ícone fica sempre na bandeja, com miniatura ao vivo do último
  recurso clicado em Desempenho (sem nenhum: Temperatura; sem sensores: CPU).
  "Fechar para a bandeja" (padrão ligado) só decide o X. Minimizar (–) é normal.
  Ctrl+Q e "Sair" no menu do ícone encerram.
- **Lateral**: o ☰ é a primeira linha, na mesma coluna dos ícones e do ícone
  do app; recolhida mostra só ícones (rail) e os ícones não mudam de lugar ao
  expandir (grupos separados só por uma linha, sem títulos). Página aberta:
  fundo cinza + traço na cor de destaque (`.nav-pill`). No modo estreito
  (lateral sobreposta) o ☰ aparece também na barra do app.
- **Logs**: journal, `/var/log/syslog` e dmesg. O dmesg é lido com `dmesg -x` e
  a hora é calculada como hora do boot (`agora − /proc/uptime`) + segundos do
  kernel, exibida no estilo `-T`: o `dmesg -T` erra horas após suspender e
  quebrava o "Limpar". "Limpar" só filtra a partir do segundo do clique (não
  apaga); "Mostrar tudo" desfaz.
- **SMART** (Desempenho → Disco): UDisks2 pelo D-Bus, sem senha — série,
  firmware, horas ligado, vezes ligado; modo de transferência pelo `/sys`
  (SATA/600, PCIe 3.0 x4, USB). Cache de 60 s por disco. O NVMe NX-128 do
  usuário relata poucas horas ligado (provável APST não contado): é o disco, não
  o app.
- **GPU**: `/sys` sem root. Intel i915/xe: uso = 100% − tempo em RC6 (mede GPU
  acordada, maior que a carga real); AMD: `gpu_busy_percent` + VRAM; NVIDIA:
  `nvidia-smi`. Nome pelo `pci.ids`.
- "Por núcleo" da CPU fica no menu do botão direito sobre o gráfico.
- A página Sistema não tem a grade de atalhos "Configurações do sistema".
- **Cores dos gráficos**: CPU azul claro `#62a0ea`, GPU ciano `#2190a4`
  (`style.css` e `tray.rs`); toda classe de cor fica em `chart::KINDS`.
- **Consumo da CPU (W)**: RAPL (`/sys/class/powercap/intel-rapl:N/energy_uj`),
  só root lê. O `.deb` instala `70-linux-task-manager-rapl.rules` (udev) que
  dá leitura ao grupo `cpu-power`; o `postinst` cria o grupo e põe nele quem
  instalou (`SUDO_USER`/`PKEXEC_UID`); vale após sair e entrar na sessão.
- **Ventoinha**: `hwmon fan*_input`, junto da CPU na Temperatura. O Acer Aspire
  A514-54 do usuário não expõe RPM (o EC controla a fan): é o hardware.
- **Conexões**: `/proc/net/{tcp,udp}{,6}` + dono via `/proc/<pid>/fd` (sem
  root, só processos do usuário). Entre Logs e Programas.
- Nas tabelas (Serviços, Inicialização, Conexões), remover do `store` fica
  fora do `rows.borrow_mut()`: o rodapé lê `rows` no `items-changed`.
- Sobre: autor Jean Pierre, links do GitHub do autor e do projeto.
