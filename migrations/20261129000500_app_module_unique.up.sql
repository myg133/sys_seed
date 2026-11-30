-- 同一租户内，一个接入标识只能被一条工作台记录声明。
--
-- 否则工作台里会出现两条记录指向同一个外部模块：导航重复、配置入口重复。
-- 跨租户允许重复（同一个外部应用在多个租户各有一条工作台记录，这是设计意图）。
--
-- 部分索引：`module_id IS NULL` 的纯工作台应用不参与唯一性。

CREATE UNIQUE INDEX IF NOT EXISTS platform_app_module_uniq
    ON platform_app (tenant_id, module_id) WHERE module_id IS NOT NULL;

COMMENT ON INDEX platform_app_module_uniq IS
    '同一租户内 module_id 唯一；跨租户允许重复（一个外部应用在每个租户各一条）';
