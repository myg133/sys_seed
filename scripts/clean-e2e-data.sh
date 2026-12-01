#!/usr/bin/env bash
# 清理 E2E 用例留在 `base_test` 里的测试数据。
#
# 覆盖 `e2e/buttons-newui.spec.ts` 与 `e2e/files-io-newui.spec.ts` 创建的夹具：
#   - 角色            code  = e2e-role-*
#   - 通知模板        code  = e2e.tpl.*
#   - OAuth 客户端    name  = E2E 客户端 *
#   - 组织节点        code  = e2e-dept-* / name = E2E 部门 *
#   - 请假单          reason = E2E 请假 *
#   - 存储对象/任务   object_key = imports/ui-import-*
#
# ⚠️ 只删**带上述前缀**的行 —— 不会碰真实数据。
# 用法：./scripts/clean-e2e-data.sh（需要 base-postgres 容器在跑）
set -euo pipefail

cd "$(dirname "$0")/.."

DB_NAME="${DB_NAME:-base_test}"
CONTAINER="${DB_CONTAINER:-base-postgres}"

if [ "$DB_NAME" = "base_dev" ]; then
  echo "✗ 拒绝清理 base_dev（E2E 只在 base_test 上跑）" >&2
  exit 2
fi

podman exec -i "$CONTAINER" psql -v ON_ERROR_STOP=1 -q -U base -d "$DB_NAME" <<'SQL'
BEGIN;
DELETE FROM platform_user_role
 WHERE role_id IN (SELECT id FROM platform_role WHERE code LIKE 'e2e-role-%');
DELETE FROM platform_role_permission
 WHERE role_id IN (SELECT id FROM platform_role WHERE code LIKE 'e2e-role-%');
DELETE FROM platform_role WHERE code LIKE 'e2e-role-%';

DELETE FROM platform_notify_template WHERE code LIKE 'e2e.tpl.%';

DELETE FROM platform_oauth_client WHERE name LIKE 'E2E 客户端 %';

DELETE FROM org_node
 WHERE code LIKE 'e2e-dept-%' OR name LIKE 'E2E 部门 %';

DELETE FROM leave_request WHERE reason LIKE 'E2E 请假 %';

DELETE FROM platform_user_role WHERE tenant_id LIKE 'e2e-t%';
DELETE FROM platform_iam_user WHERE tenant_id LIKE 'e2e-t%';
DELETE FROM platform_role WHERE tenant_id LIKE 'e2e-t%';
DELETE FROM platform_permission_epoch WHERE tenant_id LIKE 'e2e-t%';
DELETE FROM platform_tenant WHERE tenant_id LIKE 'e2e-t%';

DELETE FROM platform_storage_job WHERE object_key LIKE 'imports/ui-import-%';
DELETE FROM platform_storage_object WHERE object_key LIKE 'imports/ui-import-%';
COMMIT;
SQL

echo "✓ 已清理 E2E 测试数据（库 ${DB_NAME}）"
