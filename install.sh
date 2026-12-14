#!/usr/bin/env bash
# LangFixer 零前置引导：新机器一条命令装好、配好、自证可用
#
#   curl -fsSL https://atomgit.com/futuremeng/LangFixer/raw/branch/main/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/narrativeos/LangFixer/main/install.sh | bash
#   curl -fsSL https://gitea.jiulu.ltd/narrativeos/LangFixer/raw/branch/main/install.sh | bash
#
# 做什么：
#   1. 选镜像面 clone（国内 atomgit 优先，失败回退 github；gitea 是事实源侧，
#      匿名 HTTP 只读关闭，故镜像列表不含它——需要时走 ssh 面）→ ${LANGFIXER_DIR:-~/LangFixer}
#   2. 缺 Rust 工具链就装 rustup（minimal + stable；已装则跳过）
#   3. ./setup.sh local（默认本机形态；LANGFIXER_SERVER=1 时走 ./setup.sh server，
#      目标机等 LF_SSH / LF_URL 等环境变量照常透传，见 scripts/deploy-common.sh）
#   4. langfixer 命令进 PATH（~/.local/bin 软链 + rc 文件追加，幂等）
#   5. langfixer doctor 自检收尾（红不阻断安装，按建议把需要的层起绿即可）
#
# 幂等：目标目录已有安装则不重复 clone——报告版本、补 PATH、跳到自检。
# 不改任何端点默认值：配置以仓内 langfixer-settings.json 现有约定为准
# （部署定调：测试阶段直连内网 LLM 网关、生产等服务器就位——脚本不写死新端点）。
set -euo pipefail

LF_DIR="${LANGFIXER_DIR:-$HOME/LangFixer}"
LF_BIN_DIR="${LANGFIXER_BIN_DIR:-$HOME/.local/bin}"
MIRRORS=(
  "https://atomgit.com/futuremeng/LangFixer.git"   # 国内直连面（镜像）
  "https://github.com/narrativeos/LangFixer.git"   # 公网面（主源）
)

say() { printf '\n==> %s\n' "$*"; }
warn() { printf '  ! %s\n' "$*" >&2; }
die() { printf '\n  ✗ %s\n' "$*" >&2; exit 1; }

# ── 1. 仓库：已装则复用，否则按镜像顺序 clone ────────────────────────────
if [ -x "$LF_DIR/setup.sh" ] && [ -f "$LF_DIR/Cargo.toml" ]; then
  say "已安装：$LF_DIR"
  (cd "$LF_DIR" && printf '  版本: %s · HEAD %s\n' \
    "$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)"/\1/')" \
    "$(git log -1 --format='%h %s' 2>/dev/null | cut -c1-72 || echo '?')")
  say "日常更新在仓库里跑 ./update.sh local（本脚本不自动拉新）"
else
  command -v git >/dev/null 2>&1 || die "缺 git（macOS: xcode-select --install；Linux: 你的包管理器）"
  command -v curl >/dev/null 2>&1 || die "缺 curl"
  say "clone 到 $LF_DIR"
  mkdir -p "$(dirname "$LF_DIR")"
  cloned=0
  for url in "${MIRRORS[@]}"; do
    say "  试镜像：$url"
    if git clone --depth 50 "$url" "$LF_DIR"; then cloned=1; break; fi
    rm -rf "$LF_DIR"
    warn "  失败，换下一个镜像面"
  done
  [ "$cloned" = 1 ] || die "两个镜像面都 clone 不下来——检查网络，或手动 git clone 后重跑本脚本"
fi

cd "$LF_DIR"

# ── 2. Rust 工具链 ──────────────────────────────────────────────────────
if command -v cargo >/dev/null 2>&1; then
  say "cargo 已在位：$(cargo --version 2>/dev/null || echo '?')"
elif [ "${LANGFIXER_SKIP_RUSTUP:-0}" = 1 ]; then
  die "LANGFIXER_SKIP_RUSTUP=1 但 cargo 不在位——自己装好 Rust 再重跑"
else
  say "安装 Rust 工具链（rustup，minimal + stable；RUSTUP_DIST_SERVER 等镜像变量照常生效）"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
  # 本会话立即可用（rc 里的 source 行要到下个 shell 才生效）
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
  command -v cargo >/dev/null 2>&1 || die "rustup 装完仍找不到 cargo——重开 shell 再重跑本脚本"
fi

# ── 3. 安装形态：local（默认）/ server（LANGFIXER_SERVER=1） ─────────────
if [ "${LANGFIXER_SERVER:-0}" = 1 ]; then
  say "服务器形态：./setup.sh server（目标机与变量透传 LF_SSH / LF_URL / LF_DIR 等）"
  ./setup.sh server "$@"
else
  say "本机形态：./setup.sh local（网关后端 :4801 + 前端 :4805；无 node 时前端自动跳过）"
  ./setup.sh local
fi

# ── 4. langfixer 命令进 PATH（幂等） ────────────────────────────────────
say "langfixer 命令 → $LF_BIN_DIR"
mkdir -p "$LF_BIN_DIR"
ln -sf "$LF_DIR/langfixer" "$LF_BIN_DIR/langfixer"
case ":$PATH:" in
  *":$LF_BIN_DIR:"*) ;;
  *)
    export PATH="$LF_BIN_DIR:$PATH"
    rc="$HOME/.zshrc"
    case "${SHELL:-}" in */bash) rc="$HOME/.bashrc" ;; esac
    marker="# langfixer install.sh"
    if ! grep -q "$marker" "$rc" 2>/dev/null; then
      printf '\n%s（PATH 补 %s）\nexport PATH="%s:$PATH"\n' "$marker" "$(date +%F)" "$LF_BIN_DIR" >>"$rc"
      warn "$rc 追加了一行 PATH——重开终端或 source 它才能全局生效"
    fi ;;
esac

# ── 5. 自检收尾（红不阻断：把红步的建议当下一步菜单） ────────────────────
say "自检：langfixer doctor"
if langfixer doctor; then
  say "全绿。智能体接入：langfixer skill install all（或看 skills/langfixer/SKILL.md）"
else
  warn "doctor 有红步（上面已给建议）——常见下一步："
  warn "  · 纯离线起步：echo '{\"offline_mode\": true}' | langfixer config apply --stdin"
  warn "  · 起需要的层后重跑：langfixer doctor"
  warn "  · 智能体技能：langfixer skill install all"
fi
say "完成。$LF_DIR · langfixer 在 $LF_BIN_DIR"