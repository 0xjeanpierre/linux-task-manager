# <img src="app/data/icons/scalable/apps/io.github.jpos.LinuxTaskManager.svg" alt="" width="38"> Linux Task Manager

Gerenciador de tarefas e painel de controle para Linux, no espírito dos do Windows. É um app nativo (Rust + GTK 4 + libadwaita): sem servidor web e usando as bibliotecas que o sistema já tem.

## Instalação

Precisa de Ubuntu 24.04 / Linux Mint 22 ou mais novo (GTK 4.14 e libadwaita 1.5, `amd64`). O script baixa o `.deb` deste repositório, confere o SHA-256 e instala (pede a senha `sudo`). Para atualizar, rode o mesmo comando de novo; para remover, `sudo apt remove linux-task-manager`.

```bash
curl -sS https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/setup.sh | bash
```

<!-- deb:begin -->
| Pacote | Versão | Tamanho |
|---|---|---|
| [`linux-task-manager_0.1.0-1_amd64.deb`](https://raw.githubusercontent.com/0xjeanpierre/linux-task-manager/main/packages/linux-task-manager_0.1.0-1_amd64.deb) | 0.1.0-1 | 1,4M |

| Hash | Valor |
|---|---|
| MD5 | `a8af7fda0f92d5e1533c1c7c62872377` |
| SHA-1 | `e754492f4d652fc6edf2e658c4845ac23b787986` |
| SHA-256 | `5e78707a04a7bca5b8820f688c3871a3fc63c70537805556cad5fd90e0a3040a` |
<!-- deb:end -->

Para baixar e conferir à mão, baixe o arquivo pelo link da tabela e compare a saída de `sha256sum linux-task-manager_*.deb` (ou `md5sum` / `sha1sum`) com a tabela. Depois instale com `sudo apt install ./linux-task-manager_*.deb`.

Para compilar manualmente a partir do código-fonte, siga a seção [Compilar](#compilar).

| Página | O que faz |
|---|---|
| **Processos** | Processos agrupados em Aplicativos / Segundo plano / Sistema, com CPU, memória, disco e threads. Finalizar tarefa (ou a árvore), forçar, pausar e mudar a prioridade. |
| **Desempenho** | Gráficos de 60 s: CPU (total ou por núcleo, com consumo em watts), memória com swap e zram, cada disco (com SMART), cada rede, GPU e temperatura por dispositivo (com a rotação das ventoinhas, quando o hardware informa). |
| **Inicialização** | Programas que abrem com a sessão: ativar, desativar, restaurar o padrão e remover. |
| **Serviços** | Serviços do systemd (do sistema e do usuário): iniciar, parar, reiniciar e escolher a inicialização automática ou manual. |
| **Programas** | O que está instalado (APT, Flatpak e locais), com a coluna **Veio com o sistema** e desinstalação em lote protegida. |
| **Logs** | Journal, syslog e dmesg (-T), com últimos N, busca, nível e "Limpar" a partir de agora. |
| **Conexões** | Sockets TCP e UDP abertos, como o `netstat -tulpan`: filtros de protocolo, IPv4/IPv6 e estado, porta, serviço, PID e programa. |
| **Sistema** | Computador, hardware, data da instalação e discos. |

## Telas

### Processos
Processos agrupados em **Aplicativos**, **Segundo plano** e **Sistema**, com CPU, memória e disco ao vivo (as células esquentam de cor conforme o uso). Pesquise por nome, PID, usuário ou comando; clique com o botão direito para finalizar a tarefa (ou a árvore), forçar, pausar ou mudar a prioridade. Em **Colunas** você escolhe o que aparece.

![Processos](docs/img/processes.png)

### Desempenho
Gráficos dos últimos 60 segundos para cada recurso. À esquerda, a lista com miniaturas ao vivo; à direita, o gráfico grande, os valores **Agora** e os **Detalhes** fixos.

**CPU** — uso total e consumo em watts (RAPL, Intel e AMD); clique com o botão direito no gráfico para ver **por núcleo**. O kernel só deixa root ler o contador de energia; o pacote libera a leitura para o grupo `cpu-power` e põe nele quem instalou, valendo a partir da próxima sessão (para outro usuário: `sudo adduser <usuário> cpu-power`).

![Desempenho: CPU](docs/img/perf-cpu.png)

**Memória** — uso da RAM com swap (tracejado), cache, zram e zswap.

![Desempenho: Memória](docs/img/perf-mem.png)

**Discos** — atividade, leitura e gravação de cada disco, com dados do SMART sem pedir senha: número de série, firmware, modo de transferência (SATA/600, PCIe 3.0 x4, USB), horas ligado e vezes ligado.

![Desempenho: Disco](docs/img/perf-disk.png)

**Rede** — recebimento (linha) e envio (tracejado) de cada interface.

![Desempenho: Rede](docs/img/perf-net.png)

**GPU** — uso, frequência atual e máxima, driver e ID PCI de cada placa de vídeo (Intel e AMD pelo próprio sistema; NVIDIA pelo `nvidia-smi`). Na Intel, o uso é o tempo em que a GPU fica fora do repouso.

![Desempenho: GPU](docs/img/perf-gpu.png)

**Temperatura** — um gráfico por dispositivo (CPU, SSD, placa), com cada sensor e a temperatura crítica. A rotação das ventoinhas aparece junto da CPU quando o driver do notebook ou da placa-mãe a informa (ThinkPad, Dell, ASUS, Nuvoton, ITE…); em muitos notebooks o controlador da placa gira a ventoinha sem contar ao Linux, e aí ela não aparece.

![Desempenho: Temperatura](docs/img/perf-temp.png)

### Bandeja do sistema
O ícone fica sempre na bandeja, com a miniatura ao vivo do último recurso que você abriu em Desempenho (sem nenhum, a temperatura; sem sensores, a CPU). Clique nele para mostrar a janela; o menu tem **Mostrar** e **Sair**. No menu ⋮, **Fechar para a bandeja** faz o X esconder a janela em vez de fechar o app. Minimizar (–) funciona normalmente, e **Ctrl+Q** sempre encerra.

### Idioma
Português (Brasil) ou inglês (EUA), no menu ⋮ → **Idioma**, ao lado do **Tema**: escolha um dos dois ou **Seguir o sistema** (o padrão, que usa o idioma da sessão). Números e datas seguem o idioma (12,5 / 12.5; dd/mm/aaaa / mm/dd/yyyy). A troca vale ao reiniciar o app, com um botão **Reiniciar agora**.

### Inicialização
Programas que abrem com a sessão: ativar, desativar, restaurar o padrão e remover. Mostra o pacote de origem e se a entrada é do sistema ou sua.

![Inicialização](docs/img/startup.png)

### Serviços
Serviços do systemd, do sistema e do usuário: iniciar, parar, reiniciar e escolher a inicialização automática ou manual. Os que falharam aparecem em vermelho.

![Serviços](docs/img/services.png)

### Logs
Leia o **journal** do systemd, o **/var/log/syslog** ou o **dmesg** (sempre com hora legível, como `dmesg -T`). Filtre os **últimos N** registros, por **nível** e por texto. **Limpar** mostra só o que chegar a partir daquele segundo, sem apagar nada; **Mostrar tudo** desfaz.

![Logs](docs/img/logs.png)

### Conexões
As conexões TCP e UDP abertas, como no `netstat -tulpan`: protocolo, endereço e porta local e remota, nome do serviço (pelo `/etc/services`), estado, PID e programa. Filtre por **TCP/UDP**, **IPv4/IPv6** e **estado** (escutando, estabelecidas, TIME_WAIT…) ou pesquise. O botão direito copia os endereços ou a linha no formato do netstat. Sem root, o programa só aparece nas conexões dos seus processos, como no `netstat -p`.

![Conexões](docs/img/connections.png)

### Programas
Tudo o que está instalado (APT, Flatpak e locais), com versão, tamanho, data e a coluna **Veio com o sistema**. Marque vários para desinstalar em lote; pacotes essenciais ficam protegidos.

![Programas](docs/img/programs.png)

### Sistema
Computador, sistema, kernel, hardware, memória, data da instalação e discos.

![Sistema](docs/img/system.png)

## Documentação

| Documento | Para quem |
|---|---|
| [docs/manual.md](docs/manual.md) | Quem usa o app: cada página, ações, atalhos, preferências e perguntas comuns. |
| [docs/descricao.md](docs/descricao.md) | Quem quer entender ou mexer no código: arquitetura, de onde vêm os dados, segurança e decisões. |

## Instalar um pacote gerado aqui

Depois de gerar o `.deb` (veja [Compilar](#compilar)), instale com caminhos absolutos:

```bash
cp /caminho/do/projeto/app/target/debian/linux-task-manager_*.deb /tmp/ && sudo apt install --reinstall /tmp/linux-task-manager_*.deb
```

Copiar para `/tmp` evita o aviso `N: Download is performed unsandboxed as root…` do apt, que não consegue ler arquivos da sua pasta pessoal. Para publicar um pacote novo no repositório (atualiza `packages/` e a tabela de hashes acima): `app/scripts/release.sh`.

## Compilar

Requisitos, uma vez só:

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev pkg-config build-essential
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # Rust
cargo install cargo-deb                                           # para gerar o .deb
```

| Tarefa | Comando |
|---|---|
| Rodar a versão de desenvolvimento (abre ao lado da instalada) | `app/scripts/run-dev.sh` |
| Abrir direto numa página | `CONTROL_PANEL_PAGE=services app/scripts/run-dev.sh` |
| Testes e qualidade | `cd app && cargo test --workspace && cargo clippy --all-targets -- -D warnings && cargo fmt --check` |
| Gerar o `.deb` (testes + build release + empacotamento) | `app/scripts/build-deb.sh` |

### Atalhos via `Makefile`

Você também pode usar o [Makefile](Makefile) na raiz do projeto (veja todos os alvos com `make help` e diagnostique o ambiente com `make doctor`):

| Alvo | O que faz |
|---|---|
| `make help` / `make doctor` | Lista todos os alvos disponíveis / verifica toolchain, GTK 4 e ferramentas Linux |
| `make run [PAGE=services]` | Executa o aplicativo em modo de desenvolvimento |
| `make qa` | Executa `fmt-check`, `lint` (Clippy), `test` e `validate` (`.desktop`, AppStream, polkit, gresource) |
| `make release && sudo make install` | Compila em release e instala seguindo o padrão FHS/Freedesktop (suporta `DESTDIR` e `PREFIX`) |
| `make deb` / `make install-deb` | Gera o pacote `.deb` / gera e instala via `apt` |
| `make dist` | Gera tarball FHS (`dist/*.tar.gz`) com checksum `.sha256` |
| `make sec` | Executa os scans SAST/SCA (`make sonar` e `make trivy`) |

O pacote sai em `app/target/debian/` e depende só de `libgtk-4-1`, `libadwaita-1-0` e `pkexec`. Ele substitui o pacote do nome antigo (`control-panel`), se estiver instalado.

## Segurança em uma frase

O app roda sempre como você. O que precisa de administrador pede a senha pelo polkit na hora da ação, e nada que veio com o sistema é removido sem você marcar isso explicitamente. Detalhes em [docs/descricao.md](docs/descricao.md#segurança).

## Estrutura

```
app/
├── crates/core/     lógica sem interface (leitura de /proc, /sys, dpkg, flatpak…), com testes
├── crates/gui/      interface GTK 4 / libadwaita
├── crates/helper/   linux-task-manager-helper (finalizar/repriorizar via pkexec)
├── data/            CSS, ícones, .desktop, metainfo, política do polkit
└── scripts/         run-dev.sh, build-deb.sh
docs/                manual e descrição técnica
```

## Pendências antes de publicar

- **ID do app:** `io.github.jpos.LinuxTaskManager` é provisório (está no `main.rs`, nos nomes de arquivo em `data/` e no `Cargo.toml`).
- **Mantenedor do pacote:** `[package.metadata.deb]` usa `jpos <jpos@localhost>`; troque pelo seu nome e e-mail.
- **Licença:** ainda não escolhida (faltam o campo `license` no `Cargo.toml` e o `project_license` no metainfo).
- **Página do projeto:** falta a `<url type="homepage">` no metainfo.
