-- 工作台应用 ↔ 外部模块接入标识（`external-module-integration v1`）。
--
-- 工作台应用是**租户级**的（每个租户各一条），外部模块的 manifest 是**平台级全局**的。
-- 这一列只是记住「这条工作台记录对应哪个接入标识」，不改变两边的生命周期：
-- manifest 仍然只有一份，工作台记录仍然按租户隔离。
--
-- 空值 = 纯工作台应用（不接外部模块）。

ALTER TABLE platform_app ADD COLUMN IF NOT EXISTS module_id TEXT;

CREATE INDEX IF NOT EXISTS platform_app_module_idx
    ON platform_app (module_id) WHERE module_id IS NOT NULL;

COMMENT ON COLUMN platform_app.module_id IS
    '外部模块接入标识（^[a-z][a-z0-9-]*$）；空 = 纯工作台应用，不接 external-module-integration';
