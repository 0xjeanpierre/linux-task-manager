# Manual do Linux Task Manager

Como usar cada parte do app. Para instalar, veja o [README](../README.md).

## A janela

- **Barra lateral (esquerda):** escolhe a página. O botão de **três barras** no canto superior esquerdo esconde e mostra a lateral; o app lembra a escolha. Em janelas estreitas, a lateral abre por cima do conteúdo e fecha ao escolher uma página.
- **Lâmpada:** alterna entre tema claro e escuro. O escuro é cinza ("DIM"), nunca preto.
- **Menu ⋮:**
  - **Velocidade de atualização:** Tempo real (0,1 s), Alta (0,5 s), Normal (1 s), Baixa (2 s) ou Pausada.
  - **Tema:** seguir o sistema, claro ou escuro.
  - **Sobre.**
- **Colunas** (nas tabelas): marca quais colunas aparecem. Para mudar a largura, arraste a borda do título da coluna. As duas escolhas ficam salvas.
- **Ordenar:** clique no título da coluna; clique de novo para inverter.
- **Menu de contexto:** botão direito numa linha mostra as ações daquele item.

## Processos

A tabela separa os processos em três grupos:

| Grupo | O que entra |
|---|---|
| **Aplicativos** | Programas com janela aberta. Clique no ▶ para ver os processos filhos; os números do grupo são a soma deles. |
| **Processos em segundo plano** | Seus processos sem janela. |
| **Processos do sistema** | Processos de outros usuários (root, serviços). |

**Colunas:**
- **CPU:** porcentagem da máquina inteira.
- **Memória:** memória privada do processo, a que seria liberada se ele fechasse.
- **Disco:** leitura + gravação por segundo. Aparece "—" nos processos de outros usuários, porque o Linux não deixa ler esse dado sem ser administrador.
- No título das colunas fica o total da máquina (ex.: "6,9% CPU").
- Células com uso alto ficam destacadas em amarelo e vermelho.
- Ocultas por padrão: **Threads**, **Prioridade** e **Linha de comando**.

**Ações** (botão **Finalizar tarefa**, tecla **Delete** ou botão direito):

| Ação | O que faz |
|---|---|
| Finalizar tarefa | Pede para o programa fechar (SIGTERM). Se ele não fechar em 3 s, aparece um aviso com o botão **Forçar finalização**. |
| Finalizar árvore de processos | Fecha o processo e todos os filhos. |
| Forçar finalização | Fecha na hora (SIGKILL); o programa não tem chance de salvar nada. |
| Pausar / Continuar | Congela e descongela o processo. |
| Prioridade | De Muito alta a Baixa. Aumentar a prioridade pede senha. |
| Abrir local do arquivo | Abre a pasta do executável. |
| Copiar linha de comando | Copia o comando completo. |

- **Pesquisa (Ctrl+F):** por nome, PID, usuário ou comando.
- **Processos de outros usuários:** finalizar ou mudar a prioridade pede a senha de administrador.
- **Processos essenciais** (sessão gráfica, systemd, dbus, rede, som…) pedem uma confirmação extra antes.
- **PID 1 e threads do kernel** nunca podem ser finalizados.

## Desempenho

A lista da esquerda mostra cada recurso com um mini-gráfico; clique para ver os detalhes. Os gráficos cobrem os últimos 60 segundos e se ajustam ao tamanho da janela, então o texto embaixo deles fica sempre visível.

| Recurso | Gráfico | Detalhes |
|---|---|---|
| **CPU** | Uso total. **Por núcleo** (no cabeçalho) mostra um gráfico por processador lógico, em linhas iguais. | Velocidade atual e máxima, núcleos, processos, threads, tempo ligado. |
| **Memória** | Uso da RAM (área) e do swap (tracejado). | Em uso, disponível, cache, swap em uso, RAM usada pelo **zram**. À direita: cada swap (partição, arquivo ou zram) com uso e prioridade, quanto o zram guarda e em quanta RAM, a taxa de compressão e o estado do **zswap**. |
| **Disco** | % do tempo ativo. | Leitura, gravação, capacidade, SSD/HD, pontos de montagem. |
| **Rede** | Recebimento (linha) e envio (tracejado). Só aparecem as conexões em uso: cabo conectado, Wi-Fi ligado ou VPN ativa. Pendrives e discos aparecem ao serem conectados. | Velocidade do link, endereços IPv4 e IPv6. |
| **Temperatura** | Uma seção recolhível (▼) por dispositivo (CPU, SSD NVMe, placa, GPU…), com uma linha colorida por sensor. | Título com a temperatura atual e a crítica; legenda com o valor de cada sensor. |

**Leitura dos valores:**
- **zram:** a "RAM usada" é o que ele realmente ocupa. Ex.: 854 MB guardados em 226 MB de RAM equivalem a cerca de 4× de compressão.
- **Temperatura crítica:** é o limite informado pelo próprio chip. Perto dela, o hardware reduz a velocidade ou desliga para se proteger.

## Inicialização

Programas que abrem sozinhos quando você entra na sessão (tela de login → área de trabalho).

- **Mostrar:** *Deste ambiente* (o padrão), *Ativados*, *Desativados* ou *Todos*. "Todos" inclui itens de outros ambientes (GNOME, KDE…) que não abrem no seu.
- **Status:** Ativado, Desativado ou Não se aplica.
- **Pacote:** o pacote que instalou o item.
- **Origem:**

| Origem | Significado |
|---|---|
| Sistema | Instalado por um pacote. |
| Sistema (alterado) | Instalado por um pacote, com uma mudança sua por cima. |
| Usuário | Criado por você ou por um programa, só para o seu usuário. |

**Ações** (botão do cabeçalho ou botão direito):

| Ação | O que faz |
|---|---|
| **Ativar / Desativar** | Grava a escolha na sua pasta (`~/.config/autostart`). Não pede senha e vale a partir da próxima sessão. |
| **Restaurar o padrão do sistema** | Desfaz a sua mudança num item do sistema. O arquivo vai para a Lixeira. |
| **Remover da inicialização** | Só para itens do usuário. O atalho vai para a Lixeira e o programa continua instalado. |

Itens da área de trabalho (configurações do Cinnamon, chaveiro de senhas, acessibilidade) pedem uma confirmação extra antes de serem desativados.

## Serviços

Programas que o systemd mantém rodando em segundo plano.

- **Sistema / Usuário:** serviços da máquina toda ou só da sua sessão (`systemctl --user`).
- **Mostrar:** Todos, Em execução, Parados ou Com falha.
- **Estado:** Em execução, Concluído (rodou e terminou), Parado, Falhou (em vermelho).
- **Inicialização:**

| Valor | Significado |
|---|---|
| Automática | Inicia com o sistema. |
| Manual | Só quando alguém pede. |
| Por dependência | Outro serviço o inicia quando precisa; não dá para mudar. |
| Bloqueado | Mascarado; não inicia de jeito nenhum. |

**Ações:**
- **▶ Iniciar, ■ Parar, ↻ Reiniciar:** botões na barra ou botão direito.
- **Inicialização ▾:** escolhe automática ou manual.
- **Senha:** os serviços do sistema pedem a senha de administrador na hora da ação; os do usuário, não.
- **Serviços essenciais** (dbus, rede, tela de login, som…) pedem confirmação extra antes de parar, reiniciar ou desativar.
- **Copiar comando do log:** copia `journalctl -u <serviço>`. Cole no terminal para ver por que um serviço falhou.

## Programas

Tudo o que está instalado: pacotes APT, apps Flatpak e programas locais (AppImages, programas em `/opt` ou na sua pasta).

**Filtros:**

| Filtro | Opções |
|---|---|
| Visão | **Aplicativos** (com ícone no menu), **Manuais** (o que você instalou de propósito) ou **Tudo** |
| Origem | APT, Flatpak ou Local |
| Do sistema | *Instalados depois* ou *Vieram com o sistema* |

**Coluna "Veio com o sistema":**

| Valor | Significado |
|---|---|
| Sim · básico | Parte essencial do sistema. |
| Sim | Veio com a instalação. |
| Não | Você instalou depois. |
| — | Não foi possível saber. |

**Para desinstalar:**
1. Marque as caixas dos programas e clique em **Desinstalar**.
2. O app mostra o que vai sair, separado por origem, e os comandos equivalentes.
3. Itens que **vieram com o sistema ficam de fora**. Para incluí-los, marque *Incluir também itens do sistema* (não recomendado).
4. Para pacotes APT, o app primeiro **simula** a remoção. Se ela levaria junto outros pacotes, eles são listados antes de confirmar.
5. Se algum desses pacotes extras for do sistema, a remoção é **bloqueada**.
6. O PackageKit pede a senha e uma janela mostra o progresso.

- **Flatpak:** sai pelo próprio `flatpak`.
- **Programas locais:** vão para a Lixeira. A pasta do programa só vai junto se você marcar a opção.

## Sistema

- Nome do computador, distribuição, kernel e tempo ligado.
- Processador e memória.
- Data e mídia da instalação do sistema.
- Uso de cada disco.
- Atalhos para as ferramentas de configuração do ambiente (rede, impressoras, energia…).

## Preferências e arquivos

| O quê | Onde |
|---|---|
| Tema, colunas, larguras, intervalo, última página, tamanho da janela, barra lateral | `~/.config/linux-task-manager/settings.toml` |
| Itens de inicialização alterados por você | `~/.config/autostart/` |

Para voltar tudo ao padrão, feche o app e apague o `settings.toml`.

## Perguntas comuns

**Por que alguns processos mostram "—" na coluna Disco?**
São de outros usuários (root, serviços). O Linux só deixa um administrador ler esses números.

**Posso rodar o app como root para ver mais?**
Não é recomendado. Ele gravaria as preferências e a inicialização na pasta do root, e um app gráfico como root é um risco. As ações que precisam de administrador já pedem a senha na hora.

**Desativei um item da inicialização e ele continua aberto.**
A mudança vale a partir da próxima sessão. Se quiser fechá-lo agora, finalize o processo na página Processos.

**Um serviço aparece como "Falhou". O que faço?**
Botão direito → **Copiar comando do log**, cole no terminal e veja a mensagem de erro.

**A temperatura não aparece.**
A máquina não expõe sensores ao kernel (comum em máquinas virtuais), e o item Temperatura fica oculto.

**Por que o pacote X não pode ser desinstalado?**
Ele veio com o sistema, ou a remoção dele levaria junto algo do sistema. É a proteção para não quebrar o sistema. Se tiver certeza, marque a opção de incluir itens do sistema.
