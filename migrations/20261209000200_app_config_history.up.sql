-- 应用配置的变更历史（契约 §9.7「一键回滚到任意 revision」）。
--
-- 每次写入记一条：本次动了哪些键、这些键的**旧值**（before）与**新值**（after）。
-- 回滚 = 用某条历史的 `before` 再写一次（"撤销这次变更"），因此不需要存整层快照。
--
-- `revision` 是平台进程内的写入计数（重启归零），**不要**用它排序 ——
-- 排序用自增 `id`（跨重启单调）。
--
-- 可逆：配套 20261209000200_app_config_history.down.sql。

CREATE TABLE IF NOT EXISTS platform_app_config_history (
    id           BIGSERIAL   PRIMARY KEY,
    tenant_id    TEXT        NOT NULL,
    app_id       TEXT        NOT NULL,
    scope        TEXT        NOT NULL CHECK (scope IN ('platform', 'tenant', 'user')),
    user_id      TEXT        NOT NULL DEFAULT '',
    revision     BIGINT      NOT NULL,
    changed_keys TEXT[]      NOT NULL DEFAULT '{}',
    before       JSONB       NOT NULL DEFAULT '{}',
    after        JSONB       NOT NULL DEFAULT '{}',
    actor_id     TEXT        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

COMMENT ON TABLE platform_app_config_history IS '应用配置变更历史（回滚用；append-only）';
COMMENT ON COLUMN platform_app_config_history.before IS '本次涉及键的**旧值**（缺键 = 当时没有覆盖）';
COMMENT ON COLUMN platform_app_config_history.after IS '本次写入的**新值**（null 值 = 删除覆盖）';

CREATE INDEX IF NOT EXISTS platform_app_config_history_app_idx
    ON platform_app_config_history (tenant_id, app_id, id DESC);

ALTER TABLE platform_app_config_history ENABLE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS platform_app_config_history_isolation ON platform_app_config_history;
CREATE POLICY platform_app_config_history_isolation ON platform_app_config_history
    USING (tenant_id = current_setting('app.tenant_id', true))
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true));

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT ON platform_app_config_history TO base_platform_app';
        EXECUTE 'GRANT USAGE, SELECT ON SEQUENCE platform_app_config_history_id_seq TO base_platform_app';
    END IF;
END
$$;
