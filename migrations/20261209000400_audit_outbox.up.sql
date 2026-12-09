-- 审计 outbox（TD-092）：业务写入成功但审计写失败时，把事件入队补写。
--
-- 语义边界（D157 只约束认证路径）：
--   - 登录 / SSO / 会话签发：审计失败 → **拒绝操作**（fail closed，不变）；
--   - 业务写入（请假单等）：数据已生效 → 审计事件入队，后台补写（最终一致）。
--     接口返回成功（数据确实已写入），而不是 500 让客户端重试。
--
-- 可逆：配套 20261209000400_audit_outbox.down.sql。

CREATE TABLE IF NOT EXISTS platform_audit_outbox (
    id              BIGSERIAL   PRIMARY KEY,
    tenant_id       TEXT        NOT NULL,
    actor_id        TEXT,
    action          TEXT        NOT NULL,
    object_type     TEXT        NOT NULL,
    object_id       TEXT,
    before          JSONB,
    after           JSONB,
    ip              TEXT,
    user_agent      TEXT,
    attempts        INTEGER     NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at    TIMESTAMPTZ,
    last_error      TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

COMMENT ON TABLE platform_audit_outbox IS '审计补写队列（业务写入已生效但审计失败时入队；D157 只约束认证路径）';

CREATE INDEX IF NOT EXISTS platform_audit_outbox_pending_idx
    ON platform_audit_outbox (next_attempt_at)
    WHERE delivered_at IS NULL;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_audit_outbox TO base_platform_app';
        EXECUTE 'GRANT USAGE, SELECT ON SEQUENCE platform_audit_outbox_id_seq TO base_platform_app';
    END IF;
END
$$;
