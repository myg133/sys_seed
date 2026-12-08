DROP TABLE IF EXISTS platform_tenant_idp;
DELETE FROM platform_permission WHERE code IN ('iam:sso:read', 'iam:sso:write');
