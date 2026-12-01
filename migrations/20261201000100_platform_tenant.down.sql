-- 回退：平台租户主表 + platform 租户的初始化数据（REQ-023）。
--
-- ⚠️ 只删除**本迁移创建**的行；其它租户的租户表行由回填产生，随表一起消失
-- （它们本来就是从 platform_iam_user 推导出来的，没有丢失）。
DELETE FROM platform_user_role WHERE tenant_id = 'platform-ops' AND user_id = 'admin-platform-ops';
DELETE FROM platform_iam_user  WHERE tenant_id = 'platform-ops' AND id = 'admin-platform-ops';
DELETE FROM platform_role
 WHERE tenant_id = 'platform-ops' AND id IN ('builtin-platform-admin', 'builtin-platform-user');
DELETE FROM platform_permission_epoch WHERE tenant_id = 'platform-ops';
DELETE FROM platform_permission
 WHERE code IN ('platform:tenant:read', 'platform:tenant:write');
DELETE FROM platform_tenant WHERE tenant_id = 'platform-ops';

DROP TABLE IF EXISTS platform_tenant;

