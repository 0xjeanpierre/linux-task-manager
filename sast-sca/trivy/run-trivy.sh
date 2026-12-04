#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
REPORT_DIR="${SCRIPT_DIR}/reports"
TRIVY_IMAGE="${TRIVY_IMAGE:-aquasec/trivy:latest}"
SEVERITY="${SEVERITY:-CRITICAL,HIGH,MEDIUM}"
FAIL_ON_FINDINGS="${FAIL_ON_FINDINGS:-false}"

mkdir -p "${REPORT_DIR}"

fix_permissions() {
  docker run --rm \
    -v "${REPORT_DIR}:/reports" \
    --entrypoint sh \
    "${TRIVY_IMAGE}" -c "chown -R $(id -u):$(id -g) /reports && chmod 0755 /reports && chmod 0644 /reports/* 2>/dev/null || true"
}
trap fix_permissions EXIT

convert_report() {
  local base_name="$1"
  docker run --rm \
    -v "${REPORT_DIR}:/reports" \
    "${TRIVY_IMAGE}" convert \
    --format table \
    --output "/reports/${base_name}.txt" \
    "/reports/${base_name}.json"

  docker run --rm \
    -v "${REPORT_DIR}:/reports" \
    "${TRIVY_IMAGE}" convert \
    --format template \
    --template "@/contrib/html.tpl" \
    --output "/reports/${base_name}.html" \
    "/reports/${base_name}.json"

  fix_permissions
}

echo ">> Executando Trivy via Docker (${TRIVY_IMAGE})"
echo ">> Projeto: ${PROJECT_ROOT}"
echo ">> Relatórios: ${REPORT_DIR}"
echo ">> Severidades: ${SEVERITY}"

echo ""
echo "=== [1/3] Scan de IaC / Misconfigurations ==="
IGNORE_ARG=()
if [ -f "${SCRIPT_DIR}/.trivyignore.yaml" ]; then
  IGNORE_ARG=(--ignorefile /workspace/sast-sca/trivy/.trivyignore.yaml)
elif [ -f "${SCRIPT_DIR}/.trivyignore" ]; then
  IGNORE_ARG=(--ignorefile /workspace/sast-sca/trivy/.trivyignore)
elif [ -f "${PROJECT_ROOT}/.trivyignore.yaml" ]; then
  IGNORE_ARG=(--ignorefile /workspace/.trivyignore.yaml)
elif [ -f "${PROJECT_ROOT}/.trivyignore" ]; then
  IGNORE_ARG=(--ignorefile /workspace/.trivyignore)
fi

EXIT_CODE_ARG=()
if [ "${FAIL_ON_FINDINGS}" = "true" ]; then
  EXIT_CODE_ARG=(--exit-code 1)
fi

docker run --rm \
  -v trivy-cache:/root/.cache/ \
  -v "${PROJECT_ROOT}:/workspace:ro" \
  -v "${REPORT_DIR}:/reports" \
  "${TRIVY_IMAGE}" config \
  --severity "${SEVERITY}" \
  "${EXIT_CODE_ARG[@]}" \
  "${IGNORE_ARG[@]}" \
  --skip-dirs /workspace/app/target \
  --skip-dirs /workspace/sast-sca/trivy/reports \
  --skip-dirs /workspace/.git \
  --format json \
  --output /reports/trivy-config-report.json \
  /workspace
convert_report "trivy-config-report"

echo ""
echo "=== [2/3] Scan de Filesystem (Vulnerabilidades e Secrets) ==="
docker run --rm \
  -v trivy-cache:/root/.cache/ \
  -v "${PROJECT_ROOT}:/workspace:ro" \
  -v "${REPORT_DIR}:/reports" \
  "${TRIVY_IMAGE}" fs \
  --scanners vuln,secret \
  --severity "${SEVERITY}" \
  "${EXIT_CODE_ARG[@]}" \
  "${IGNORE_ARG[@]}" \
  --skip-dirs /workspace/app/target \
  --skip-dirs /workspace/sast-sca/trivy/reports \
  --skip-dirs /workspace/.git \
  --skip-files /workspace/.env \
  --skip-files /workspace/sast-sca/sonarqube/.env \
  --format json \
  --output /reports/trivy-fs-report.json \
  /workspace
convert_report "trivy-fs-report"

echo ""
echo "=== [3/3] Scan de Imagens Docker ==="
# Aplicação desktop nativa (Rust + GTK 4), sem Dockerfile ou compose.yaml no momento.
IMAGES_TO_SCAN=()
if [ "${#IMAGES_TO_SCAN[@]}" -eq 0 ]; then
  echo ">> Nenhuma imagem Docker configurada para este projeto (aplicação desktop nativa sem Dockerfile/compose.yaml)."
else
  for IMG in "${IMAGES_TO_SCAN[@]}"; do
    SAFE_NAME="$(echo "${IMG}" | tr '/:' '__')"
    echo ">> Escaneando imagem: ${IMG}"
    docker run --rm \
      -v trivy-cache:/root/.cache/ \
      -v /var/run/docker.sock:/var/run/docker.sock \
      -v "${PROJECT_ROOT}:/workspace:ro" \
      -v "${REPORT_DIR}:/reports" \
      "${TRIVY_IMAGE}" image \
      --severity "${SEVERITY}" \
      --ignore-unfixed \
      "${EXIT_CODE_ARG[@]}" \
      "${IGNORE_ARG[@]}" \
      --format json \
      --output "/reports/trivy-image-${SAFE_NAME}.json" \
      "${IMG}"
    convert_report "trivy-image-${SAFE_NAME}"
  done
fi

echo ""
echo ">> Ajustando permissões dos relatórios para $(id -un):$(id -gn)..."
fix_permissions

echo ""
echo ">> Scans concluídos com sucesso. Relatórios salvos em: ${REPORT_DIR}"
ls -lh "${REPORT_DIR}"
