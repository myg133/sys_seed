#!/usr/bin/env bash
# 发布：改 environments/<env>.yaml 的镜像 tag → 提交 → 推送（ArgoCD 自动同步）。
#
# 用法：./scripts/deploy.sh <uat|production> <tag>
#
# ⚠️ 纪律：不手动改集群。集群状态 = 本仓库的 environments 文件（见 ../README.md）。
set -euo pipefail

ENV_NAME="${1:-}"
TAG="${2:-}"
case "$ENV_NAME" in
  uat|production) : ;;
  *)
    echo "用法: $0 <uat|production> <tag>（如 v0.2.0）" >&2
    exit 2
    ;;
esac
if [ -z "$TAG" ]; then
  echo "用法: $0 <uat|production> <tag>（如 v0.2.0）" >&2
  exit 2
fi

cd "$(dirname "$0")/.."
FILE="environments/${ENV_NAME}.yaml"
[ -f "$FILE" ] || { echo "✗ 找不到 $FILE" >&2; exit 2; }

BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [ "$BRANCH" != "deploy" ]; then
  echo "✗ 当前分支是 $BRANCH —— 发布必须提交到 deploy 分支" >&2
  exit 2
fi

if ! grep -qE '^  tag: ' "$FILE"; then
  echo "✗ $FILE 里没有 image.tag（格式变了？）" >&2
  exit 2
fi

OLD_TAG="$(grep -E '^  tag: ' "$FILE" | head -1 | sed -E 's/^  tag: //')"
if [ "$OLD_TAG" = "$TAG" ]; then
  echo "= $ENV_NAME 已经是 $TAG，无改动"
else
  sed -i -E "s/^  tag: .*/  tag: ${TAG}/" "$FILE"
  git add "$FILE"
  git commit -q -m "[Deploy] ${ENV_NAME} 镜像 → ${TAG}"
  git push -q origin deploy
  echo "✓ 已提交并推送：${ENV_NAME} ${OLD_TAG} → ${TAG}"
fi

echo
echo "下一步："
echo "  1) ArgoCD 同步（若已装 argocd CLI）：argocd app wait base-platform-${ENV_NAME} --health --timeout 300"
echo "  2) 健康检查：./scripts/healthcheck.sh ${ENV_NAME}"
echo "  3) 写发布快照：releases/${TAG}.yaml（格式见 releases/README.md）"
