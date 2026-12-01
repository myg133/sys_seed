-- 平台租户主表 + 平台运维租户（super admin）初始化（REQ-023 租户管理）。
--
-- # 为什么现在才有「租户主表」
--
-- 此前租户是**隐式**的（各表里的 `tenant_id` 文本），没有地方存「租户叫什么、
-- 是不是停用了、谁建的」。租户只能靠运维脚本直连库创建。
--
-- # 三层角色组织（本迁移建立第一层）
--
-- | 层 | 身份 | 能做什么 |
-- |---|---|---|
-- | **平台运维** | 保留租户 `platform-ops` 下的 super admin | 建/停用租户（`platform:tenant:*`） |
-- | 租户管理员 | 每个租户的 `platform-admin` 角色 | 管本租户的用户与角色 |
-- | 普通用户 | `platform-user` 角色 | 业务操作（SELF 范围） |
--
-- ⚠️ `platform-ops` 是**保留租户 ID**：业务租户不得使用（创建接口会拒绝）。
--
-- # super admin 的初始密码
--
-- 迁移里写入的哈希对应初始密码 `SuperAdmin!2026`（Argon2id，参数与
-- `check_password_policy` / `password::hash_password` 一致）。
-- **首次登录后必须改密**（见 deploy/RUNBOOK.md）。
-- 用 `ON CONFLICT DO NOTHING`：迁移只跑一次，但手工重跑**不会**把改过的密码重置回去。
--
-- 可逆：配套 20261201000100_platform_tenant.down.sql。

CREATE TABLE IF NOT EXISTS platform_tenant (
    tenant_id  TEXT        PRIMARY KEY,
    name       TEXT        NOT NULL,
    status     TEXT        NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'suspended')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_by TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

COMMENT ON TABLE platform_tenant IS '租户主表（平台级，无 RLS：租户行本身不属于任何租户）';
COMMENT ON COLUMN platform_tenant.status IS 'active / suspended（停用不删数据）';

-- 回填：库里已存在的租户（以用户表为准；`platform-ops` 单独插入）。
INSERT INTO platform_tenant (tenant_id, name, status, created_by)
SELECT DISTINCT u.tenant_id, u.tenant_id, 'active', 'migration'
FROM platform_iam_user u
WHERE u.tenant_id <> 'platform-ops'
  AND u.tenant_id NOT LIKE '%#%'
ON CONFLICT (tenant_id) DO NOTHING;

-- 平台运维租户（保留 ID `platform-ops`）。
-- ⚠️ 不用 `platform`：它已被 D72 保留为**配置作用域**的伪租户值，
--   真实租户取它会让平台级读取与租户级读取撞车（配置服务直接 403 ReservedTenant）。
INSERT INTO platform_tenant (tenant_id, name, status, created_by)
VALUES ('platform-ops', '平台运维', 'active', 'migration')
ON CONFLICT (tenant_id) DO NOTHING;

-- 平台租户的内置角色（与其它租户同款；platform-admin 的权限是注册表全集）。
INSERT INTO platform_role (tenant_id, id, code, name, data_scope, builtin)
VALUES ('platform-ops', 'builtin-platform-admin', 'platform-admin', '平台管理员', 'ALL', true),
       ('platform-ops', 'builtin-platform-user',  'platform-user',  '平台用户',   'SELF', true)
ON CONFLICT (tenant_id, id) DO NOTHING;

-- super admin 账号（初始密码 SuperAdmin!2026）。
INSERT INTO platform_iam_user (id, tenant_id, username, email, password_hash, status, display_name)
VALUES (
    'admin-platform-ops',
    'platform-ops',
    'superadmin',
    'superadmin@platform.local',
    '$argon2id$v=19$m=16384,t=2,p=1$OEVLVGpwMGFrRjU5bkNWSTh3V0h2dz09$A5LC5MlOiKxv6E1s7RBOwL8ByGp2ddIw1obXiwg+tuo',
    'active',
    '平台超级管理员'
)
ON CONFLICT (id) DO NOTHING;

INSERT INTO platform_user_role (tenant_id, user_id, role_id)
VALUES ('platform-ops', 'admin-platform-ops', 'builtin-platform-admin')
ON CONFLICT DO NOTHING;

-- 让权限缓存立刻失效（否则 platform 租户首次请求会拿到空缓存 → fail closed）。
INSERT INTO platform_permission_epoch (tenant_id, epoch) VALUES ('platform-ops', 1)
ON CONFLICT (tenant_id) DO UPDATE
SET epoch = platform_permission_epoch.epoch + 1, updated_at = now();

-- 权限点注册表（与 crates/platform-iam/manifest.json 双向对账）。
INSERT INTO platform_permission (code, name, kind, source)
VALUES ('platform:tenant:read',  '查看租户',       'menu',   'crates/platform-iam/manifest.json'),
       ('platform:tenant:write', '创建与停用租户', 'button', 'crates/platform-iam/manifest.json')
ON CONFLICT (code) DO NOTHING;

-- 应用角色授权（平台表无 RLS，靠表级权限控制；只给应用角色，不放开给 PUBLIC）。
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_tenant TO base_platform_app';
    END IF;
END
$$;
