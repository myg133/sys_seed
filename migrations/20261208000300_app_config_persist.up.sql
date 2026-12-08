-- 外部应用配置的持久化（契约 §9.1「平台是唯一持久化」）。
--
-- # 为什么新开一张表
--
-- 现有三张配置表承载的是**平台自身**的配置：
--   - `platform_config`（平台层，写入只走 SECURITY DEFINER 函数，且无删除通道）
--   - `platform_tenant_config`（租户层，`(tenant_id, key)`，**没有 app 维度**）
--   - `platform_user_config`（用户层）
--
-- 应用配置需要「层 × 应用 × 租户 × 用户」四维定位，且一次写入是一批键
-- （要么全成、要么全不成）。混用现有表会把平台自身的开关和应用配置塞进
-- 同一命名空间，还会受 `platform_config` 不可删除的限制（清空 = 删除覆盖）。
--
-- # 形状
--
-- `scope` 决定另外两列的含义：
--   - `platform`：tenant_id = ''、user_id = ''（全局，对所有租户生效）
--   - `tenant`  ：tenant_id = <租户>、user_id = ''
--   - `user`    ：tenant_id = <租户>、user_id = <用户>
--
-- 主键 `(scope, tenant_id, user_id, app_id, key)`：同一个键在不同层各存一行，
-- 合并顺序仍由 `AppConfigService` 决定（default → platform → tenant → user）。
--
-- # RLS
--
-- 租户行/用户行按 `app.tenant_id` 隔离；平台行对所有租户可见（这是设计），
-- 所以策略对 `scope = 'platform'` 放行。
--
-- 可逆：配套 20261208000300_app_config_persist.down.sql。

CREATE TABLE IF NOT EXISTS platform_app_config (
    scope      TEXT        NOT NULL CHECK (scope IN ('platform', 'tenant', 'user')),
    tenant_id  TEXT        NOT NULL DEFAULT '',
    user_id    TEXT        NOT NULL DEFAULT '',
    app_id     TEXT        NOT NULL,
    key        TEXT        NOT NULL,
    value      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (scope, tenant_id, user_id, app_id, key),
    CONSTRAINT platform_app_config_scope_shape CHECK (
        (scope = 'platform' AND tenant_id = '' AND user_id = '')
        OR (scope = 'tenant' AND tenant_id <> '' AND user_id = '')
        OR (scope = 'user' AND tenant_id <> '' AND user_id <> '')
    )
);

COMMENT ON TABLE platform_app_config IS '外部应用配置（三层；platform 行对所有租户可见，tenant/user 行按 RLS 隔离）';
COMMENT ON COLUMN platform_app_config.scope IS '配置层：platform / tenant / user';
COMMENT ON COLUMN platform_app_config.tenant_id IS '租户；platform 层为空串';
COMMENT ON COLUMN platform_app_config.user_id IS '用户；platform / tenant 层为空串';

ALTER TABLE platform_app_config ENABLE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS platform_app_config_isolation ON platform_app_config;
CREATE POLICY platform_app_config_isolation ON platform_app_config
    USING (
        scope = 'platform'
        OR tenant_id = current_setting('app.tenant_id', true)
    )
    WITH CHECK (
        scope = 'platform'
        OR tenant_id = current_setting('app.tenant_id', true)
    );

-- 启动装载按应用取全部层。
CREATE INDEX IF NOT EXISTS platform_app_config_app_idx
    ON platform_app_config (app_id, scope, tenant_id);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_app_config TO base_platform_app';
    END IF;
END
$$;
