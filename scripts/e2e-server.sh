#!/usr/bin/env bash
# E2E 的**同源**服务：`platform-server` 托管 `apps/shell/dist`，API 与页面同源。
#
# 为什么不跨源：本仓**没有 CORS 层**。页面在 `:4173`、API 在 `:8080` 时
# 浏览器会拦掉 `fetch('/api/config/branding')`，标题/主色永远不会变（R17）。
#
# 前置：
#   - `DATABASE_URL_TEST`：**管理员**连接串（库名必须恰好 `base_test`）；
#   - 迁移用管理员连接跑，serve 用普通角色 `base_app`（超管会绕过 RLS，
#     `base serve` 的启动自检会直接拒绝）。
#
# 夹具：起服务前会跑 `scripts/seed-e2e.sh`（显式、幂等，只写 `base_test`）——
# E2E 需要的三个账号不再依赖任何后端测试的副作用（D101）。
set -euo pipefail

cd "$(dirname "$0")/.."

ADMIN_URL="${DATABASE_URL_TEST:-}"
if [ -z "$ADMIN_URL" ]; then
  echo "✗ 缺少 DATABASE_URL_TEST（管理员连接串，库名必须是 base_test）。" >&2
  echo "  E2E 需要先跑迁移；示例：postgres://base:base@127.0.0.1:5432/base_test" >&2
  exit 2
fi
case "$ADMIN_URL" in
  */base_dev*)
    echo "✗ 拒绝在 base_dev 上跑 E2E —— 测试库只能是 base_test。" >&2
    exit 2
    ;;
esac

# 管理员 → 应用角色（开发环境的弱口令见 deploy/seed/02-app-role.sql）。
APP_URL="$(printf '%s' "$ADMIN_URL" | sed -E 's#://[^@]+@#://base_app:base@#')"

# 复用 worktree 的共享 target（工作区布局下在 ../code/target）。
if [ -z "${CARGO_TARGET_DIR:-}" ] && [ -d ../code/target ]; then
  CARGO_TARGET_DIR="$(cd ../code/target && pwd)"
  export CARGO_TARGET_DIR
fi

export BASE_STATIC_DIR="${BASE_STATIC_DIR:-apps/shell/dist}"
export BASE_MANIFEST_ROOT="${BASE_MANIFEST_ROOT:-.}"
export BASE_LOG_LEVEL="${BASE_LOG_LEVEL:-warn}"

# 文件存储（REQ-018）：E2E 用**本地 FS** 后端（临时目录，跑完不清理也无所谓）。
# 不配这三个变量时 `/api/storage/*` 不挂载 → `e2e/files-io-newui.spec.ts` 会跳过。
export BASE_STORAGE_ROOT="${BASE_STORAGE_ROOT:-$(mktemp -d)}"
export BASE_STORAGE_PRESIGN_SECRET="${BASE_STORAGE_PRESIGN_SECRET:-e2e-presign-secret}"
export BASE_STORAGE_PRESIGN_KEY_ID="${BASE_STORAGE_PRESIGN_KEY_ID:-k-e2e}"

# ---------------------------------------------------------------------------
# 认证密钥（**必须注入，否则服务起不来** —— 见下方说明）
# ---------------------------------------------------------------------------
#
# ⚠️ **这个缺口是 REQ-021 才发现的**：脚本此前**完全没有**注入 JWT 私钥与
# IAM 密钥 → 在**干净环境**里 `base serve` 会在启动自检处失败：
#
#   ✗ 认证与账号体系初始化失败：[INTERNAL_ERROR] ... the JWT signing key is
#     not a valid PKCS#8 EC key: InvalidKeyFormat
#
# → Playwright 的 webServer 拿不到服务 → 页面收到**空响应** →
#   SDK 报 `client.INTERNAL_ERROR`（"响应无法解析"）→
#   **看起来像前端坏了，其实是服务没起来**。
#
# 之前 REQ-011/012 的 E2E 能过，是因为**手工**起过带密钥的服务，
# Playwright 的 `reuseExistingServer: true` 复用了它 —— **掩盖了这个缺口**。
#
# 密钥是**每次运行现生成**的测试密钥（不落盘、不入库、不是生产密钥）：
# - JWT 私钥必须是 **PKCS#8 EC**（不是 RSA、不是 SEC1）
# - IAM 密钥必须是 **base64url**（含 `+/=` 会触发 `IAM_CONFIG_INVALID_VALUE`）

if [ -z "${BASE_JWT_PRIVATE_KEY:-}" ]; then
  echo "生成临时 JWT 私钥（PKCS#8 EC）…"
  BASE_JWT_PRIVATE_KEY="$(openssl ecparam -name prime256v1 -genkey -noout 2>/dev/null \
    | openssl pkcs8 -topk8 -nocrypt)"
  export BASE_JWT_PRIVATE_KEY

  # ⚠️ **落盘**（REQ-022 / D238）：E2E 要证明 D204 的「用户所见 = 实际授予」，
  # 就得**自己签**一个 scope 更大的票据 → 需要**测试侧持有私钥**。
  # 而 Playwright 是**另一个进程**（`playwright.config.ts` 的 webServer）→
  # 读不到这里的 `export` → **只 export 不落盘 = 判据恒真**
  # （只证明「验签在工作」，证明不了「scope 不能被放大」）。
  #
  # - 权限 **0600**；- **不入 Git**（`target/` 已被 `.gitignore` 忽略）；
  # - **每次运行覆盖**。
  JWT_KEY_FILE="${BASE_JWT_KEY_FILE:-target/e2e-jwt-private.pem}"
  mkdir -p "$(dirname "$JWT_KEY_FILE")"
  printf '%s\n' "$BASE_JWT_PRIVATE_KEY" > "$JWT_KEY_FILE"
  chmod 600 "$JWT_KEY_FILE"
  echo "  JWT 私钥已落盘：$JWT_KEY_FILE（0600，不入库，每次运行覆盖）"
fi
export BASE_JWT_KID="${BASE_JWT_KID:-e2e-kid}"
export BASE_JWT_ISSUER="${BASE_JWT_ISSUER:-https://e2e.base}"
export BASE_JWT_AUDIENCE="${BASE_JWT_AUDIENCE:-e2e-aud}"

if [ -z "${BASE_IAM_SECRET_KEY:-}" ]; then
  echo "生成临时 IAM 密钥（base64url）…"
  BASE_IAM_SECRET_KEY="$(head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d '=')"
  export BASE_IAM_SECRET_KEY
fi

echo "迁移（管理员连接）…"
DATABASE_URL="$ADMIN_URL" cargo run -q -p platform-server --bin base -- migrate up

# ---------------------------------------------------------------------------
# 模块迁移（`modules/*/migrations`）—— 平台的 `migrate up` **不含**模块表
# ---------------------------------------------------------------------------
#
# ⚠️ 不应用的话 `/api/leave/requests` 直接 500：
#   relation "public.leave_request" does not exist
# 模块表是「模块自带迁移」的形态（leave / sandbox），部署与 E2E 都要应用。
echo "模块迁移（modules/*/migrations）…"
for up in modules/*/migrations/*.up.sql; do
  [ -e "$up" ] || continue
  if command -v psql >/dev/null 2>&1; then
    psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -q -f "$up"
  else
    podman exec -i base-postgres psql -v ON_ERROR_STOP=1 -q -U base -d base_test < "$up"
  fi
done

# 模块表的租户策略（RLS）由 `xtask` 按 manifest 的 `tenantScoped` 生成 ——
# 缺了它等于「该表完全无隔离」。
echo "租户策略（模块表）…"
DATABASE_URL="$ADMIN_URL" cargo run -q -p xtask -- tenant-policies >/dev/null

# ---------------------------------------------------------------------------
# back-channel 登出的 **mock 接收端**（REQ-022 / D237）
# ---------------------------------------------------------------------------
#
# ⚠️ **夹具顺序钉死**：**先起 mock → 再播种**（D237 §2）——
# `platform_oauth_client.backchannel_logout_uri` 里含 `$MOCK_PORT` →
# 端口必须**先**定下来，播种才知道往哪写。
#
# ⚠️ **必须是独立进程**（D237）：出站 HTTP 的**真实性**是 AC-S-149 的全部价值
# → 在 E2E 进程里 mock HTTP = 把被测逻辑本身 mock 掉（dev-guide §9.13）。
MOCK_PORT="${MOCK_PORT:-19999}"
export MOCK_PORT
export MOCK_LOG_FILE="${MOCK_LOG_FILE:-target/mock-logout-received.jsonl}"

echo "启动 back-channel 登出 mock（127.0.0.1:${MOCK_PORT}）…"
./scripts/mock-logout-receiver.sh &
MOCK_PID=$!

# 等它**真的在监听**（否则第一次登出打到一个还没起来的端口 → 误判成「没投递」）。
mock_ready=0
for _ in $(seq 1 50); do
  if curl -sf -o /dev/null --max-time 1 "http://127.0.0.1:${MOCK_PORT}/"; then
    mock_ready=1
    break
  fi
  sleep 0.1
done
if [ "$mock_ready" -ne 1 ]; then
  echo "✗ back-channel 登出 mock 没能在 127.0.0.1:${MOCK_PORT} 上监听。" >&2
  kill "$MOCK_PID" 2>/dev/null || true
  exit 1
fi

echo "播种 E2E 夹具（显式、幂等；D101）…"
DATABASE_URL_TEST="$ADMIN_URL" ./scripts/seed-e2e.sh

echo "启动 base serve（同源，静态目录 ${BASE_STATIC_DIR}）…"
DATABASE_URL="$APP_URL" cargo run -q -p platform-server --bin base -- serve &
SERVER_PID=$!

# 退出时把 mock 一起收掉（否则端口一直被占着，下一轮起不来）。
cleanup() {
  kill "$MOCK_PID" 2>/dev/null || true
  kill "$SERVER_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

wait "$SERVER_PID"
