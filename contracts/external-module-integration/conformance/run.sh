#!/usr/bin/env bash
# 跑示例模块的契约测试。对真实模块时，替换 CD 目标或复用测试文件。
set -euo pipefail
cd "$(dirname "$0")/../examples/go-hello-module"
go test ./... -count=1
