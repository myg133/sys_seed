# 发布快照

每次发布写一条 `vX.Y.Z.yaml`（与镜像 tag 一致）。它回答三个问题：
**发了什么、什么时候发的、出问题回滚到哪。**

## 格式

```yaml
version: v0.2.0
releasedAt: 2026-12-01T10:00:00Z
releasedBy: alice
# 代码分支（develop）上对应的 commit —— 用来定位“这个镜像里到底是什么代码”
commit: 0123456789abcdef0123456789abcdef01234567
environments:
  uat:
    tag: v0.2.0
    syncedAt: 2026-12-01T10:05:00Z
  production:
    tag: v0.2.0
    syncedAt: 2026-12-02T02:00:00Z
notes: |
  - 一句话说改了什么
  - 迁移是否包含数据变更（有则写清楚）
rollbackTo: v0.1.3
```

## 纪律

- `rollbackTo` 是**上一个稳定版本**，回滚时直接用 `scripts/rollback.sh <env> <rollbackTo>`。
- 只写实际发布过的环境；没发的环境**不写**（不要写「计划发布」）。
- 数据迁移不可逆时在 `notes` 里写明（`down` 不能恢复数据的那种）。
