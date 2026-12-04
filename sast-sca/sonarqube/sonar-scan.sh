#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
ENV_FILE="$SCRIPT_DIR/.env"

if [[ -f "$ENV_FILE" ]]; then
  set -a
  # shellcheck disable=SC1090
  source "$ENV_FILE"
  set +a
fi

SONAR_HOST_URL="${SONAR_HOST_URL:-http://sonarqube.lab}"
PROJECT_KEY="${PROJECT_KEY:-task-manager}"
SONAR_TOKEN="${SONAR_TOKEN:-}"

if [[ -z "$SONAR_TOKEN" || "$SONAR_TOKEN" == "sqp_SEU_TOKEN_AQUI" ]]; then
  echo "Erro: defina SONAR_TOKEN em $ENV_FILE antes de rodar o scan." >&2
  exit 1
fi

echo ">> Iniciando SonarQube Scanner..."
echo ">> Servidor: $SONAR_HOST_URL"
echo ">> Projeto:  $PROJECT_KEY"

docker run --rm \
  --network host \
  -e SONAR_HOST_URL="$SONAR_HOST_URL" \
  -e SONAR_TOKEN="$SONAR_TOKEN" \
  -v "$ROOT_DIR:/usr/src" \
  sonarsource/sonar-scanner-cli \
  -Dproject.settings=/usr/src/sast-sca/sonarqube/sonar-project.properties \
  -Dsonar.projectKey="$PROJECT_KEY"
