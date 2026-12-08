-- 平台 → 模块的事件投递队列（契约 §9.10 / §10，仅在 outbox 模式下使用）。
--
-- 事件先入队、由后台 worker 投递：进程崩溃不丢事件，失败按指数退避重试，
-- 超过 10 次进死信（`last_error` 保留原因，人工可重放）。
--
-- 这是**平台级**表（worker 要跨租户投递），不加 RLS。
--
-- 可逆：配套 20261209000300_app_event_outbox.down.sql。

CREATE TABLE IF NOT EXISTS platform_app_event_outbox (
    id              BIGSERIAL   PRIMARY KEY,
    app_id          TEXT        NOT NULL,
    event_id        TEXT        NOT NULL,
    payload         JSONB       NOT NULL,
    attempts        INTEGER     NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at    TIMESTAMPTZ,
    last_error      TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

COMMENT ON TABLE platform_app_event_outbox IS '平台 → 模块的事件投递队列（outbox 模式；无 RLS，worker 跨租户）';
COMMENT ON COLUMN platform_app_event_outbox.next_attempt_at IS '下次尝试时间（指数退避）';

CREATE INDEX IF NOT EXISTS platform_app_event_outbox_pending_idx
    ON platform_app_event_outbox (next_attempt_at)
    WHERE delivered_at IS NULL;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_app_event_outbox TO base_platform_app';
        EXECUTE 'GRANT USAGE, SELECT ON SEQUENCE platform_app_event_outbox_id_seq TO base_platform_app';
    END IF;
END
$$;
