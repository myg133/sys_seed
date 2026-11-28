-- 外部模块的应用级用户配置（契约 §9.2 / §9.12）。
--
-- 平台级与租户级复用已有表：
--   platform_config         key = 'app.<appId>.<...>'
--   platform_tenant_config  key = 'app.<appId>.<...>'
-- 本表只补「用户层」，按 (tenant_id, user_id, key) 唯一。

CREATE TABLE IF NOT EXISTS platform_user_config (
    tenant_id  TEXT        NOT NULL,
    user_id    TEXT        NOT NULL,
    app_id     TEXT        NOT NULL,
    key        TEXT        NOT NULL,
    value      JSONB       NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, user_id, key)
);

COMMENT ON TABLE platform_user_config IS '外部模块的用户级配置覆盖（契约 §9.2；key 形如 app.<id>.<...>）';
COMMENT ON COLUMN platform_user_config.app_id IS '冗余列，便于按应用清理/导出；真正的键仍是 key';

CREATE INDEX IF NOT EXISTS platform_user_config_app_idx
    ON platform_user_config (tenant_id, app_id);

ALTER TABLE platform_user_config ENABLE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS platform_user_config_tenant_isolation ON platform_user_config;
CREATE POLICY platform_user_config_tenant_isolation ON platform_user_config
    USING (tenant_id = current_setting('app.tenant_id', true))
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true));

-- 应用角色存在时才授权（本地/CI 可能还没建角色）。
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_user_config TO base_platform_app';
    END IF;
END $$;
