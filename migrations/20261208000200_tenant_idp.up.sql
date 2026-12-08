-- 租户级多 IdP（ADR-0002 D3）：`platform_tenant_idp`。
--
-- # 为什么不是 12 个扁平配置键
--
-- 旧的 `sso.*` 键只能表达「一个 OIDC + 一个 LDAP」，无法：
--   - 同一租户配多个 IdP（不同业务单元各自的企业 IdP）；
--   - 按邮箱域名路由（`domains`）；
--   - 容纳 OAuth2 / SAML（协议特定字段差异大）。
--
-- # 兼容
--
-- 迁移会把现有 `sso.*` 配置回填成一条 OIDC / 一条 LDAP 记录（**仅当 enabled=true**）；
-- 旧的配置键在阶段 1 内继续可读（登录流程改造前仍走旧路径）。
--
-- 可逆：配套 20261208000200_tenant_idp.down.sql。

CREATE TABLE IF NOT EXISTS platform_tenant_idp (
    tenant_id  TEXT NOT NULL,
    id         TEXT NOT NULL,
    protocol   TEXT NOT NULL
        CHECK (protocol IN ('oidc', 'oauth2', 'saml', 'ldap')),
    name       TEXT NOT NULL,
    enabled    BOOLEAN NOT NULL DEFAULT true,
    -- 协议特定字段（issuer / clientId / url / baseDn ...）。
    config     JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- 按邮箱域名路由（如 ["acme.com"]）。
    domains    TEXT[] NOT NULL DEFAULT '{}',
    priority   INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id)
);

COMMENT ON TABLE platform_tenant_idp IS '租户级 IdP（多协议多实例；ADR-0002 D3）';

ALTER TABLE platform_tenant_idp ENABLE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS platform_tenant_idp_tenant_isolation ON platform_tenant_idp;
CREATE POLICY platform_tenant_idp_tenant_isolation ON platform_tenant_idp
    USING (tenant_id = current_setting('app.tenant_id', true))
    WITH CHECK (tenant_id = current_setting('app.tenant_id', true));

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'base_platform_app') THEN
        EXECUTE 'GRANT SELECT, INSERT, UPDATE, DELETE ON platform_tenant_idp TO base_platform_app';
    END IF;
END
$$;

-- 回填 OIDC（仅 enabled=true 的租户）。
INSERT INTO platform_tenant_idp (tenant_id, id, protocol, name, enabled, config)
SELECT c.tenant_id, 'oidc', 'oidc', 'OIDC', true,
       jsonb_build_object(
           'issuer', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.oidc.issuer'), ''),
           'clientId', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.oidc.clientId'), ''),
           'scopes', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.oidc.scopes'), ''),
           'redirectUri', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.oidc.redirectUri'), '')
       )
FROM (SELECT DISTINCT tenant_id FROM platform_tenant_config WHERE key LIKE 'sso.%') c
WHERE (SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.oidc.enabled') = 'true'
ON CONFLICT (tenant_id, id) DO NOTHING;

-- 回填 LDAP（仅 enabled=true 的租户）。
INSERT INTO platform_tenant_idp (tenant_id, id, protocol, name, enabled, config)
SELECT c.tenant_id, 'ldap', 'ldap', 'LDAP / AD', true,
       jsonb_build_object(
           'url', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.ldap.url'), ''),
           'baseDn', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.ldap.baseDn'), ''),
           'userSearchFilter', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.ldap.userSearchFilter'), ''),
           'mailAttribute', COALESCE((SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.ldap.mailAttribute'), '')
       )
FROM (SELECT DISTINCT tenant_id FROM platform_tenant_config WHERE key LIKE 'sso.%') c
WHERE (SELECT value #>> '{}' FROM platform_tenant_config WHERE tenant_id = c.tenant_id AND key = 'sso.ldap.enabled') = 'true'
ON CONFLICT (tenant_id, id) DO NOTHING;

-- 权限点：租户管理员管理本租户的 IdP（与 crates/platform-iam/manifest.json 对账）。
INSERT INTO platform_permission (code, name, kind, source)
VALUES ('iam:sso:read',  '查看单点登录配置', 'menu',   'crates/platform-iam/manifest.json'),
       ('iam:sso:write', '编辑单点登录配置', 'button', 'crates/platform-iam/manifest.json')
ON CONFLICT (code) DO NOTHING;
