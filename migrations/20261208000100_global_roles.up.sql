-- 平台级角色（全局角色）与用户授予（ADR-0002 D2）。
--
-- # 为什么需要这张表
--
-- 平台运维此前靠「保留租户 `platform-ops`」承载 —— 身份被绑死在一个租户上，
-- 无法与业务身份并存，且占用了「租户 = 企业」的语义。
-- ADR-0002 定死：**平台级角色授予用户**，与租户内角色分两层。
--
-- # 判据
--
-- `/api/platform/*` 校验「当前用户持有 `platform-ops` 全局角色」，
-- 不再校验租户 ID；平台运维用户正常登录自己的业务租户。
--
-- 可逆：配套 20261208000100_global_roles.down.sql。

CREATE TABLE IF NOT EXISTS platform_global_role (
    code        TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT
);

COMMENT ON TABLE platform_global_role IS '平台级角色（跨租户，授予用户；ADR-0002 D2）';

INSERT INTO platform_global_role (code, name, description)
VALUES ('platform-ops', '平台运维', '管理租户、平台级配置与平台级 OAuth 客户端')
ON CONFLICT (code) DO NOTHING;

CREATE TABLE IF NOT EXISTS platform_user_global_role (
    user_id    TEXT NOT NULL,
    role_code  TEXT NOT NULL REFERENCES platform_global_role(code) ON DELETE CASCADE,
    granted_by TEXT,
    granted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, role_code)
);

COMMENT ON TABLE platform_user_global_role IS '全局角色授予（user_id = platform_iam_user.id，全局主键）';

CREATE INDEX IF NOT EXISTS platform_user_global_role_role_idx
    ON platform_user_global_role (role_code);

-- 迁移：现有 `platform-ops` 租户里的用户转成全局角色授予（保留既有能力）。
INSERT INTO platform_user_global_role (user_id, role_code, granted_by)
SELECT u.id, 'platform-ops', 'migration'
FROM platform_iam_user u
WHERE u.tenant_id = 'platform-ops' AND u.status = 'active'
ON CONFLICT (user_id, role_code) DO NOTHING;

-- 应用角色授权（平台表无 RLS，靠表级权限控制）。
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_global_role TO base_platform_app';
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_user_global_role TO base_platform_app';
    END IF;
END
$$;
