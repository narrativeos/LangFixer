#!/usr/bin/env bash
# LangFixer 本地开发：并行启动 API 服务（:4801）与 Vite 前端（:4805）
set -uo pipefail
cd "$(dirname "$0")/.."

# 本机 dev 凭据：setup.sh local 生成的密钥落在 .dev/gateway.env，不 source 的话
# 服务端的 admin 密钥与文件不一致，?token= 登录会 401（deploy-common.sh 同口径）
if [ -f .dev/gateway.env ]; then
  set -a
  . .dev/gateway.env
  set +a
fi

trap 'kill 0' EXIT

echo "==> 启动 api-server (http://localhost:4801)"
cargo run -p api-server --bin api-server &

echo "==> 启动 web-ui (http://localhost:4805)"
cd web-ui
[ -d node_modules ] || npm install --no-audit --no-fund
npm run dev
