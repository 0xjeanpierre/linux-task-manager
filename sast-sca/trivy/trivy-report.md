# Relatório Consolidado de Segurança — Trivy

## Metadados da Execução

| Campo | Valor |
|---|---|
| **Projeto** | `Linux Task Manager` (`control-panel-desktop`) |
| **Data/Hora da Execução** | `2026-12-03T12:02` (UTC-3) |
| **Imagem / Versão do Trivy** | `aquasec/trivy:latest` (`0.77.0`) |
| **Severidades Analisadas** | `CRITICAL`, `HIGH`, `MEDIUM` |
| **Script de Execução** | `sast-sca/trivy/run-trivy.sh` |
| **Arquivo de Exceções** | `sast-sca/trivy/.trivyignore` (nenhuma regra ativa) |

---

## Resumo Executivo

| Tipo de Scan | Alvo Analisado | CRITICAL | HIGH | MEDIUM | Total | Status |
|---|---|---|---|---|---|---|
| **IaC / Misconfigurations (`trivy config`)** | Workspace (excluindo `app/target`, `sast-sca/trivy/reports`, `.git`) — 0 arquivos IaC detectados | 0 | 0 | 0 | **0** | ✅ Limpo |
| **Filesystem — Vulnerabilidades (`trivy fs --scanners vuln`)** | `app/Cargo.lock` (96 pacotes Cargo analisados) | 0 | 0 | 0 | **0** | ✅ Limpo |
| **Filesystem — Secrets (`trivy fs --scanners secret`)** | Workspace (excluindo `.env`, `sast-sca/sonarqube/.env`, `app/target`) | 0 | 0 | 0 | **0** | ✅ Limpo |
| **Imagens Docker (`trivy image`)** | N/A (aplicação desktop nativa Rust + GTK 4 sem `Dockerfile` ou `compose.yaml`) | — | — | — | **—** | ⏭️ N/A |

---

## Detalhamento dos Apontamentos

Nenhum apontamento (`CRITICAL`, `HIGH` ou `MEDIUM`) foi identificado nos scans de configuração (`config`), dependências (`app/Cargo.lock`) ou segredos (`secret`).

---

## Relatórios Brutos Gerados

Todos os relatórios foram gerados com permissões pertencentes ao usuário local (`jpos:jpos`) em `sast-sca/trivy/reports/`:

- **IaC / Misconfigurations:**
  - `sast-sca/trivy/reports/trivy-config-report.html`
  - `sast-sca/trivy/reports/trivy-config-report.txt`
  - `sast-sca/trivy/reports/trivy-config-report.json`
- **Filesystem (Vulnerabilidades e Secrets):**
  - `sast-sca/trivy/reports/trivy-fs-report.html`
  - `sast-sca/trivy/reports/trivy-fs-report.txt`
  - `sast-sca/trivy/reports/trivy-fs-report.json`

---

## Próximos Passos

- Nenhuma ação corretiva necessária no Trivy para este ciclo (0 vulnerabilidades, 0 secrets expostos e 0 misconfigurations).
- Para re-executar o scan sob demanda:
  ```bash
  ./sast-sca/trivy/run-trivy.sh
  ```
- Caso no futuro o projeto passe a incluir `Dockerfile` ou `compose.yaml`, adicione as tags das imagens em `IMAGES_TO_SCAN` no script `sast-sca/trivy/run-trivy.sh`.
