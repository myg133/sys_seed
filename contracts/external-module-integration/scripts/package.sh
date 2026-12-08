#!/usr/bin/env bash
# 生成契约包（tar.gz + sha256）。发布时运行。
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(cat VERSION)"
NAME="external-module-v${VERSION}"
STAGE="dist/${NAME}"

rm -rf "$STAGE"
mkdir -p "$STAGE"

cp v1.md "$STAGE/CONTRACT.md"
cp onboarding.md distribution.md checklist.md CHANGELOG.md VERSION "$STAGE/"
cp -R schema openapi examples conformance prompts "$STAGE/"
mkdir -p "$STAGE/scripts"
cp scripts/check-examples.py "$STAGE/scripts/"

tar -C dist -czf "dist/${NAME}.tar.gz" "$NAME"
rm -rf "$STAGE"
( cd dist && sha256sum "${NAME}.tar.gz" > "${NAME}.tar.gz.sha256" )
echo "built dist/${NAME}.tar.gz"
cat "dist/${NAME}.tar.gz.sha256"
