#!/usr/bin/env bash
# ==============================================================================
# Script: detect_deploy_target.sh
# Purpose: Inspects the current repository and local Docker state to determine
#          if an automated redeployment should be triggered after merging to main.
# ==============================================================================

set -euo pipefail

export PATH="/home/linuxbrew/.linuxbrew/bin:/usr/local/bin:$PATH"

REPO_ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
cd "${REPO_ROOT}"
REPO_NAME="$(basename "${REPO_ROOT}")"

HAS_DEPLOY_SCRIPT="false"
if [[ -x "./scripts/deploy.sh" ]] || [[ -f "./scripts/deploy.sh" ]]; then
    HAS_DEPLOY_SCRIPT="true"
fi

HAS_COMPOSE="false"
if [[ -f "docker-compose.yml" ]] || [[ -f "docker-compose.yaml" ]] || [[ -f "compose.yml" ]] || [[ -f "compose.yaml" ]]; then
    HAS_COMPOSE="true"
fi

RUNNING_CONTAINERS=""
if command -v docker >/dev/null 2>&1; then
    if [[ "${HAS_COMPOSE}" == "true" ]] && docker compose version >/dev/null 2>&1; then
        RUNNING_CONTAINERS="$(docker compose ps --status running --format '{{.Name}} ({{.Image}}) — {{.Status}}' 2>/dev/null || true)"
    fi
    if [[ -z "${RUNNING_CONTAINERS}" ]]; then
        RUNNING_CONTAINERS="$(docker ps --filter "name=${REPO_NAME}" --format '{{.Names}} ({{.Image}}) — {{.Status}}' 2>/dev/null || true)"
    fi
fi

echo "Repository       : ${REPO_NAME} (${REPO_ROOT})"
echo "Deploy script    : ${HAS_DEPLOY_SCRIPT} (./scripts/deploy.sh)"
echo "Docker Compose   : ${HAS_COMPOSE}"

if [[ -n "${RUNNING_CONTAINERS}" ]]; then
    echo "Running Services :"
    while IFS= read -r line; do
        echo "  - ${line}"
    done <<< "${RUNNING_CONTAINERS}"
else
    echo "Running Services : none detected"
fi

echo "----------------------------------------------------------------------"
if [[ "${HAS_DEPLOY_SCRIPT}" == "true" ]]; then
    if [[ -n "${RUNNING_CONTAINERS}" ]]; then
        echo "RECOMMENDATION: REDEPLOY via ./scripts/deploy.sh (service is actively running)"
    else
        echo "RECOMMENDATION: AVAILABLE via ./scripts/deploy.sh (run if user requested deploy, otherwise service is not currently running)"
    fi
elif [[ "${HAS_COMPOSE}" == "true" ]] && [[ -n "${RUNNING_CONTAINERS}" ]]; then
    echo "RECOMMENDATION: REDEPLOY via 'docker compose up -d --build' (compose service is actively running)"
else
    echo "RECOMMENDATION: SKIP_DEPLOY (no deploy script or running container for ${REPO_NAME})"
fi
