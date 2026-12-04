# Análise de Segurança com Trivy (`sast-sca/trivy/`)

Este diretório centraliza os testes de segurança automatizados via Docker (`aquasec/trivy:latest`) para o projeto **Linux Task Manager**.

## O que é analisado

1. **IaC / Misconfigurations (`trivy config`)**:
   - Verifica configurações de infraestrutura/Docker/IaC no repositório (se presentes), ignorando `app/target`, `sast-sca/trivy/reports` e `.git`.
2. **Filesystem & Secrets (`trivy fs --scanners vuln,secret`)**:
   - Analisa vulnerabilidades conhecidas em dependências declaradas (ex.: `app/Cargo.lock` do workspace Rust) e exposição acidental de segredos no código-fonte/arquivos versionados.
   - Arquivos locais de segredo ignorados no Git (`.env`, `sast-sca/sonarqube/.env`) são excluídos via `--skip-files`.
3. **Imagens Docker (`trivy image`)**:
   - Atualmente **N/A**: o projeto é uma aplicação desktop nativa (Rust + GTK 4 + libadwaita) sem `Dockerfile` ou `compose.yaml`. Caso containers sejam adicionados no futuro, basta preencher `IMAGES_TO_SCAN` em `run-trivy.sh`.

## Como executar

A partir da raiz do repositório:

```bash
./sast-sca/trivy/run-trivy.sh
```

### Variáveis de ambiente opcionais

| Variável | Padrão | Descrição |
|---|---|---|
| `SEVERITY` | `CRITICAL,HIGH,MEDIUM` | Severidades reportadas pelo Trivy |
| `FAIL_ON_FINDINGS` | `false` | Se `true`, retorna código de saída `1` quando houver apontamentos |
| `TRIVY_IMAGE` | `aquasec/trivy:latest` | Imagem Docker do Trivy utilizada |

Exemplo falhando em vulnerabilidades `CRITICAL` ou `HIGH`:

```bash
SEVERITY=CRITICAL,HIGH FAIL_ON_FINDINGS=true ./sast-sca/trivy/run-trivy.sh
```

## Relatórios gerados

Os relatórios brutos (ignorados no Git) ficam em `sast-sca/trivy/reports/`:

- `trivy-config-report.{json,txt,html}`
- `trivy-fs-report.{json,txt,html}`

O relatório consolidado fica em:

- `sast-sca/trivy/trivy-report.md`
