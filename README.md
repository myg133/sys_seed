# Deploy — 部署配置（`deploy` 分支）

本目录只放**部署配置**，不放业务代码、不做构建。集群状态必须能从这里重建。

## 与代码仓的分工（重要）

| 内容 | 放哪 | 为什么 |
|---|---|---|
| Helm chart（Deployment / Service / Ingress / 三个 hook Job） | **代码仓** `code/deploy/helm/base-platform` | chart 与代码同版本演进（新增环境变量、新 Job），跟着 `develop` 走 |
| 环境差异（镜像 tag、副本数、域名、资源） | **本目录** `environments/<env>.yaml` | 改生产 = 改一个 `image.tag` 并提交，不碰 chart |
| ArgoCD Application | 本目录 `argocd/applications/` | bootstrap 扫描入口 |
| 发布快照 | 本目录 `releases/` | 每次发布一条，可审计 |
| 运维脚本 | 本目录 `scripts/` | deploy / rollback / healthcheck |

**不把 chart 复制进本目录**：两份 chart 必然漂移（一处改了环境变量、一处没改），
而 ArgoCD 的 multi-source 可以在同一次同步里取「代码分支的 chart + 部署分支的 values」。

## 目录

```text
argocd/applications/   ArgoCD Application（每个环境一条，multi-source）
argocd/bootstrap/      bootstrap 的排除项与说明
environments/          Helm values 覆盖（uat / production）
releases/              发布快照（vX.Y.Z.yaml）
scripts/               deploy.sh / rollback.sh / healthcheck.sh
```

## ArgoCD multi-source 怎么取值

```text
source 1（chart）   repoURL=<仓库>  targetRevision=develop  path=code/deploy/helm/base-platform
                    helm.valueFiles: [$values/uat.yaml]
source 2（values）  repoURL=<仓库>  targetRevision=deploy   ref=values
```

`$values` 是 ArgoCD 的引用名 —— 第二个 source 只提供文件，不渲染。
两个分支各自取自己那份，升级代码与改生产互不阻塞。

## 首次接入（一次性）

1. 把 `argocd/applications/*.yaml` 里的 `<REPO_URL>` 替换成真实仓库地址；
2. 在集群里创建 namespace 与 Secret（**chart 不创建 Secret**）：

   ```bash
   kubectl create namespace base-platform
   kubectl -n base-platform create secret generic base-platform-secret \
     --from-literal=DATABASE_URL='postgres://base_app:...@postgres:5432/base?sslmode=disable' \
     --from-literal=MIGRATION_DATABASE_URL='postgres://base:...@postgres:5432/base?sslmode=disable' \
     --from-literal=APP_ROLE_PASSWORD='...'
   ```

   ⚠️ `DATABASE_URL` 必须是**普通角色**（超级用户会绕过 RLS）；`MIGRATION_DATABASE_URL`
   是超级用户，只给三个 hook Job 用。
3. `kubectl apply -f argocd/applications/`（或让 bootstrap 扫到）；
4. 首次同步会自动跑：app-role Job → migrate Job（**含模块迁移**）→ policies Job → 滚 app。

## 发布与回滚

```bash
# 发布：改 environments/<env>.yaml 的 image.tag → 提交 → 推 → 等 ArgoCD 同步
./scripts/deploy.sh uat v0.2.0

# 回滚：把 tag 改回旧版本并提交（不是 kubectl rollout undo）
./scripts/rollback.sh uat v0.1.0
```

纪律：

- **改生产 = 改 environments 里的镜像 tag + commit + push**，不手动 `kubectl apply`。
- 每次发布写 `releases/vX.Y.Z.yaml`（`deploy.sh` 会提示）。
- 回滚也是提交，不是 `rollout undo` —— 否则集群状态与仓库不一致，下次同步又滚回来。
