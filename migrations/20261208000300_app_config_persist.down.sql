-- 回滚：应用配置持久化（20261208000300_app_config_persist）。
--
-- ⚠️ 回滚会**丢弃所有已持久化的应用配置**：平台重启后配置回到 descriptor
-- 默认值，已接入的应用会看到自己的覆盖消失。执行前请先导出（契约 §9.9）。

DROP TABLE IF EXISTS platform_app_config;
