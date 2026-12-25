<div align="center">

# factorio-mcp

**面向 Factorio 2.x 的严格零作弊 Rust MCP 服务器与 Rune GPU 桌面工作台**

[![Release](https://img.shields.io/github/v/release/nicognaW/factorio-mcp?style=flat-square&color=e58e26)](https://github.com/nicognaW/factorio-mcp/releases)
[![Factorio](https://img.shields.io/badge/Factorio-2.x%20%2F%20%E5%A4%AA%E7%A9%BA%E6%97%B6%E4%BB%A3-2b6cb0?style=flat-square)](https://factorio.com/)
[![Built with](https://img.shields.io/badge/Built%20with-Rust%20%2B%20Rune-b7410e?style=flat-square)](https://github.com/anomalyco/rune)
[![Zero Cheat](https://img.shields.io/badge/%E5%85%AC%E5%B9%B3%E6%A8%A1%E5%BC%8F-%E4%B8%A5%E6%A0%BC%E9%9B%B6%E4%BD%9C%E5%BC%8A-27ae60?style=flat-square)](#严格零作弊设计)
[![License: MIT](https://img.shields.io/badge/License-MIT-555555?style=flat-square)](LICENSE)

[English](README.md) · **简体中文**

[核心特性](#核心特性) · [界面预览](#桌面工作台与直播演出看板) · [快速上手](#快速上手) · [工具清单 (104)](#工具清单共-104-个公平模式工具) · [技术架构](#技术架构) · [开发与测试](#开发与测试)

<br />

<img src="docs/screenshots/stream-stage.png" alt="Factorio MCP 直播演出看板与 2D 蓝图工程图" width="920" />

</div>

---

## 核心特性

- **严格零作弊与公平游玩** — 所有地图查询强制遵守战争迷雾、锁定己方势力，永久移除改图、瞬建、拆建、塞物品、改科研及任意 Lua 执行等一切作弊或疑似作弊能力。
- **蓝图由 AI 输出字符串、玩家亲自粘贴** — AI 负责离线设计、旋转镜像、内存原型校验与物流库存缺料对比，最终吐出标准 `0...` 蓝图交换字符串，由你在游戏内按 `Ctrl+V` 自行粘贴建造。
- **无需安装任何辅助 Mod** — 通过 Factorio 内置 RCON 以无状态只读 `/sc` 指令直连游戏（并原生联动 Helmod 产线计算器），无需往游戏 `mods/` 目录放任何桥接模组。
- **独立 AI 工程师分身与多任务并行（纯观战模式）** — 无需任何 Mod、无需像素识别或键鼠脚本！在同一世界召唤青蓝色真实 `character` 实体（头顶微 HUD 状态图标与简短计划 + 常驻青色 A* 寻路路径），支持 `wait=false` 非阻塞边走边手搓边规划、一帧全局决策简报（`factory_snapshot`）、几何选址（`find_build_site`）、递归原料与科技树规划（`craft_plan`），搭配 45× 联机安全 Lua 缓存（~16ms/次）与 MCP 并发调度，全程零瞬移、零刷物。
- **背包直出建造（`place_from_inventory`）** — 单次函数调用即可从玩家真实背包逐个取出并放置 1–64 个建筑，严格扣减真实物品、遵守 `build_distance` 手部建造距离、手动碰撞与已解锁配方（附带 `-1` 飘字、建造音效与绿色准星）。
- **公平模式 Code Mode（`code_mode`）** — 内置纯 Rust 沙盒脚本引擎（Rhai，零外部运行库），AI 可在**一次调用**中用 SDK 脚本完成侦察、坐标循环计算、实时舞台播报（`say(...)`）、蓝图设计与 `place_batch(...)` 建造，彻底告别来回多轮等待且绝无作弊逃逸口子。
- **原生 Rust + Rune 桌面工作台** — 内置 5 步新手引导、Factorio `config.ini` 自动探测与一键写入（自动备份）、Claude Desktop / Cursor 一键合并配置、49 工具交互式调试台与内置 Streamable HTTP 服务。
- **同源 Rune GPU 直播叠层看板与内置 OBS 浏览器源（`--obs-port` / `--transparent`）** — 桌面端与 Web/OBS 共用同一套 Rust Rune UI 与 `rune-fx` WGSL GPU 着色器（编译至 WASM WebGPU，自动回退 WebGL2）：翡翠雷达脉冲、电网电弧边框、三色任务极光、进度条全息扫光、5 泳道 AI 协同执行时间轴（`FX_SWIM_GLOW`）、五维战力雷达、实时发电/运转双曲线、核心产耗双柱与延迟心电脉冲。**推荐开播或边玩边看时直接使用「直播叠层模式」**（`http://127.0.0.1:<port>/obs` 默认即开启，桌面端可启动 `factorio-mcp-gui --transparent --always-on-top`）：真 `alpha=0` 透底悬浮翼布局，中间 80%+ 游戏画面完全通透零遮挡；另支持 `?layout=dock` 底部一体化极简条与 `?bg=solid&layout=stage` 全屏导播大屏。
- **深度联动 Helmod 产线计算器** — 支持列出、展开、自动补全上游配方链、批量配置机器/插件/信标与导入导出；开启 `--read-only` 后连 Helmod 写入也会一并禁止。

---

## 严格零作弊设计

`factorio-mcp` 让 AI 像一位坐在你身边的资深工厂规划师一样协作——只看你已经看到的地图，只给方案与蓝图串，绝不替你作弊改图。

| 允许的能力（公平协作） | 永久移除的能力（彻底禁用） |
| :--- | :--- |
| 仅读取已探索区块（`is_chunk_charted`）与雷达/玩家实时视野内敌军（`is_chunk_visible`） | 破除战争迷雾偷图、扫描未探索矿脉、窥探敌对势力数据 |
| 读取己方工厂设备、产量、电网、铁路、物流、电路信号、告警与全图体检 | 直接放置蓝图、免费复活虚影、批量拆除或升级实体 |
| 离线设计、旋转镜像、内存校验原型并输出标准 `0...` 蓝图交换字符串 | 直接往玩家光标或背包塞入蓝图与物品 |
| 对比蓝图物料与物流网络库存缺口、捕获已探索区域布局 | 修改科技研究队列、向游戏公屏注入聊天消息 |
| 操作 Helmod 产线计算表（纯计算器，可在 `--read-only` 中完全关闭） | 任意 `run_lua`、`call_remote_interface` 及读取 `level` 剧本内部状态 |
| 仅用于直播观赏的 `LuaRendering` 纯视觉扫描高亮框 | 任何影响游戏玩法或数值的世界写入操作 |

> [!NOTE]
> 在 Factorio 中，只要通过 RCON 执行任何 `/sc` 命令（即便开启 `--read-only`），游戏本身就会禁用该存档的 Steam 成就。如果你希望 **100% 保留 Steam 成就**，请使用 `--offline`（或 `FACTORIO_MCP_OFFLINE=1`）离线模式——硬保证 **0 RCON / 0 `/sc`**，仅运行离线蓝图、2D CAD、本地蓝图库与本地 `zh-CN` 词典查询（`lookup_locale`）。

---

## 桌面工作台与直播演出看板

`factorio-mcp-gui` 基于 [Rune](https://github.com/anomalyco/rune) 原生 GPU 渲染，无 Electron 内存开销，Windows 10/11 解压即用、零外部 DLL 依赖；同一套 Rune 看板与 WGSL 着色器还会直接编译为 WebAssembly（WebGPU / WebGL2），内置到 `factorio-mcp --obs-port` 的 OBS 浏览器源中。

> [!TIP]
> **如果你正在开直播，或者边玩边看 AI 打工厂，强烈建议使用「直播叠层模式」**：
> - **OBS 浏览器源**：直接添加 `http://127.0.0.1:<port>/obs`（1920×1080，默认即启用 `?layout=overlay&bg=transparent`）。若在 Linux / NixOS OBS 内嵌 CEF 环境下无 WebGPU/WebGL2 适配器，`/obs` 会自动探测并无缝回退至内置**零 WebGL Canvas 2D 过程式着色器引擎**（分叉闪电电弧、三色旋转霓虹极光、全息扫光、雷达脉冲环；也可直接在 `/obs/widget?mode=ticker&shader=2d` 启用）。
> - **桌面边玩边看 / 原生 GPU 窗口采集**：运行 `factorio-mcp-gui --transparent --always-on-top`（或通过 `--transparent --layout dock --size 1260x396` / `--layout overlay` 在 OBS 中用 PipeWire/窗口采集直出原生 Vulkan/OpenGL `rune-fx` WGSL 真 GPU 着色器）。
> - **为什么推荐叠层模式**：它通过真 `alpha=0` 透明画布留出 **80%+ 中央游戏画面完全无遮挡**，精准避开原版左上表面栏与右上小地图，同时在顶部、右侧小地图下方与底部空档展示电弧电网核心、三色极光主线任务、五维战力雷达、双曲线趋势、产耗心电脉冲与 5 泳道 AI 协同执行时间轴。若需副屏全览或暖场画面，可切换至 `?bg=solid&layout=stage`；若只需单条底部栏，可使用 `?layout=dock`。

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/stream-obs-map.png" alt="OBS 精简挂件与 2D 战术小地图" />
      <br />
      <sub><b>OBS 精简挂件 · 2D 战术雷达小地图</b><br />还原原版水域、矿脉、传送带朝向、建筑与未探索迷雾色块</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/blueprint-cad.png" alt="离线 2D 蓝图工程图工作台" />
      <br />
      <sub><b>离线 2D 蓝图 CAD 工程图工作台</b><br />实体配色、配方标签、方向箭头、物料图例与离线旋转镜像</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/debugger.png" alt="47 工具零作弊调试器" />
      <br />
      <sub><b>47 工具零作弊调试器</b><br />分类筛选、预设参数模板、往返延迟统计与格式化响应</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/onboarding-verify.png" alt="5 步新手引导连接体检" />
      <br />
      <sub><b>5 步新手引导</b><br />自动探测 <code>config.ini</code>、实时体检 RCON + Helmod 并一键配置 AI 客户端</sub>
    </td>
  </tr>
</table>

---

## 快速上手

### 第一步：下载或编译

**Windows 10 / 11 便携版（推荐）**

前往 [GitHub Releases](https://github.com/nicognaW/factorio-mcp/releases) 获取最新发行包（或直接通过 `cargo build --release` 从源码编译），解压后运行 `factorio-mcp-gui` 即可启动（无需安装 Python、Node.js 或额外运行库）。

**从源码编译（macOS / Linux / Windows）**

```bash
cargo build --release --workspace

# 启动 Rune 桌面工作台（首次使用推荐）
./target/release/factorio-mcp-gui

# 或在命令行直接测试 RCON 连通性
./target/release/factorio-mcp --host 127.0.0.1 --port 27015 --password 你的密码 --test-rcon
```

### 第二步：开启 Factorio 本地 RCON

<details open>
<summary><b>方式 A：本地客户端游玩（私密多人模式）</b></summary>

Factorio 普通「单人游戏」不会开放 RCON 端口。推荐使用桌面工作台的新手引导**一键写入 `config.ini`（自动备份原文件）**，或手动编辑 Factorio 配置目录中的 `config.ini`，在 `[other]` 段添加：

```ini
[other]
local-rcon-socket=127.0.0.1:27015
local-rcon-password=你的本地密码
```

保存后重启游戏，通过 **多人游戏 → 主持保存的游戏（Host saved game）** 进入存档（取消勾选公开即可私密单人游玩）。

</details>

<details>
<summary><b>方式 B：无头专用服务器 / Docker</b></summary>

请务必在 `server-settings.json` 中设置 `"allow_commands": "true"`（必须是**带引号的字符串**，Factorio 2.1 写布尔值 `true` 会直接启动报错），再启动服务器：

```bash
factorio --start-server my-save.zip --rcon-port 27015 --rcon-password '你的本地密码'
```

</details>

### 第三步：接入你的 AI 客户端

桌面工作台支持**一键安全合并写入 Claude Desktop 与 Cursor 配置文件**（自动备份旧文件）。如需手动配置：

**Claude Code（命令行）**

```bash
claude mcp add factorio \
  -e FACTORIO_RCON_HOST=127.0.0.1 \
  -e FACTORIO_RCON_PORT=27015 \
  -e FACTORIO_RCON_PASSWORD=你的本地密码 \
  -- /path/to/factorio-mcp
```

**Claude Desktop / Cursor（`mcp.json`）**

```json
{
  "mcpServers": {
    "factorio": {
      "command": "/path/to/factorio-mcp",
      "args": [],
      "env": {
        "FACTORIO_RCON_HOST": "127.0.0.1",
        "FACTORIO_RCON_PORT": "27015",
        "FACTORIO_RCON_PASSWORD": "你的本地密码"
      }
    }
  }
}
```

<details>
<summary><b>环境变量与命令行参数一览</b></summary>

| 环境变量 / 命令行参数 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `FACTORIO_RCON_HOST` / `--host` | `127.0.0.1` | RCON 主机地址 |
| `FACTORIO_RCON_PORT` / `--port` | `27015` | RCON TCP 端口 |
| `FACTORIO_RCON_PASSWORD` / `--password` | — | RCON 密码（留空时仍可使用离线蓝图与本地蓝图库工具） |
| `FACTORIO_MCP_READ_ONLY=1` / `--read-only` | 关闭 | 纯只读模式：禁用 `place_from_inventory` 与 Helmod 写入（共 42 个工具，在线查询仍走 `/sc`） |
| `FACTORIO_MCP_OFFLINE=1` / `--offline` | 关闭 | **保成就离线模式**：硬保证 0 RCON / 0 `/sc`（仅注册 11 个纯离线蓝图、本地库、词典与离线 `code_mode` 工具） |
| `FACTORIO_DATA_DIR` / `--factorio-data` | 自动探测 | 本地 Factorio `data/` 目录路径，供 `lookup_locale` 无 RCON 查询中英文名 |
| `FACTORIO_MCP_LIBRARY` / `--library` | `~/.factorio-mcp/blueprints` | 本地文件蓝图库目录 |
| `FACTORIO_RCON_TIMEOUT` / `--timeout` | `30` | 单次 RCON 指令超时时间（秒） |
| `FACTORIO_SCRIPT_OUTPUT` | 系统默认目录 | Factorio `script-output` 路径（仅 `take_screenshot` 使用） |
| `--transport` | `stdio` | 传输模式：`stdio` 或 `streamable-http`（配合 `--http-host` / `--http-port`） |

</details>

---

## 推荐对话示例

- *「先做一次全图工厂体检，告诉我哪些组装机停机了、原因是什么，再检查电网有没有欠压。」*
- *「侦察一下 `(0, 0)` 周围已探索区域，看看哪里适合摆一条 12 座电炉的钢板产线。」*
- *「把我当前的绿板产线捕获成蓝图，顺时针旋转 90°，顺便对比一下物流网络里还缺哪些建造材料，最后把蓝图串发给我自己贴进游戏。」*
- *「在 Helmod 里规划每秒 2 个蓝板，板材作为输入，全部换成 3 级组装机加 4 个 3 级产能插件，汇总一下需要多少台机器和总功耗。」*
- *「列出我游戏里的蓝图库，把『铁路世界』蓝图集导出到本地蓝图库保存。」*

内置 MCP 提示词模板：`autonomous_playthrough(goal, constraints)`、`factory_overview`、`helmod_plan(product, rate, inputs)`、`blueprint_design(description, near_x, near_y)`。

---

## 配套 Agent Skill 操作手册

为了让各类 AI Agent（Claude Code、Cursor、Codex、OpenCode、Pi 等）开箱即懂预期玩法——优先用 `ai_*` 与 `code_mode`、禁止抠像素或模拟键鼠、一次摆对机械臂朝向、避免无效轮询——本仓库自带标准 Agent Skill（Windows 便携包内也已同步打包）：

- **Skill 文件**：[`skills/factorio-autonomous-engineer/SKILL.md`](skills/factorio-autonomous-engineer/SKILL.md)（附 [`code-mode-sdk.md`](skills/factorio-autonomous-engineer/references/code-mode-sdk.md)）
- **内置 MCP 资源（免安装直读）**：`factorio://guide/autonomous-engineer` 与 `factorio://guide/code-mode-sdk`
- **内置 MCP 提示词**：`autonomous_playthrough`

```bash
# 安装到 Claude Code / Codex / OpenCode 的 skills 目录
cp -r skills/factorio-autonomous-engineer ~/.claude/skills/
# 或复制到当前项目的 .agents/skills/ / .cursor/skills/
```

---

## 工具清单（共 104 个公平模式工具）

标注 `✏️` 的工具执行公平模式写入（AI 工程师行动、背包直出建造或 Helmod 产线表），开启 `--read-only` 时不会注册（剩余 65 个工具）；开启 `--offline` 时硬保证 0 RCON / 0 `/sc`（保留 13 个纯离线工具，含内置已验证黑盒蓝图库）。

<details open>
<summary><b>独立 AI 工程师分身 · 全自主纯观战模式（41 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `✏️ ai_spawn` | 在同一世界召唤（或收回）独立真实 `character` 角色（零 Mod，默认空背包，可选从玩家背包公平交接物资） |
| `ai_status` | 读取 AI 工程师实时坐标、血量、行走/采矿/手搓状态、头顶 HUD、触达距离与真实背包物品 |
| `ai_hud` | 更新 AI 工程师头顶微 HUD 状态图标（思考/脚本/行动/待机）与简短下一步计划文案 |
| `ai_camera` | 开启/关闭观战端远程视图镜头自动跟随 AI 工程师（通宵无人值守直播刚需，游戏内也支持 `/follow-ai` 切换） |
| `ai_wait` / `ai_cancel` | 等待后台 `walk`/`mine`/`craft` 任务、快速产线产出/卡机早退验证（`watch_items`/`watch_entities`）、事件告警即时唤醒（`until_events`）或取消任务 |
| `ai_pickup` | 公平模拟按 `F` 键从传送带或地面拾取物品进 AI 工程师真实背包 |
| `factory_snapshot` | 一帧全局决策简报（AI 状态/后台任务 + 含燃料/成品数的停工机器 + 产耗电网 + 含 2.1 trigger 的科研 + 最近矿脉/水源） |
| `find_build_site` | 公平几何选址器（`area` 空地 / `offshore_pump` 水岸抽水泵 / `mining_drill` 采矿机与出料口 / `check` 批量放置预检） |
| `craft_plan` | 递归配方展开 + 扣除实时背包的精确缺口 + 拓扑前置科技链 |
| `✏️ ai_walk_to` | 通过真实 `walking_state` 双腿步行前往 `(x, y)`，内置 4 层防传送带带走机制（`avoid_belts=true`：原生 `transport_belt` 避带寻路、60Hz 横穿逆流纠偏、到站下带、空闲防带走反射），并返回预估/实际步行秒数与 5 分钟滚动 `commute` 通勤统计 |
| `✏️ ai_mine` | 自动走到触达范围内，用真实 `mining_state` 挥镐挖矿、砍树或拆除己方建筑进 AI 背包 |
| `✏️ ai_craft` | 消耗 AI 背包真实材料在真实手搓队列中制作已解锁配方 |
| `✏️ ai_place` | 自动走到建造距离内（自挡时避带侧步避让），从 AI 背包扣件放置 1–64 个建筑，支持地下带/装载机 `type`（`input`/`output`）、同格蓝图虚影属性继承、分流器/地下带自动 `replace_belt` 收回旧带与公平 `replace_existing` |
| `✏️ ai_rotate` | 公平模拟按 `R` / `Shift+R` 旋转触达范围内的己方建筑（支持顺/逆时针、目标朝向、地下带进出翻转，以及双车道在运物料检测与 `guard_loaded_lanes` 防误切护栏） |
| `✏️ ai_configure` | 公平原地配置触达范围内的己方建筑与列车（箱子/车厢 `bar` 限格、已解锁配方切换并回传 `recipe_ingredients`/`missing_ingredients`、机械臂过滤/堆叠、分流器优先级/过滤、电路条件、机器人港 `read_robot_stats`/`read_logistics`/输出信号、Factorio 2.0 车站名称/列车上限/优先级/电路、机车时刻表/车组/自动中断/自动模式/挂钩与货车厢格过滤） |
| `✏️ ai_wire` | 公平模拟 `Alt+R` / `Alt+G` / 铜线在触达范围内连接或断开己方电路线/电线（支撑高级炼油裂解控制与商城限产） |
| `✏️ ai_repair` | 公平修复触达范围内的受损己方设施，按实耗扣除 AI 背包内 `repair-pack` 耐久度（支持单目标、批量与区域就近巡修） |
| `✏️ ai_transfer` | 在触达距离内往己方熔炉/矿机/箱子塞入燃料或原料，或取出成品进 AI 背包 |
| `✏️ ai_research` | 开始、排队、紧接当前科研插队（`op="insert_next"`）或清空科技研发，支持 `auto_prereqs=true` 自动补齐前置科技链与批量 `technologies` 入队（仍由实验室消耗真实科技包研发） |
| `✏️ ai_place_ghosts` | 在已探索区域仅放置蓝图虚影（等价于 `Ctrl+V`，绝不瞬建，由机器人或真实背包建造） |
| `✏️ ai_order_deconstruct` | 公平模拟 `Alt+D` 红图拆除标记（仅打标记交由真实工程机器人拆除，零瞬拆；支持矿尽电钻+`include_dead_tails` 废弃尾带、`only_redundant_interior` 冗余直管/直带、悬空臂、树石与取消标记） |
| `✏️ ai_order_upgrade` | 公平模拟 `Alt+U` 绿图升级标记（仅打标记交由真实工程机器人消耗物流库存升级，支持单规则与多规则 `mapping`/`upgrade_map`） |
| `✏️ ai_build_blueprint` | 整块蓝图混合公平建造器：工程机器人覆盖区自动下虚影（支持 `fire_and_forget=true` 异步返回 `order_id`），其余按 TSP 最短路径幂等续建、自动清树石并支持全局 `upgrade_map` 升阶映射 |
| `check_bot_coverage` | 只读零 RCON 缓存机器人指令塔覆区索引（60 秒缓存，建/拆指令塔自动失效），`<1ms` 极速校验任意坐标或区域的建造/物流网络覆盖 |
| `get_ghost_progress` | 只读解耦蓝图虚影进度核验器（支持 `order_id` 或 `area`），返回剩余虚影数、完工百分比、网络缺料清单、障碍数与停滞告警 |
| `✏️ ai_fetch_items` | 公平商城一键配货：按目标物品清单或蓝图 BOM 扣除背包存量后，扫描已探索箱子（默认 `skip_feeder_chests=true` 自动保护产线/防线专用喂料箱，并支持 `exclude_unit_numbers`/`exclude_positions`）沿最短 TSP 路径步行取齐真实物资 |
| `✏️ ai_personal_logistics` | 公平模式 Factorio 2.1 角色个人物流请求与自动回收槽配置（`get`/`set`/`remove`/`clear`/`trash_items`，需已解锁 `logistic-robotics`，由真实物流机器人自动补货与清运杂物） |
| `✏️ ai_maintenance_sweep` | 一键 P0/P1 全厂公平急救巡检：按优先级步行补煤缺燃料锅炉、补弹空炮塔、修战损建筑、清卡料机械臂、原地吸除混带杂物 |
| `✏️ ai_flush_belt` | 公平传送带段定向清渣：从起点沿连通带段遍历最多 200 格，按 `remove_items`/`keep_items` 与左右车道沿最短路径原地吸走异物进 AI 背包，全程不拆一根带 |
| `✏️ ai_equip` | 公平角色装备管理：严格从 AI 背包穿卸护甲、武器、弹药（支持 `auto_equip=true` 一键穿戴）、切换武器槽及装卸护甲模块插件 |
| `✏️ ai_use_item` | 公平道具与胶囊使用：严格消耗 AI 背包实件并遵守真实射程、冷却与战争迷雾，支持吃 `raw-fish` 回血及投掷手雷/毒气/减速/防御机器人胶囊与悬崖炸药 |
| `✏️ ai_shoot` | 公平原生武器交战：调用引擎原生 `character.shooting_state` 瞄准射程内可见敌对目标开火，内置自动装弹与 `retreat_hp` 低血安全撤停护栏 |
| `scan_area_obstacles` | 只读扩大边界单次障碍扫描（默认外扩 `padding=6` 格），一次返回按 TSP 最短路径排序的已探索树木/岩石、`cliff_count` 与悬崖炸药需求、水域格数及工程机器人覆盖状态 |
| `✏️ ai_clear_area` | 公平单程无中断批量清障：工程机器人覆区内一键 `Alt+D` 红图标记，覆区外连续执行 TSP 步行与真实挥镐砍挖（内置背包满与遇敌自动停机护栏） |
| `plan_belt_route` | 只读 A* 传送带布线编译器：自动避障并插入合法跨距的地下传送带跳跃，支持 `walkway_gap_every` 长直带定期留人行地道，直接输出可建造的 `entities` 与 `bom` |
| `plan_pipe_route` | 只读 A* 流体管道布线编译器：自动压缩直段并插入正确朝向的地下管道，直接输出可建造的 `entities` 与 `bom` |
| `plan_pole_route` | 只读电线杆覆电与主网桥接规划器：为指定点位或自动发现的缺电机器计算最少电杆与主网连线 |
| `plan_mining_outpost` | 只读矿区与油田布局编译器：固体矿支持 `exclude_mixed_ore_tiles` 避混矿、增量补钻与 `patch_coverage_pct` 覆盖率；原油/太空流体喷口自动规划抽油机 + 地下管道汇流管网与电杆 |
| `diagnose_product` | 只读端到端供应链断链定位器：从目标产物递归逆向追溯机器、逐原料精确 `feed_status`（`no_feed_connected` + 最近料源、`inserter_misoriented_or_unpowered`、`same_lane_contamination`、`empty_supply_lane`）、流体、供电与叠放 |
| `diagnose_stalled_machines` | 只读一键停工/缺料产线与商城体检：按严重度汇总全部卡机设备、配方、缺料、`feed_status`、最近供料提示与上游根因 |

</details>

<details open>
<summary><b>背包直出建造与 Code Mode 脚本编排（2 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `✏️ place_from_inventory` | 单次调用从玩家真实背包/光标逐个取出并放置 1–64 个建筑，严格遵守真实库存、手部建造距离、手动碰撞与已解锁配方 |
| `code_mode` | 内置纯 Rust 沙盒脚本引擎（Rhai）：一次调用内串联侦察、循环算坐标、直播舞台 `say()` 播报、蓝图生成与 `place_batch()` 建造 |

</details>

<details open>
<summary><b>地图数据与工厂诊断（26 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `factorio_status` | 读取游戏版本、Tick、已加载模组、玩家、表面、势力、当前科研与远程接口 |
| `factory_health_check` | 一键全图体检：停机设备及原因统计、电网欠压、孤立地下带、在采矿脉储量与枯竭倒计时预警、待建虚影积压、受损建筑与堵车列车 |
| `audit_belt_network` | 一帧全厂传送带拓扑与车道同质性体检（对头带、孤立地下带、单车道混带、断口、死胡同），并支持 `only_mixed_lanes=true` 轻量快扫直接返回精确 `(x, y, lane, items, flush_pos)` |
| `scan_belt_lines` | 一帧整线连通传送带图扫描（支持单点 `position` 溯源、区域 `area` 或全图）：端到端追踪传送带/地下带/分流器连通分量，返回 `upstream_producers`、`downstream_consumers`、分车道 `observed_items` 及 `stray_or_orphan_item`、`miswired_consumer`、`dead_feeder_line` 异常标志 |
| `audit_pipe_network` | 一帧管网流体拓扑与地下管安全压缩规划（流体管段汇总、零断支路直段 `pipe-to-ground` 替换对与释放通行格、紧凑 ASCII 图及孤立/错向地下管与超长管网诊断） |
| `audit_pollution` | 公平模式污染/孢子云范围、产消速率统计、虫子进化度分项与已探索区域受污染威胁虫巢排序预警（严守战争迷雾） |
| `inspect_rail_network` | 一帧铁路网与信号灯巡检（与 `trains` 互补）：Factorio 2.1 全类型铁轨统计、信号灯实时颜色（绿/红/黄/蓝/闪烁无法分段/未连轨）、孤立车站与列车 `no_path`/等灯死锁定位 |
| `trace_item_flow` | 一帧单品端到端物理物流图追踪：产线 -> 出料臂 -> 多跳传送带/分流器/地下带与劫持/分流机械臂 -> 库存积压热点与指定目标第一断点精确坐标 |
| `render_map` | 读取已探索区域地形与建筑网格，支持 `overlay` 空间覆盖叠加层（`power`/`logistic`/`construction`/`pollution`；Rune GUI 中实时渲染为 2D 战术雷达小地图） |
| `list_surfaces` | 列出星球与太空平台，包含昼夜、种子、尺寸、污染与区块/实体统计 |
| `list_players` | 查询玩家位置、所在表面、控制器状态、选中目标、手持物品与背包 |
| `find_entities` | 在已探索区块内按单区域或批量 `areas`、名称、类型检索建筑与设备，支持 `fields` 字段裁剪降负载 |
| `verify_entities` | 按区块一次批量核验最多 2000 个预期建筑的落位、朝向、配方与地下带进出方向，彻底消除反复扫描风暴 |
| `count_entities` | 统计已探索区块内各类实体与待建虚影数量 |
| `inspect_entity` | 深度查看单个设备：运行状态、配方进度、库存、流体、功耗、燃料、插件、电路与列车时刻表 |
| `find_resources` | 统计已探索区块内的矿脉总量与聚类矿区（储量、中心点与包围盒） |
| `production_stats` | 查询指定时间窗口内的物品与流体每分钟产量/消耗、累计值、击杀与污染 |
| `power_networks` | 读取各独立电网的发电功率、按设备分类的负载以及蓄电池储能 |
| `research_status` | 查看当前研究进度、队列、可研发科技与单个科技详情 |
| `trains` | 查看火车站台（列车上限、当前数量）与列车运行状态、时刻表及载货 |
| `logistic_networks` | 统计建设/物流机器人数量、机器人指令平台与物流箱库存 |
| `alerts` | 读取游戏内当前告警（建筑受损、缺建造材料、炮塔缺弹、列车故障、广播器） |
| `circuit_signals` | 读取指定实体或已探索区域内的红绿电路网络实时信号 |
| `search_prototypes` | 检索所有已安装模组中的物品、配方、实体、科技内部原型名与属性 |
| `recipe_info` | 查询配方原料、产物、可用设备与上下游关系——支持 `recipes: [...]` / `items: [...]` 批量查询（最多 32 项）及 30 秒缓存 |
| `lookup_locale` | 零 RCON 保成就模式：直接读取本地 Factorio `data/*/locale/*.cfg` 互查原型 ID 与中英文名 |

</details>

<details>
<summary><b>蓝图设计与本地蓝图库（17 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `blueprint_catalog` | 浏览 22 套内置引擎实机验证的接口化黑盒蓝图（12 炉冶炼柱、5 锅 10 机电站、3:2 绿板/红板/蓝板、防卡死电路裂解炼油、红绿/蓝瓶黑盒、4×4 平衡器、4 线总线分流、新手商场、不啃墙喷火梅花桩防线、火箭发射井阵位等） |
| `blueprint_instantiate` | 将任意内置黑盒蓝图按世界坐标 `(x, y)`、朝向与 `upgrade_map` 实例化，返回蓝图串、重算 BOM、`entities` 以及精确的世界坐标 `inputs[]`/`outputs[]` 端口 |
| `blueprint_create` | 根据精简瓦片坐标离线生成蓝图，自动检测碰撞重叠，可选接入游戏内存校验原型 |
| `blueprint_decode` | 离线解码蓝图或蓝图集，输出摘要、BOM 物料清单、配方、树状结构或完整 JSON |
| `blueprint_encode` | 将蓝图 JSON 编码为 Factorio 交换字符串（`0...`） |
| `blueprint_transform` | 离线旋转（90°/180°/270°）或水平/垂直镜像（自动处理分流器优先级与非对称建筑） |
| `blueprint_book_create` | 将多个蓝图字符串或本地库路径打包为蓝图集 |
| `blueprint_validate` | 在游戏内存中校验蓝图原型合法性与实际建造成本（绝不向地图放置任何实体） |
| `blueprint_bom_compare` | 对比蓝图物料清单与游戏内物流网络库存，列出充足项与确切缺口 |
| `blueprint_capture` | 从游戏内已探索区域捕获现有布局并导出为蓝图交换字符串 |
| `game_blueprint_library` | 列出游戏共享蓝图库或玩家「我的蓝图」中的条目 |
| `game_blueprint_export` | 将游戏蓝图库中的条目导出为字符串（可选同步保存到本地蓝图库） |
| `player_blueprint` | 导出玩家当前手持的蓝图或蓝图集 |
| `library_list` / `library_get` / `library_save` / `library_delete` | 本地文件蓝图库（每个蓝图一个 `.txt`，支持文件夹分类，天然适配 Git） |

</details>

<details>
<summary><b>Helmod 产线规划（10 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `helmod_list_models` | 列出 Helmod 现有产线方案（所有者、时间单位、目标产物、输入、总功耗与建筑数） |
| `helmod_get_model` | 展开产线完整区块与配方树，查看机器配比、插件、信标与速率 |
| `helmod_export_model` | 导出 Helmod 专属分享字符串 |
| `✏️ helmod_create_model` | 新建 Helmod 产线模型并设置初始配方与产量目标 |
| `✏️ helmod_add_recipe` | 添加制造、采矿、抽油或发电配方（支持新建子区块） |
| `✏️ helmod_set_objective` | 设置或清除产线区块的目标产出速率 |
| `✏️ helmod_configure_recipe` | 配置机器等级、品质、燃料、插件、信标或固定数量（支持 `recipe_id="all"` 批量设置） |
| `✏️ helmod_build_chain` | 自动补全所有缺失中间产物的上游配方链直至原始资源（支持按星球区分原料） |
| `✏️ helmod_modify` | 修改时间单位、求解器（含矩阵求解器）、重排顺序、删除配方/模型或重新计算 |
| `✏️ helmod_import_model` | 将 Helmod 分享字符串导入到玩家的产线列表中 |

> 变更会直接写入 Helmod 数据表；如果游戏内已打开 Helmod 窗口，点击窗口刷新按钮（或重开窗口）即可立即看到最新结果。

</details>

<details>
<summary><b>模组只读、地图标注、空间备忘录、截图与联机重连（8 个）</b></summary>

| 工具名 | 功能说明 |
| :--- | :--- |
| `list_mods` | 列出已启用模组、已注册远程接口与可选模组设置 |
| `read_mod_storage` | 只读查询已安装模组的 `storage` 表（已屏蔽 `level` 剧本内部数据） |
| `map_tags` | 只读列出指定表面上的玩家地图标注 |
| `memo_query` | 只读查询存档中持久化的空间工程备忘录（按区域/标签/关键字筛选） |
| `✏️ memo_write` | 写入持久化空间工程备注（如 `tag="intentional_sushi"` 回环寿司带、`do_not_merge` 等），AI 后续触碰该区域时自动附带 `spatial_memos` 提醒，跨上下文压缩不遗忘 |
| `✏️ memo_delete` | 按 `id` 删除持久化空间备忘录 |
| `take_screenshot` | 在游戏实际昼夜光照下对已探索区域截图（仅渲染客户端可用） |
| `✏️ prepare_mp_rejoin` | 临时安全卸载无头多人服的动态 `/sc` 事件钩子（`on_tick`、`on_script_path_request_finished`），让渲染/观战客户端无 `multiplayer.script-event-mismatch` 报错自由重连（下次 AI 动作自动锁步重挂） |

</details>

---

## 技术架构

```mermaid
flowchart LR
  A["AI 客户端 (Claude / Cursor / Codex)"] -- "MCP (stdio / Streamable HTTP)" --> S["factorio-mcp (Rust)"]
  S -. "live-events.jsonl" .-> G["factorio-mcp-gui (Rune GPU 工作台)"]
  G -- "配置 / 调试 / 2D 工程图 / HTTP" --> S
  S -- "RCON /sc（只读 + 战争迷雾）" --> F["Factorio 2.x"]
  S -- "RCON /sc __helmod__" --> H["Helmod 产线计算器"]
  S -- "本地文件" --> L["本地蓝图库"]
```

- **无状态 Lua 查询**：每次调用均为独立 `/sc` 脚本且仅使用 `local` 局部作用域，通过 `rcon.print(helpers.table_to_json(...))` 返回结构化 JSON，多人联机安全稳定。
- **大载荷分片传输**：参数通过 Lua 长字符串传递，超过 4 MB 的蓝图载荷自动按 UTF-8 安全边界分片上传。
- **跨进程直播联动**：由 Claude Desktop / Cursor 启动的无头 `stdio` 进程会将每次操作的结构化视觉数据（`BlueprintVisual`、`MapVisual`、`HealthVisual`、`BomVisual`、`HelmodVisual`）实时写入 `live-events.jsonl`，自动驱动 Rune 桌面工作台的 2D 直播舞台。

```text
crates/
├── factorio-mcp/       # Rust 核心库、RCON 客户端、47 个工具、stdio 与 HTTP MCP 服务
└── factorio-mcp-gui/   # Rune GPU 桌面工作台（新手引导、2D 工程图/小地图直播舞台、调试器）
lua/                    # 内嵌 Factorio 2.x Lua 脚本（_prelude、_helmod、_bp_records 等）
packaging/windows/      # Windows 10/11 x64 便携包交叉编译脚本
tests/                  # Rust 单元测试与 Factorio 2.1 + Helmod 实机集成测试
dev/                    # 本地无头 Factorio + Helmod 测试服 Docker Compose 配置
```

---

## 开发与测试

```bash
# 运行 Rust 工作区单测与 GUI 布局交互测试
cargo test --workspace

# 交叉编译 Windows 10 x64 独立便携包（需安装 x86_64-pc-windows-gnu 工具链）
bash packaging/windows/build-win10.sh

# 启动本地 Factorio 2.1 + Helmod Docker 测试服并运行实机零作弊联调测试
docker compose -f dev/docker-compose.yml up -d --build
FACTORIO_MCP_BIN="$PWD/target/debug/factorio-mcp" \
FACTORIO_TEST_RCON=127.0.0.1:27115:factorio-mcp-dev \
  uv run pytest tests/test_zero_cheat_rust.py -v
```

---

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
