-- 回滚：应用级认证策略（20261209000100_app_auth_policy）。

ALTER TABLE platform_iam_session DROP COLUMN IF EXISTS idp_id;

ALTER TABLE platform_app
    DROP COLUMN IF EXISTS require_mfa,
    DROP COLUMN IF EXISTS allowed_idp_ids,
    DROP COLUMN IF EXISTS require_sso;
