-- 移除请假 / 沙箱两个业务模块的权限点（2026-12-10 用户裁定：暂不需要这两个模块）。
--
-- 模块代码与其 manifest 已删除；启动时的「权限点注册表 vs 数据库」对账是
-- fail-fast 的，所以数据库里的旧种子必须一起移除，否则进程起不来。
--
-- 模块的业务表（leave_request / sandbox_*）**保留**：数据不丢，恢复模块时直接用。
--
-- 不可逆（权限点与角色绑定删除后无法自动恢复）：
-- 如需恢复模块，从 git 历史取回模块目录与 manifest 后，权限点会被
-- manifest 对账重新登记（或手工执行原种子迁移）。

DELETE FROM platform_role_permission
WHERE permission_code LIKE 'leave:%' OR permission_code LIKE 'sandbox:%';

DELETE FROM platform_permission
WHERE code LIKE 'leave:%' OR code LIKE 'sandbox:%';
