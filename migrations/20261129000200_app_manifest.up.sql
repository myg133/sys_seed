-- 外部模块 manifest 的持久化（契约 §9.11）。
--
-- 平台级表：无 tenant_id、无 RLS；写入由平台管理 API 完成。
-- `content_hash` 对 (app_id) 唯一，保证同一内容不会重复入库。

CREATE TABLE IF NOT EXISTS platform_app_manifest (
    app_id       TEXT        NOT NULL,
    version      TEXT        NOT NULL,
    contract     TEXT        NOT NULL,
    content_hash TEXT        NOT NULL,
    manifest     JSONB       NOT NULL,
    status       TEXT        NOT NULL,
    issues       JSONB       NOT NULL DEFAULT '[]'::jsonb,
    published_at TIMESTAMPTZ,
    signature    TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (app_id, version)
);

CREATE UNIQUE INDEX IF NOT EXISTS platform_app_manifest_hash_idx
    ON platform_app_manifest (app_id, content_hash);

COMMENT ON TABLE platform_app_manifest IS '外部模块 manifest 版本（draft/active/deprecated/rejected）';
COMMENT ON COLUMN platform_app_manifest.content_hash IS '规范化 JSON 的 SHA-256；同一内容幂等';
