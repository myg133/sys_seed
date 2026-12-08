# 契约测试（conformance）

对任意外部模块的**黑盒**验收。示例模块自带一套可运行的用例。

## 跑示例

```bash
./conformance/run.sh
```

它执行 `examples/go-hello-module` 的 Go 测试，覆盖：

| # | 用例 | 期望 |
|---|---|---|
| 1 | `/healthz` | 200 |
| 2 | `/readyz`（manifest 已加载） | 200 |
| 3 | `/internal/manifest` | 200 + 合法 JSON |
| 4 | 合法事件 | 202，应用一次 |
| 5 | 同一 `eventId` 重放（新 nonce） | 202，不重复应用 |
| 6 | 篡改 body | 401 |
| 7 | 时间戳超出 ±300s | 401 |
| 8 | 未知 `kid` | 401 |
| 9 | 缺少上下文头 | 401 |
| 10 | 未知事件类型 | 202（忽略） |
| 11 | 配置写入后读取（示例模块的配置客户端） | 新值 |
| 12 | 非 `userEditable` 的 key 写 user scope | 拒绝 |

## 对真实模块跑

把 `examples/go-hello-module` 的测试作为模板，替换：

- `HELLO_ADDR` / `baseURL`：模块地址
- `HELLO_KEYS`：平台下发的 `kid:secret`
- `/internal/events` 的路径（如果模块实现不同）

测试只依赖标准库，不要求模块用 Go。

## 不在本套件里

- 平台侧的反代、权限、限流（由平台自己的测试覆盖）
- 审计入链的哈希校验（需要平台数据库）
- UI 渲染（由前端测试覆盖）
