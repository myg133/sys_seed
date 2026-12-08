-- 应用级认证策略（ADR-0002 D6 阶段 3）。
--
-- 三项策略默认都是「不限制」—— 现有应用的行为完全不变。
--
--   require_sso      : 只允许 SSO 会话（auth_provider != 'local'）
--   allowed_idp_ids  : 只允许来自指定 IdP 的会话（空数组 = 不限制）
--   require_mfa      : 要求用户已启用 MFA
--
-- 会话侧补 `idp_id`：登录时记下用的是哪个 IdP（OIDC / OAuth2 / LDAP；
-- 本地登录为空），`allowed_idp_ids` 的判定需要它。
--
-- 可逆：配套 20261209000100_app_auth_policy.down.sql。

ALTER TABLE platform_app
    ADD COLUMN IF NOT EXISTS require_sso BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS allowed_idp_ids TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN IF NOT EXISTS require_mfa BOOLEAN NOT NULL DEFAULT false;

COMMENT ON COLUMN platform_app.require_sso IS '只允许 SSO 会话（auth_provider != local）';
COMMENT ON COLUMN platform_app.allowed_idp_ids IS '允许的 IdP id 列表；空数组 = 不限制';
COMMENT ON COLUMN platform_app.require_mfa IS '要求用户已启用 MFA';

ALTER TABLE platform_iam_session
    ADD COLUMN IF NOT EXISTS idp_id TEXT;

COMMENT ON COLUMN platform_iam_session.idp_id IS '本次登录使用的 IdP（local 为空）';
