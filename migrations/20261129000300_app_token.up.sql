-- 外部模块的**服务令牌**（契约 §4 / OpenAPI `serviceToken`）。
--
-- 模块 → 平台方向的鉴权凭据。平台只存 **SHA-256 摘要**，不存明文也不存密文：
-- 这类凭据只需要「比对」，不需要「还原」—— 存摘要意味着库泄露也拿不到可用令牌。
--
-- （需要还原 secret 的是**平台 → 模块**方向的 HMAC 密钥，那是另一张表的事。）

CREATE TABLE IF NOT EXISTS platform_app_token (
    app_id     TEXT        NOT NULL,
    token_id   TEXT        NOT NULL,
    digest     TEXT        NOT NULL,
    label      TEXT,
    status     TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at TIMESTAMPTZ,
    PRIMARY KEY (app_id, token_id)
);

-- 鉴权按完整令牌（含 token_id）反查，摘要必须全局唯一。
CREATE UNIQUE INDEX IF NOT EXISTS platform_app_token_digest_idx
    ON platform_app_token (digest);

CREATE INDEX IF NOT EXISTS platform_app_token_status_idx
    ON platform_app_token (app_id, status);

COMMENT ON TABLE platform_app_token IS '外部模块服务令牌（active/revoked）；只存摘要，明文仅签发时返回一次';
COMMENT ON COLUMN platform_app_token.digest IS 'sha256(base64url(secret)) 的十六进制；用于常数时间比对';
COMMENT ON COLUMN platform_app_token.token_id IS '令牌标识（kid）；出现在令牌串里，也用于轮换与吊销';
