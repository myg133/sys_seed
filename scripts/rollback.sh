#!/usr/bin/env bash
# 回滚：把 environments/<env>.yaml 的镜像 tag 改回旧版本并提交（ArgoCD 自动同步）。
#
# 用法：./scripts/rollback.sh <uat|production> <旧 tag>
#
# ⚠️ 回滚**必须**是提交（不是 `kubectl rollout undo`）——不然下次 ArgoCD 同步
#    又会把新 tag 滚回来，集群与仓库不一致（见 ../README.md）。
set -euo pipefail

ENV_NAME="${1:-}"
TAG="${2:-}"
if [ -z "$ENV_NAME" ] || [ -z "$TAG" ]; then
  echo "用法: $0 <uat|production> <旧 tag>（如 v0.1.0）" >&2
  exit 2
fi

cd "$(dirname "$0")/.."
FILE="environments/${ENV_NAME}.yaml"
[ -f "$FILE" ] || { echo "✗ 找不到 $FILE" >&2; exit 2; }

CURRENT="$(grep -E '^  tag: ' "$FILE" | head -1 | sed -E 's/^  tag: //')"
echo "回滚：${ENV_NAME} ${CURRENT} → ${TAG}"
./scripts/deploy.sh "$ENV_NAME" "$TAG"
echo
echo "⚠️ 回滚后确认：${ENV_NAME} 的健康检查通过再收工 —— ./scripts/healthcheck.sh ${ENV_NAME}"
