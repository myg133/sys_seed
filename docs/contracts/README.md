# 契约快照

> **唯一入口：`BA/contracts/INDEX.md`。**
> 本目录是按 `feature-meta/manifest.json` 的 pin 从 BA 正本生成的**只读快照**，不是第二套正本。
> 未 ratified 的契约（如 `external-module-integration`，draft）**不进入快照**，按下面命令从 BA 读。

## 正本在哪

契约由 BA 侧维护，**正本只有一份**：BA 分支（`demand`）上的
`contracts/<name>/<version>.md`。

在 workspace 里，`BA/` 目录就是这个分支的 worktree，正本路径是
`BA/contracts/<name>/<version>.md`。

只拿到代码仓库（没有 BA worktree）的人，用 git 直接读正本：

```bash
git fetch origin demand            # 本地还没有 demand 分支时先拉一次
git show demand:contracts/api-conventions/v3.md
git show demand:contracts/extension-points/v2.md
git show demand:contracts/external-module-integration/v1.md   # draft
```

`external-module-integration` 的 schema / OpenAPI / examples 也在 BA 的同一目录下：

```bash
git ls-tree -r --name-only demand contracts/external-module-integration
```

## 这里的快照是什么

`docs/contracts/<name>/<version>.md` 是**随版本发布的快照**，内容与正本逐字节相同，
只为「只 clone 了代码仓库」的人留一个可直接打开的入口。

## 谁说了算，怎么防漂移

| 项 | 约定 |
|---|---|
| 正本 | BA 分支 `demand` 的 `contracts/` |
| 快照 | 本目录，由 `scripts/sync-contracts.sh --sync` 从正本生成 |
| 一致性 | `scripts/sync-contracts.sh` 校验，CI 强制执行 |

**不要手改本目录下的文件** —— 下次同步会被覆盖，而且 CI 会因快照与正本不一致而失败。
改了契约请改 BA 分支上的正本，然后运行：

```bash
scripts/sync-contracts.sh --sync
```

契约清单来自 `feature-meta/manifest.json` 里 pin 的版本（当前：`api-conventions v3`、
`extension-points v2`），pin 升级时同样用上面的命令补齐对应版本的快照。

目录里保留的旧版本（`api-conventions/v1`、`v2` 等）只是历史存档，**不要当作当前约定**；
以 `INDEX.md` 的 `CURRENT` 指针和 manifest pin 为准。

## 本仓库的落地口径（不改契约）

契约正本已 ratified，本节只登记**本仓库怎么用它** —— 写在这里是为了让
「引用 `api-conventions` 的地方」有一处能查到的口径，避免各处各说一套。

### `detail` 的语言：`detail` 英文，面向用户的中文由前端 i18n 渲染

契约 `api-conventions v1` **C6** 的口径在本仓库落成两条硬规则：

| 通道 | 语言 | 给谁看 | 规则 |
|---|---|---|---|
| 响应体 `detail` | **英文（ASCII）** | 开发者 / 前端 / 监控系统 | 后端**不得**拼中文句子；后端只保证 `code` 稳定、`detail` 是英文 |
| 面向用户的文案 | **中文** | 最终用户 | 由前端按 `code` 做 i18n 渲染（`@base/i18n`），后端不参与 |

落地位置：

| 位置 | 记的是什么 |
|---|---|
| `AGENTS.md` 规则 6 | 「错误响应只返回错误码 + 参数，不拼面向用户的中文句子（文案由前端 `@base/i18n` 渲染）」 |
| `docs/architecture.md` §4 | 后端分层里对 C6 的一句说明 |
| `deploy/RUNBOOK.md` §5.1 | 探针错误码的 `detail` 英文样例 + 语言边界表 |

> 写模块 / 写接口时按上表走：后端返回 `code` + 英文 `detail`，
> 中文文案是前端的活。**不要**在后端拼中文句子 —— 那会让前端无法做 i18n。

