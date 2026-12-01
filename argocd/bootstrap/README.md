# bootstrap

ArgoCD 的 bootstrap 只扫描 `../applications/`。本目录用于放**不应被扫描**的文件：

- `app-of-apps` 下的禁用模板（`*.disabled.yaml` 不会被 kubectl apply）；
- 集群专属的值（`bootstrap.local.yaml`，进 `.gitignore`）。

`.gitignore` 已忽略 `*.local.yaml` / `.local/`。
