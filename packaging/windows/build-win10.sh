#!/usr/bin/env bash
set -euo pipefail

# Build standalone Windows 10/11 x64 portable package (Rust MCP server + Rune GUI).
# Requirements on macOS:
#   rustup target add x86_64-pc-windows-gnu
#   brew install mingw-w64

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version = ' "$ROOT/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
TARGET="x86_64-pc-windows-gnu"
STAGE="$ROOT/build/win10-stage/factorio-mcp-${VERSION}-win10-x64"
OUT_ZIP="$ROOT/dist/factorio-mcp-${VERSION}-win10-x64.zip"

export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="x86_64-w64-mingw32-gcc"

echo "==> Building Rust release binaries for ${TARGET}..."
cargo build --manifest-path "$ROOT/Cargo.toml" --release --workspace --target "$TARGET"

BIN_CLI="$ROOT/target/${TARGET}/release/factorio-mcp.exe"
BIN_GUI="$ROOT/target/${TARGET}/release/factorio-mcp-gui.exe"

echo "==> Checking Windows DLL imports (must be pure built-in Windows DLLs)..."
for bin in "$BIN_CLI" "$BIN_GUI"; do
  echo "--- $(basename "$bin") ---"
  x86_64-w64-mingw32-objdump -p "$bin" | grep "DLL Name:"
done

rm -rf "$STAGE"
mkdir -p "$STAGE" "$ROOT/dist"
cp "$BIN_CLI" "$STAGE/factorio-mcp.exe"
cp "$BIN_GUI" "$STAGE/factorio-mcp-gui.exe"

cat > "$STAGE/README-Windows.txt" <<'EOF'
Factorio MCP (Rust + Rune GUI) - Windows 10/11 x64 便携版
========================================================

解压到任意目录即可运行，无需安装 Python、Node.js 或任何游戏内 Mod。

包含文件：
1. factorio-mcp-gui.exe  —— 图形界面（推荐双击启动）
   - 内置 5 步交互式新手引导（自动探测并一键写入 Factorio config.ini）
   - 严格零作弊公平模式：遵守战争迷雾，禁止直接放蓝图/改图/瞬建/注入物品/任意 Lua
   - RCON 连接体检、Helmod 模组检测与排错提示
   - 一键生成并自动写入 Claude Desktop / Cursor / Claude Code 配置
   - 47 个零作弊 MCP 工具交互式调试器与工厂健康体检
   - 离线蓝图解码、ASCII 布局预览、旋转镜像、物流缺料对比与本地蓝图库浏览
   - 内置 Streamable HTTP MCP 服务器与实时调用日志

2. factorio-mcp.exe      —— 轻量级无头 MCP 服务端（供 AI 客户端 stdio 调用）
   - 启动耗时 < 5ms，零窗口闪烁，零 GPU 依赖
   - 自动读取 GUI 保存的配置，也支持环境变量与命令行参数：
     FACTORIO_RCON_HOST / FACTORIO_RCON_PORT / FACTORIO_RCON_PASSWORD
     FACTORIO_MCP_READ_ONLY=true（纯只读模式：连 Helmod 产线也禁止写入）
     FACTORIO_MCP_LIBRARY（本地蓝图库目录）
   - 快速命令行测试：
     factorio-mcp.exe --host 127.0.0.1 --port 27015 --password 你的密码 --test-rcon

新手快速上手：
1. 双击运行 factorio-mcp-gui.exe，按「新手引导」第 1~5 步操作即可。
2. 注意：本地游玩 Factorio 时需通过主菜单「多人游戏 -> 主持保存的游戏」开档，
   普通单人模式不会开放 RCON 端口。
EOF

rm -f "$OUT_ZIP"
(cd "$ROOT/build/win10-stage" && zip -q -r "$OUT_ZIP" "factorio-mcp-${VERSION}-win10-x64")
ls -lh "$OUT_ZIP"
echo "==> Done: $OUT_ZIP"
