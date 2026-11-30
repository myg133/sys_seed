#!/usr/bin/env bash
# 新建租户（幂等）：租户 ID + 一个内置管理员账号。
#
# # 为什么是脚本而不是接口
#
# 平台**没有**租户管理 API/UI：租户是部署期概念（REQ-006 的隔离模式），
# 由运维在库初始化时建立，而不是业务用户在线自助创建。
# 这个脚本等价于「租户初始化」，用管理员连接直接写库。
#
# # 用法
#
#   ./scripts/create-tenant.sh <tenant_id> <admin_email> <admin_password>
#
#   ./scripts/create-tenant.sh acme admin@acme.com 'S3cure-Pass!2026'
#
# 环境变量（都有默认值）：
#   DB_CONTAINER=base-postgres  DB_NAME=base_test  DB_USER=base
set -euo pipefail

TENANT="${1:-}"
EMAIL="${2:-}"
PASSWORD="${3:-}"
if [ -z "$TENANT" ] || [ -z "$EMAIL" ] || [ -z "$PASSWORD" ]; then
  echo "用法: $0 <tenant_id> <admin_email> <admin_password>" >&2
  exit 2
fi
if ! printf '%s' "$TENANT" | grep -Eq '^[a-z][a-z0-9-]*$'; then
  echo "✗ tenant_id 必须匹配 ^[a-z][a-z0-9-]*$（会进配置键、权限点与请求头）" >&2
  exit 2
fi
if [ "${#PASSWORD}" -lt 12 ]; then
  echo "✗ 密码至少 12 位（与平台密码策略一致）" >&2
  exit 2
fi

CONTAINER="${DB_CONTAINER:-base-postgres}"
DB_NAME="${DB_NAME:-base_test}"
DB_USER="${DB_USER:-base}"

command -v argon2 >/dev/null || { echo "✗ 需要 argon2 CLI（apt install argon2）" >&2; exit 2; }

SALT="$(openssl rand -base64 16)"
PHC="$(printf '%s' "$PASSWORD" | argon2 "$SALT" -id -e -l 32 -m 14 -t 2 -p 1 | tr -d '\n')"
USER_ID="admin-$TENANT"

podman exec -i "$CONTAINER" psql -v ON_ERROR_STOP=1 -U "$DB_USER" -d "$DB_NAME" \
  -v tenant="$TENANT" -v email="$EMAIL" -v phc="$PHC" -v uid="$USER_ID" <<'SQL'
-- 内置角色（权限是注册表全集的动态视图；普通用户是 SELF 范围）
INSERT INTO platform_role (tenant_id, id, code, name, data_scope, builtin)
VALUES (:'tenant', 'builtin-platform-admin', 'platform-admin', '平台管理员', 'ALL', true),
       (:'tenant', 'builtin-platform-user',  'platform-user',  '普通用户',   'SELF', true)
ON CONFLICT (tenant_id, id) DO NOTHING;

-- 管理员账号
INSERT INTO platform_iam_user (id, tenant_id, username, email, password_hash, status, display_name)
VALUES (:'uid', :'tenant', :'email', :'email', :'phc', 'active', '租户管理员')
ON CONFLICT (id) DO UPDATE
SET password_hash = EXCLUDED.password_hash,
    status = 'active',
    failed_attempts = 0,
    locked_until = NULL;

-- 绑内置管理员
INSERT INTO platform_user_role (tenant_id, user_id, role_id)
VALUES (:'tenant', :'uid', 'builtin-platform-admin')
ON CONFLICT DO NOTHING;

-- 让权限缓存立刻失效（否则首次请求会拿到空缓存 → fail closed）
INSERT INTO platform_permission_epoch (tenant_id, epoch) VALUES (:'tenant', 1)
ON CONFLICT (tenant_id) DO UPDATE
SET epoch = platform_permission_epoch.epoch + 1, updated_at = now();
SQL

echo "✓ 租户已就绪"
echo "  租户      : $TENANT"
echo "  管理员    : $EMAIL"
echo "  用户 ID   : $USER_ID"
echo "  登录方式  : 登录页填租户 $TENANT + 上面的邮箱与密码"
