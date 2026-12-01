#!/usr/bin/env bash
# 健康检查：rollout 状态 + /health/live + /health/ready（端口转发探测，不依赖 ingress）。
#
# 用法：./scripts/healthcheck.sh <uat|production>
#
# 退出码：0 = 健康；1 = 不健康（rollout 未完成 / 探针失败）。
set -euo pipefail

ENV_NAME="${1:-}"
case "$ENV_NAME" in
  uat) NAMESPACE="base-platform-uat" ;;
  production) NAMESPACE="base-platform" ;;
  *)
    echo "用法: $0 <uat|production>" >&2
    exit 2
    ;;
esac

command -v kubectl >/dev/null || { echo "✗ 需要 kubectl" >&2; exit 2; }

echo "== rollout 状态（namespace ${NAMESPACE}）=="
kubectl -n "$NAMESPACE" rollout status deployment/base-platform --timeout=180s

echo "== 探针（端口转发 → 本机 18080）=="
kubectl -n "$NAMESPACE" port-forward svc/base-platform 18080:80 >/dev/null 2>&1 &
FORWARD_PID=$!
trap 'kill "$FORWARD_PID" 2>/dev/null || true' EXIT

# 端口转发就绪需要一点时间（失败重试 20 次 × 0.5s）。
ready=0
for _ in $(seq 1 20); do
  if curl -fsS -m 2 http://127.0.0.1:18080/health/live >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 0.5
done
if [ "$ready" -ne 1 ]; then
  echo "✗ /health/live 不可达（端口转发失败？）" >&2
  exit 1
fi

curl -fsS -m 5 http://127.0.0.1:18080/health/live; echo
if ! curl -fsS -m 5 http://127.0.0.1:18080/health/ready; then
  echo "✗ /health/ready 失败（迁移未跑 / 数据库不可达？）" >&2
  exit 1
fi
echo
echo "✓ ${ENV_NAME} 健康"
