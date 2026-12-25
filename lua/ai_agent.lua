-- ai_agent: Zero-mod, 100% fair-play AI Engineer character entity in the same world.
-- Real character physics: walking_state, mining_state, begin_crafting, real backpack,
-- real build_distance/reach_distance, zero teleporting, zero free item spawning.
local action = args.action
if type(action) ~= "string" or action == "" then MCP.err("ai_agent action is required") end
local agent_id = args.agent_id or "ai"

storage.__factorio_mcp_agents = storage.__factorio_mcp_agents or {}

local hud_snapshot
local ensure_tick_pilot
local active_jobs_snapshot

local function inv_total_count(c)
  local tot = 0
  local inv = c.get_main_inventory()
  if not inv or not inv.valid then return 0 end
  for _, it in pairs(inv.get_contents()) do
    tot = tot + (it.count or 0)
  end
  return tot
end

-- Fair-play trigger & production stats sync for playerless AI Engineer character (Factorio 2.0/2.1).
-- Only called after genuine in-game hand-craft completion, real backpack placement, or real mining.
local function record_fair_play_trigger(c, kind, name, count, stream_fx)
  if not c or not c.valid or type(name) ~= "string" or name == "" then return {} end
  local n = math.floor(tonumber(count) or 0)
  if n <= 0 then return {} end
  if kind == "craft" then
    pcall(function()
      local stats = c.force.get_item_production_statistics(c.surface)
      if stats then stats.on_flow(name, n) end
    end)
  end
  local unlocked = {}
  pcall(function()
    local trig_type = (kind == "craft" and "craft-item")
      or (kind == "build" and "build-entity")
      or (kind == "mine" and "mine-entity")
    if not trig_type then return end
    for tname, tech in pairs(c.force.technologies) do
      if not tech.researched and tech.enabled then
        local trig = tech.prototype and tech.prototype.research_trigger
        if trig and trig.type == trig_type then
          local target = nil
          if trig_type == "craft-item" then
            target = (type(trig.item) == "table" and trig.item.name) or trig.item
          else
            target = (type(trig.entity) == "table" and trig.entity.name) or trig.entity
          end
          if target == name then
            local prereqs_ok = true
            for _, pre in pairs(tech.prerequisites or {}) do
              if not pre.researched then prereqs_ok = false break end
            end
            if prereqs_ok then
              local need = math.max(1, tonumber(trig.count) or 1)
              local next_prog = math.min(1.0, (tech.saved_progress or 0) + (n / need))
              tech.saved_progress = next_prog
              if next_prog >= 0.999999 then
                tech.researched = true
                unlocked[#unlocked + 1] = tname
                if stream_fx then
                  local btxt = "[AI] 触发解锁科技: " .. MCP.cn_name(tname)
                  pcall(function()
                    if tech.localised_name then btxt = { "", "[AI] 触发解锁科技: ", tech.localised_name } end
                  end)
                  MCP.fx_banner(c.force, btxt, { r = 0.35, g = 0.95, b = 0.65, a = 0.96 }, 420)
                end
              end
            end
          end
        end
      end
    end
  end)
  return unlocked
end

local function sync_craft_completions(aid, c, stream_fx)
  local crafts = storage and storage.__factorio_mcp_crafts
  local cw = crafts and crafts[aid]
  if not cw or not c or not c.valid then return {} end
  local ainv = c.get_main_inventory()
  if not ainv or not ainv.valid then return {} end
  local unlocked = {}
  local any_left = false
  local qsize = c.crafting_queue_size or 0
  for item_name, entry in pairs(cw.items or {}) do
    local cur = ainv.get_item_count(item_name)
    local gain = cur - (entry.last_count or cur)
    if gain > 0 and (entry.remaining or 0) > 0 then
      local credit = math.min(gain, entry.remaining)
      entry.remaining = entry.remaining - credit
      local u = record_fair_play_trigger(c, "craft", item_name, credit, stream_fx)
      for _, tn in ipairs(u) do unlocked[#unlocked + 1] = tn end
    end
    entry.last_count = cur
    if (entry.remaining or 0) > 0 then any_left = true end
  end
  if qsize == 0 or not any_left then
    crafts[aid] = nil
  end
  return unlocked
end

__factorio_mcp_sync_crafts = function(aid)
  local agents = storage and storage.__factorio_mcp_agents
  local rec = agents and agents[aid or "ai"]
  if not rec or not rec.entity or not rec.entity.valid then return {} end
  return sync_craft_completions(aid or "ai", rec.entity, true)
end

local function get_record()
  local rec = storage.__factorio_mcp_agents[agent_id]
  if rec and rec.entity and rec.entity.valid then return rec end
  return nil
end

local function require_agent()
  local rec = get_record()
  if not rec then
    MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.")
  end
  return rec, rec.entity
end

local function inv_snapshot(c)
  local inv = c.get_main_inventory()
  return MCP.contents(inv) or {}
end

local function crafting_snapshot(c)
  local q = {}
  pcall(function()
    for _, item in ipairs(c.crafting_queue or {}) do
      q[#q + 1] = { recipe = item.recipe, count = item.count, prerequisite = item.prerequisite }
    end
  end)
  return MCP.arr(q)
end

local function agent_info(rec)
  local c = rec.entity
  local ws = { walking = false }
  pcall(function()
    ws = { walking = c.walking_state.walking, direction = MCP.dir(c.walking_state.direction) }
  end)
  local ms = { mining = false }
  pcall(function()
    ms = { mining = c.mining_state.mining, position = MCP.P(c.mining_state.position) }
  end)
  local bd, rd = 10, 10
  pcall(function() bd = c.build_distance end)
  pcall(function() rd = c.reach_distance end)
  local hp, max_hp = 250, 250
  pcall(function() hp = MCP.round(c.health, 1); max_hp = c.max_health end)
  local ainv = c.get_main_inventory()
  local inv_slots, bp_warn = nil, nil
  pcall(function()
    if ainv and ainv.valid then
      local total = #ainv
      local free = ainv.count_empty_stacks()
      local used = math.max(0, total - free)
      local pct = (total > 0) and MCP.round((used / total) * 100, 1) or 0
      inv_slots = { used = used, free = free, total = total, used_pct = pct }
      if total > 0 and (free <= 10 or pct >= 85) then
        bp_warn = (free <= 2) and "backpack_critical_full" or "backpack_almost_full"
      end
    end
  end)
  return {
    agent_id = agent_id,
    name = rec.name or "AI 工程师",
    unit_number = c.unit_number,
    surface = c.surface.name,
    force = c.force.name,
    position = MCP.P(c.position),
    health = hp,
    max_health = max_hp,
    build_distance = MCP.round(bd, 2),
    reach_distance = MCP.round(rd, 2),
    run_speed_tiles_per_sec = MCP.agent_run_speed(c),
    commute = MCP.commute_summary(rec, c, 0),
    walking_state = ws,
    mining_state = ms,
    crafting_queue_size = c.crafting_queue_size or 0,
    crafting_queue = crafting_snapshot(c),
    inventory = inv_snapshot(c),
    inventory_slots = inv_slots,
    backpack_warning = bp_warn,
    hud = hud_snapshot(rec),
    active_jobs = active_jobs_snapshot(rec.agent_id or agent_id, c),
  }
end

local function utf8_truncate(s, max_chars)
  local chars, i, n = 0, 1, #s
  while i <= n do
    local b = string.byte(s, i)
    local step = 1
    if b >= 240 then step = 4
    elseif b >= 224 then step = 3
    elseif b >= 192 then step = 2 end
    chars = chars + 1
    if chars > max_chars then
      return string.sub(s, 1, i - 1) .. "…"
    end
    i = i + step
  end
  return s
end

local _STAGE_WORD_CN = {
  turret = "炮塔", turrets = "炮塔",
  furnace = "熔炉", furnaces = "熔炉", smelter = "冶炼", smelt = "冶炼",
  inserter = "机械臂", inserters = "机械臂",
  pole = "电线杆", poles = "电线杆", power = "电站",
  belt = "传送带", belts = "传送带",
  splitter = "分流器", splitters = "分流器",
  underground = "地下带",
  plate = "金属板", plates = "金属板",
  iron = "铁", copper = "铜", steel = "钢", coal = "煤", stone = "石", wood = "木材",
  ammo = "弹药", mag = "弹匣", magazine = "弹匣",
  boiler = "锅炉", steam = "电站", engine = "蒸汽机", solar = "太阳能",
  miner = "采矿机", miners = "采矿机", drill = "采矿机", drills = "采矿机",
  lab = "实验室", labs = "实验室", sci = "科研", science = "科研",
  mall = "商城", gear = "齿轮", circuit = "电路",
  feed = "送料", trunk = "主干", bus = "总线",
  supply = "供料", fix = "修复", tap = "分流",
  ac = "红板", gc = "绿板", bc = "蓝板",
  part = "部件", hub = "枢纽", robo = "机器人", roboport = "机器人港",
  chest = "箱子", upgrade = "升级", flush = "清渣",
  pipe = "管道", pipes = "管道", pump = "水泵",
  pumpjack = "抽油机", pumpjacks = "抽油机", tank = "储液罐", tanks = "储液罐",
  line = "产线", corridor = "走廊", drain = "排堵", sink = "收料", grid = "电网",
  rail = "铁路", rails = "铁路", track = "铁轨", station = "车站", outpost = "矿点",
  plastic = "塑料", sulfur = "硫磺", battery = "电池", batteries = "电池",
  beacon = "插件塔", beacons = "插件塔", module = "插件", modules = "插件",
  wall = "石墙", walls = "石墙",
  oil = "石油", refinery = "炼油", chem = "化工",
  radar = "雷达", repair = "维修",
  wreck = "残骸", wrecks = "残骸", clear = "清理",
  boot = "启动", bootstrap = "备料",
  defense = "防线", def = "防线",
}

local function humanize_snake_words(raw)
  if type(raw) ~= "string" or raw == "" then return nil end
  local parts = {}
  local seen = {}
  for w in raw:gmatch("[^_%-%.]+") do
    local lw = string.lower(w)
    if not lw:match("^%d+$") and lw ~= "json" and lw ~= "yaml" and lw ~= "yml" and lw ~= "txt" then
      local cn = _STAGE_WORD_CN[lw]
      if cn and not seen[cn] then
        seen[cn] = true
        parts[#parts + 1] = cn
      end
    end
  end
  if #parts == 0 then return nil end
  return table.concat(parts, "")
end

local function humanize_stage_id(tok)
  local body = tok:match("^[A-Z][A-Za-z0-9]*_(.+)$")
  if not body or body == "" then return tok end
  local joined = humanize_snake_words(body)
  if not joined then return "阶段施工" end
  return joined
end

local function sanitize_hud_text(raw)
  if type(raw) ~= "string" then return "" end
  local s = raw:gsub("[%c\r\n]+", " "):gsub("[%[%]]", ""):gsub("^%s+", ""):gsub("%s+$", "")
  if s == "" then return "" end
  -- Fix common Chinese mall typo ("商场" -> "商城"), ghost/lane/science-pack terminology, and inserter mistranslations
  s = s:gsub("建筑师库存箱", "商城物资箱"):gsub("首页区域", "主基地区域"):gsub("加装栏杆", "设置箱格上限"):gsub("加限量栏", "设置箱格上限")
  s = s:gsub("为北东", "为东北"):gsub("处理器前端", "处理器上游"):gsub("取料插件", "取料机械臂"):gsub("指令平台电网", "指令平台网格")
  s = s:gsub("交流电供电", "高级电路供料"):gsub("交流电排", "高级电路产线"):gsub("交流电条", "高级电路产线")
  s = s:gsub("停靠表", "工位坐标表"):gsub("停放位", "落点位")
  s = s:gsub("磁铁上限", "弹药上限"):gsub("磁铁库存", "弹药库存"):gsub("磁铁储备", "弹药储备"):gsub("磁铁箱", "弹药箱"):gsub("磁铁供弹", "弹药供弹"):gsub("磁铁带", "弹药带"):gsub("磁铁补给", "弹药补给"):gsub("铁水", "铁板")
  s = s:gsub("进钢插件", "进钢机械臂"):gsub("进铁插件", "进铁机械臂"):gsub("进铜插件", "进铜机械臂"):gsub("进煤插件", "进煤机械臂"):gsub("进料插件", "进料机械臂")
  s = s:gsub("改拆插件", "改拆机械臂"):gsub("拆插件", "拆机械臂"):gsub("拆掉插件", "拆掉机械臂")
  s = s:gsub("商场", "商城"):gsub("家区", "主基地"):gsub("幽灵", "虚影"):gsub("鬼影", "虚影"):gsub("化工包", "化学科技包"):gsub("批准的冲洗", "传送带清杂")
  s = s:gsub("干线车道", "主干传送带"):gsub("主干车道", "主干传送带"):gsub("传送车道", "传送带")
  s = s:gsub("科研车道", "科研传送带"):gsub("实验室车道", "实验室传送带"):gsub("铁板车道", "铁板传送带")
  s = s:gsub("单车道", "单侧带道"):gsub("双车道", "双侧带道"):gsub("车道", "带道")
  s = s:gsub("二号造物台", "二号组装机"):gsub("二号制造机", "二号组装机"):gsub("机器人港口", "机器人指令平台")
  s = s:gsub("建筑单元", "建造机器人"):gsub("齿轮种子", "齿轮补料")
  s = s:gsub("插电机", "机械臂"):gsub("插入机", "机械臂"):gsub("插入器", "机械臂")
  s = s:gsub("装弹插件", "装弹机械臂"):gsub("弹药箱插件", "弹药箱机械臂"):gsub("段的插件", "段的机械臂")
  s = s:gsub("输出插件", "输出机械臂"):gsub("取货插件", "取货机械臂"):gsub("供料插件", "供料机械臂")
  s = s:gsub("补料插件", "补料机械臂"):gsub("电杆和插件", "电杆和机械臂"):gsub("放置插件", "放置机械臂")
  s = s:gsub("长臂插件", "加长机械臂"):gsub("长柄机械臂", "加长机械臂"):gsub("长臂机械臂", "加长机械臂")
  s = s:gsub("铁制机械臂", "加长机械臂"):gsub("铁质机械臂", "加长机械臂"):gsub("铁机械臂", "加长机械臂")
  s = s:gsub("抽取插件", "抓取机械臂"):gsub("多余插件", "多余机械臂")
  -- Strip leading orchestrator tag blocks & wrapper prefixes:
  -- `{M1,P1,SOUTH} Architect: ...`, `(M1,P2,WEST) ...`, `[M1,P0-AMMO] ...`, `[P0] ...`, truncated `(M1,P1,FAR`,
  -- `P0 (audit 09:13): ...`, `P0 USER URGENT (09:5x): ...`, `USER instruction (relayed...`, `RP cell: ...`
  s = s:gsub("^%{[^%}]+%}%s*", "")
  s = s:gsub("^%([A-Za-z]%d+[^%)]*%)%s*", "")
  s = s:gsub("^%([A-Za-z]%d+,[^%)]*$", "")
  s = s:gsub("^%([%-]?%d+%s*,%s*[%-]?%d+%)%s*", "")
  s = s:gsub("^[A-Za-z]%d+,[A-Za-z0-9_,%-]+%s+", "")
  if s == "" then return "执行工厂自动规划" end
  s = s:gsub("^[Pp]%d+%s*%([Aa]udit[^%)]*%)%s*:?%s*", "巡检修复：")
  s = s:gsub("^[Aa]udit[or]*%s*[^:]*:%s*", "巡检修复：")
  s = s:gsub("^[Pp]%d+%s+[Uu][Ss][Ee][Rr]%s+[^:]+:%s*", "优先任务：")
  s = s:gsub("^[Pp]%d+%s+[Uu][Ss][Ee][Rr]%s+.*$", "执行工厂自动规划")
  s = s:gsub("^[Pp]%d+%s+", "")
  s = s:gsub("^[Uu][Ss][Ee][Rr]%s+[Tt][Oo][Pp]%s+[Pp][Rr][Ii][Oo][Rr][Ii][Tt][Yy]%s*:%s*", "优先任务：")
  s = s:gsub("^[Uu][Ss][Ee][Rr]%s+[^:]+:%s*", "规则执行：")
  s = s:gsub("^[Uu][Ss][Ee][Rr]%s+.*$", "执行工厂自动规划")
  s = s:gsub("^[Vv]iewer%s+[Ss]uggestion%s*:%s*", "弹幕建议：")
  s = s:gsub("^[A-Z][A-Z0-9]?[A-Z0-9]?[A-Z0-9]?%s+[Cc]ell%s*:%s*", "工位施工：")
  s = s:gsub("^factory_health_check%s*:?%s*", "全厂体检：")
  s = s:gsub("^[Cc]laude%s*:%s*", ""):gsub("^[Uu]ser%s+[Vv]isual%s+via%s+supervisor%s*:%s*", ""):gsub("^[Ss]upervisor%s*:%s*", "")
  if s:match("^优先任务：[%w%s%p]+$") or s:match("^规则执行：[%w%s%p]+$") then
    s = "执行工厂自动规划"
  end
  -- Humanize leaked orchestrator prefixes such as `Architect fix_ac_tap.json: ...`,
  -- `Architect CIRCUIT_SUPPLY ...`, `Architect: ...`, and `Critic #44 item 3: repair (...)`
  local arch_file, arch_rest = s:match("^[Aa]rchitect%s+([%w_%-%.]+%.json)%s*:?%s*(.*)$")
  if arch_file then
    local topic = humanize_snake_words(arch_file) or "蓝图施工"
    arch_rest = (arch_rest or ""):gsub("^%s+", "")
    if arch_rest ~= "" and not arch_rest:match("^[%w_%-%.]+$") then
      s = "规划" .. topic .. "：" .. arch_rest
    else
      s = "规划施工：" .. topic
    end
  else
    local arch_tag, tag_rest = s:match("^[Aa]rchitect%s+%(([^%)]+)%)%s*:?%s*(.*)$")
    if not arch_tag then
      arch_tag, tag_rest = s:match("^[Aa]rchitect%s+([A-Za-z0-9_%-:%.]+)%s*:%s*(.*)$")
    end
    if not arch_tag then
      arch_tag, tag_rest = s:match("^[Aa]rchitect%s+([A-Za-z][A-Za-z0-9_%-%.]*)%s+(.*)$")
    end
    if not arch_tag then
      arch_tag, tag_rest = s:match("^[Aa]rchitect%s+([A-Za-z][A-Za-z0-9_%-%.]*)$")
    end
    if arch_tag then
      local topic = humanize_snake_words(arch_tag) or "产线规划"
      tag_rest = (tag_rest or ""):gsub("^%s+", "")
      if tag_rest ~= "" and tag_rest:find("[\128-\255]") then
        s = topic .. "：" .. tag_rest
      else
        s = "规划施工：" .. topic
      end
    else
      local bare_arch = s:match("^[Aa]rchitect%s*:%s*(.*)$")
      if bare_arch then
        bare_arch = bare_arch:gsub("^%s+", "")
        if bare_arch ~= "" and bare_arch:find("[\128-\255]") then
          s = "产线规划：" .. bare_arch
        else
          s = "产线规划施工"
        end
      end
    end
  end
  local critic_rest = s:match("^[Cc]ritic%s*#%d+%s*[Ii]tem%s*%d+%s*:?%s*(.*)$")
    or s:match("^[Cc]ritic%s*#%d+%s*:?%s*(.*)$")
    or s:match("^[Cc]ritic%s*:%s*(.*)$")
  if critic_rest then
    critic_rest = critic_rest:gsub("^%s+", "")
    if critic_rest ~= "" then
      local topic = humanize_snake_words(critic_rest)
      if critic_rest:find("[\128-\255]") then
        s = "巡检修复：" .. critic_rest
      elseif topic then
        s = "巡检修复：" .. topic
      else
        s = "巡检修复"
      end
    else
      s = "巡检修复"
    end
  end
  -- Strip any remaining bare internal `.json` plan filenames
  s = s:gsub("[%w_%-]+%.json", function(fn) return humanize_snake_words(fn) or "蓝图方案" end)
  -- Humanize leaked daemon stage IDs such as `I6e_turrets`, `P30f_chain_feed`, `MIL2C5_inserters`, `layout_gx`, `PUO_18.5_-134.5`, `ABn1_poles`
  s = s:gsub("%f[%w][A-Z][A-Za-z0-9]*_[%w_%-%.]+%f[%W]", humanize_stage_id)
  s = s:gsub("%f[%w]layout_[%w_%-%.]+%f[%W]", "产线布局")
  if s:find("单元测试") or s:find("单测") or s:find("守护进程") or s:find("架构师") or s:find("建筑师")
      or s:find("发给%s*[Cc]laude") or s:find("读取消息") or s:find("安排后续循环") or s:find("后续循环")
      or s:find("拒绝逻辑") or s:find("重启游戏") or s:find("重启验证") or s:find("热修验证")
      or s:find("修正远程行走规则") or s:find("远距离行走的拒绝")
      or s:find("放置判定已修好") or s:find("判定已修好") or s:find("阶段不会再卡住")
      or s:find("核对重启") or s:find("重启结果") or s:find("完成重启") or s:find("重启后")
      or s:find("重启以重载") or s:find("以重载") or s:find("重启系统") or s:find("现在重启")
      or s:find("禁区规则") or s:find("修复门禁") or s:find("带出禁区") or s:find("从死区引出")
      or s:find("修复阶段判定") or s:find("电杆已存在也算成功")
      or s:find("协调员") or s:find("通知架构师") or s:find("确认给架构师")
      or s:find("[Cc]laude%s*刚把") or s:find("把%s*[Cc]laude")
      or s:find("读完最新消息") or s:find("最新消息后") or s:find("核对消息")
      or s:find("节流异常") or s:find("节流日志") or s:find("重启流程") or s:find("重启状态")
      or s:find("读取输出") or s:find("输出和消息") or s:find("刚出结果")
      or s:find("接口的源码") or s:find("接口的实现") or s:find("翻查工厂接口")
      or s:find("接口规则") or s:find("建造距离规则") or s:find("消息参数")
      or s:find("加入白名单") or s:find("锚点逻辑") or s:find("作业边界")
      or s:find("工具服务刚升级") or s:find("切换到新版本") or s:find("随后读取消息")
      or s:find("向架构师") or s:find("排查参数") or s:find("确认调用方式")
      or s:find("研究调度刚重启") or s:find("研究队列反复打转") or s:find("盯进度")
      or s:find("[Nn]etwork%s+lacks")
      or s:find("新版工具") or s:find("新版模块") or s:find("拆除红叉闸门")
      or s:find("回复评审") or s:find("跑测试确认")
      or s:find("代码里的") or s:find("v0%.10%.") or s:find("v0%.11%.") or s:find("0%.10%.") or s:find("0%.11%.") or s:find("MCP") or s:find("修复解构")
      or s:find("热更新") or s:find("更新到新版") or s:find("回报修复") or s:find("汇报进展")
      or s:find("审阅方") or s:find("通知评论员") or s:find("评论员") or s:find("记录位置") or s:find("误报失败") or s:find("副本用错") or s:find("卡住守护")
      or s:find("守卫拦下") or s:find("批评者标记") or s:find("哪段代码发出的")
      or s:find("热重启") or s:find("写进代码")
      or s:find("运行器") or s:find("走位代码") or s:find("守卫逻辑")
      or s:find("规划方") or s:find("规划员") or s:find("交给规划")
      or s:find("盯消息") or s:find("刚读完消息") or s:find("家用矿区")
      or s:find("找守卫") or s:find("敌情守卫") then
    return "工厂自动化巡检"
  end
  local ls = string.lower(s)
  if ls:match("^one%s+bundled%s+trip") or ls:match("^finish%s+") then
    return "阶段施工任务"
  end
  s = MCP.localize_cn(s)
  -- Strip leaked mid-sentence English debug tails (3+ consecutive ASCII words, OR 2+ lowercase English words
  -- such as `分流器: the stamp...`, while preserving short uppercase/code tokens like `MW`, `P0`, `J3`).
  do
    local toks = {}
    for tok in s:gmatch("%S+") do toks[#toks + 1] = tok end
    local ascii_run, lower_run, cut_at = 0, 0, nil
    for i = 1, #toks do
      local tok = toks[i]
      local has_cjk = tok:find("[\128-\255]") ~= nil
      local has_alpha = tok:find("[A-Za-z]") ~= nil
      local is_lower_word = (not has_cjk) and (tok:match("^[a-z][a-z_%-%.]*[%p]*$") ~= nil) and (#tok >= 2)
      local is_num = (not has_cjk) and (not has_alpha) and (tok:match("^[%d%.%-]+$") ~= nil)
      if (not has_cjk) and (has_alpha or (ascii_run > 0 and is_num)) then
        ascii_run = ascii_run + 1
        if is_lower_word then
          lower_run = lower_run + 1
        else
          lower_run = 0
        end
        if ascii_run >= 3 then
          cut_at = i - ascii_run
          break
        elseif lower_run >= 2 then
          cut_at = i - lower_run
          break
        end
      else
        ascii_run = 0
        lower_run = 0
      end
    end
    if cut_at then
      local kept = {}
      for i = 1, cut_at do kept[#kept + 1] = toks[i] end
      local pref = table.concat(kept, " "):gsub("[%s:%-,：]+$", "")
      if pref:find("[\128-\255]") then
        s = pref
      else
        return "执行工厂自动规划"
      end
    end
  end
  -- Block raw ASCII-only internal debug notes (e.g. "P73 mined the 3 AMF surface belts...", "death")
  if not s:find("[\128-\255]") and s:match("[A-Za-z]") then
    return "执行工厂自动规划"
  end
  return utf8_truncate(s, 28)
end

local function valid_sprite(path, fallback)
  if type(path) == "string" and path ~= "" then
    local ok, v = pcall(function() return helpers and helpers.is_valid_sprite_path(path) end)
    if ok and v then return path end
  end
  return fallback
end

local HUD_COLORS = {
  thinking = { r = 1.0,  g = 0.82, b = 0.36, a = 0.96 },
  script   = { r = 0.78, g = 0.56, b = 1.0,  a = 0.96 },
  working  = { r = 0.35, g = 0.96, b = 0.65, a = 0.96 },
  idle     = { r = 0.64, g = 0.78, b = 0.86, a = 0.85 },
}

local function ensure_hud_state(rec)
  rec.hud = rec.hud or {
    state = "idle",
    icon = nil,
    text = "",
    auto_text = "",
    busy_until_tick = 0,
    text_expire_tick = 0,
    idle_after_tick = 0,
    last_rendered = "",
    last_color_key = "",
  }
  return rec.hud
end

local function clear_path_fx(rec)
  if not rec then return end
  if type(rec.path_objs) == "table" then
    for _, obj in ipairs(rec.path_objs) do
      pcall(function() if obj and obj.valid then obj.destroy() end end)
    end
  end
  if type(rec.path_segs) == "table" then
    for _, seg in ipairs(rec.path_segs) do
      pcall(function() if seg.back and seg.back.valid then seg.back.destroy() end end)
      pcall(function() if seg.fore and seg.fore.valid then seg.fore.destroy() end end)
      pcall(function() if seg.dot and seg.dot.valid then seg.dot.destroy() end end)
    end
  end
  pcall(function() if rec.path_tether and rec.path_tether.valid then rec.path_tether.destroy() end end)
  pcall(function() if rec.path_tether_back and rec.path_tether_back.valid then rec.path_tether_back.destroy() end end)
  rec.path_objs = nil
  rec.path_segs = nil
  rec.path_tether = nil
  rec.path_tether_back = nil
end

local function draw_path_fx(rec, wps, tx, ty, max_ticks)
  clear_path_fx(rec)
  if not rendering then return end
  local c = rec.entity
  if not c or not c.valid then return end
  local ttl = math.max(600, (max_ticks or 1200) + 300)
  local s, f = c.surface, c.force
  local back_col = { r = 0, g = 0, b = 0, a = 0.78 }
  local fore_col = { r = 0.22 * 0.92, g = 0.92 * 0.92, b = 1.0 * 0.92, a = 0.92 }
  local dot_col  = { r = 0.45 * 0.95, g = 0.96 * 0.95, b = 1.0 * 0.95, a = 0.95 }
  local goal_col = { r = 0.25 * 0.95, g = 0.95 * 0.95, b = 1.0 * 0.95, a = 0.95 }

  rec.path_objs = {}
  rec.path_segs = {}

  pcall(function()
    local first_wp = (wps and wps[1]) or { x = tx, y = ty }
    -- Live tether on ground layer so northbound paths NEVER slice through overhead nametag/HUD/banner text
    rec.path_tether_back = rendering.draw_line({
      color = back_col,
      width = 4.5,
      draw_on_ground = true,
      from = c,
      to = { first_wp.x, first_wp.y },
      surface = s,
      forces = { f },
      time_to_live = ttl,
    })
    rec.path_tether = rendering.draw_line({
      color = fore_col,
      width = 2.4,
      draw_on_ground = true,
      from = c,
      to = { first_wp.x, first_wp.y },
      surface = s,
      forces = { f },
      time_to_live = ttl,
    })

    -- Remaining waypoint polyline segments (persist until walk completes, trimming behind character)
    if wps and #wps >= 2 then
      for i = 1, #wps - 1 do
        local a_pt, b_pt = wps[i], wps[i + 1]
        local b_obj = rendering.draw_line({
          color = back_col,
          width = 4.5,
          draw_on_ground = true,
          from = { a_pt.x, a_pt.y },
          to = { b_pt.x, b_pt.y },
          surface = s,
          forces = { f },
          time_to_live = ttl,
        })
        local f_obj = rendering.draw_line({
          color = fore_col,
          width = 2.4,
          draw_on_ground = true,
          from = { a_pt.x, a_pt.y },
          to = { b_pt.x, b_pt.y },
          surface = s,
          forces = { f },
          time_to_live = ttl,
        })
        local d_obj = nil
        if i % 2 == 1 then
          d_obj = rendering.draw_circle({
            color = dot_col,
            radius = 0.16,
            filled = true,
            draw_on_ground = true,
            target = { a_pt.x, a_pt.y },
            surface = s,
            forces = { f },
            time_to_live = ttl,
          })
        end
        rec.path_segs[#rec.path_segs + 1] = { wp_idx = i, back = b_obj, fore = f_obj, dot = d_obj }
      end
    end

    -- Persistent destination ring & crosshair (ground layer, auto-cleared on arrival/stop)
    rec.path_objs[#rec.path_objs + 1] = rendering.draw_circle({
      color = back_col,
      radius = 0.72,
      width = 4.5,
      filled = false,
      draw_on_ground = true,
      target = { tx, ty },
      surface = s,
      forces = { f },
      time_to_live = ttl,
    })
    rec.path_objs[#rec.path_objs + 1] = rendering.draw_circle({
      color = goal_col,
      radius = 0.72,
      width = 2.2,
      filled = false,
      draw_on_ground = true,
      target = { tx, ty },
      surface = s,
      forces = { f },
      time_to_live = ttl,
    })
    rec.path_objs[#rec.path_objs + 1] = rendering.draw_circle({
      color = goal_col,
      radius = 0.18,
      filled = true,
      draw_on_ground = true,
      target = { tx, ty },
      surface = s,
      forces = { f },
      time_to_live = ttl,
    })
  end)
end

local function trim_path_fx(rec, cur_wp_idx, target_pt)
  if not rec then return end
  if type(rec.path_segs) == "table" then
    local kept = {}
    for _, seg in ipairs(rec.path_segs) do
      if seg.wp_idx < cur_wp_idx then
        pcall(function() if seg.back and seg.back.valid then seg.back.destroy() end end)
        pcall(function() if seg.fore and seg.fore.valid then seg.fore.destroy() end end)
        pcall(function() if seg.dot and seg.dot.valid then seg.dot.destroy() end end)
      else
        kept[#kept + 1] = seg
      end
    end
    rec.path_segs = kept
  end
  if target_pt then
    pcall(function()
      if rec.path_tether_back and rec.path_tether_back.valid then
        rec.path_tether_back.to = { target_pt.x, target_pt.y }
      end
      if rec.path_tether and rec.path_tether.valid then
        rec.path_tether.to = { target_pt.x, target_pt.y }
      end
    end)
  end
end

local function destroy_fx(rec)
  if not rec then return end
  clear_path_fx(rec)
  pcall(function() if rec.tag_obj and rec.tag_obj.valid then rec.tag_obj.destroy() end end)
  pcall(function() if rec.hud_obj and rec.hud_obj.valid then rec.hud_obj.destroy() end end)
  pcall(function() if rec.ring_obj and rec.ring_obj.valid then rec.ring_obj.destroy() end end)
  pcall(function() if rec.place_fx_label and rec.place_fx_label.valid then rec.place_fx_label.destroy() end end)
  rec.tag_obj = nil
  rec.hud_obj = nil
  rec.ring_obj = nil
  rec.place_fx_label = nil
end

-- Sleek placement visual: avoids overlapping green crosshairs & "belt belt belt" text spam
-- when placing belts/pipes/walls/rails or rapid same-type rows!
local LINEAR_LIGHT_FX = {
  ["transport-belt"] = true, ["fast-transport-belt"] = true, ["express-transport-belt"] = true, ["turbo-transport-belt"] = true,
  ["underground-belt"] = true, ["fast-underground-belt"] = true, ["express-underground-belt"] = true, ["turbo-underground-belt"] = true,
  ["pipe"] = true, ["pipe-to-ground"] = true, ["stone-wall"] = true, ["gate"] = true,
  ["small-electric-pole"] = true, ["medium-electric-pole"] = true, ["big-electric-pole"] = true,
  ["straight-rail"] = true, ["curved-rail-a"] = true, ["curved-rail-b"] = true, ["half-diagonal-rail"] = true,
}

local function draw_place_fx(rec, surface, force, created, name)
  if not rendering or not created or not created.valid then return end
  local now = game.tick
  local rapid_same = (rec.last_place_name == name) and ((now - (rec.last_place_tick or 0)) <= 180)
  local is_linear = LINEAR_LIGHT_FX[name] == true
  if rapid_same then
    rec.last_place_count = (rec.last_place_count or 1) + 1
  else
    rec.last_place_name = name
    rec.last_place_count = 1
  end
  rec.last_place_tick = now

  local cn_name = MCP.cn_name(name)
  if is_linear or rapid_same then
    pcall(function()
      local bb = created.bounding_box
      local col = { r = 0.25 * 0.92, g = 0.95 * 0.92, b = 0.55 * 0.92, a = 0.92 }
      local shadow = { r = 0, g = 0, b = 0, a = 0.72 }
      rendering.draw_rectangle({
        color = shadow, width = 3.6, filled = false, draw_on_ground = true,
        left_top = bb.left_top, right_bottom = bb.right_bottom,
        surface = surface, forces = { force }, time_to_live = 120,
      })
      rendering.draw_rectangle({
        color = col, width = 2.0, filled = false, draw_on_ground = true,
        left_top = bb.left_top, right_bottom = bb.right_bottom,
        surface = surface, forces = { force }, time_to_live = 120,
      })
      -- Single clean rolling counter label (never stacks overlapping text along a belt row!)
      if rec.place_fx_label and rec.place_fx_label.valid then
        pcall(function() rec.place_fx_label.destroy() end)
      end
      local cnt = rec.last_place_count or 1
      local txt = (cnt > 1)
        and string.format("[%s] 铺设 %s ×%d", rec.name or "AI", cn_name, cnt)
        or string.format("[%s] 放置 %s", rec.name or "AI", cn_name)
      rec.place_fx_label = rendering.draw_text({
        text = txt,
        surface = surface,
        target = { created.position.x, bb.left_top.y - 0.55 },
        color = col,
        scale = 0.98,
        alignment = "center",
        vertical_alignment = "bottom",
        forces = { force },
        time_to_live = 210,
      })
    end)
  else
    MCP.fx_entity(surface, force, created, "[" .. (rec.name or "AI") .. "] 放置: " .. cn_name, { r = 0.25, g = 0.92, b = 0.55, a = 0.96 }, 300)
  end
end

local function update_hud_render(rec, tick)
  if not rec or not rec.entity or not rec.entity.valid or not rendering then return end
  local c = rec.entity
  local hud = ensure_hud_state(rec)
  local now = tick or game.tick

  local walks = storage and storage.__factorio_mcp_walks
  local is_walking = false
  local is_mining = false
  local is_crafting = false
  pcall(function()
    is_walking = (walks and walks[rec.agent_id or agent_id] and walks[rec.agent_id or agent_id].active == true)
      or ((rec.belt_escape == nil) and c.walking_state and c.walking_state.walking == true)
  end)
  pcall(function() is_mining = c.mining_state and c.mining_state.mining == true end)
  pcall(function() is_crafting = (c.crafting_queue_size or 0) > 0 end)
  if not is_walking and (rec.path_objs or rec.path_tether or rec.path_tether_back or rec.path_segs) then
    clear_path_fx(rec)
  end

  local eff_state = hud.state or "idle"
  if eff_state == "script" and now < (hud.busy_until_tick or 0) then
    eff_state = "script"
  elseif is_walking or is_mining or is_crafting or (eff_state == "working" and now < (hud.busy_until_tick or 0)) then
    eff_state = "working"
  elseif eff_state == "idle" or (hud.idle_after_tick and hud.idle_after_tick > 0 and now >= hud.idle_after_tick) then
    eff_state = "idle"
  else
    eff_state = "thinking"
  end

  local custom_text = ""
  if hud.text and hud.text ~= "" and ((hud.text_expire_tick or 0) == 0 or now < hud.text_expire_tick) then
    custom_text = hud.text
  end

  local sprite
  if eff_state == "thinking" then
    sprite = valid_sprite(hud.icon, "item/lab")
  elseif eff_state == "script" then
    sprite = valid_sprite(hud.icon, "item/arithmetic-combinator")
  elseif eff_state == "working" then
    if is_walking then
      sprite = valid_sprite(hud.icon, "item/exoskeleton-equipment")
    elseif is_mining then
      sprite = valid_sprite(hud.icon, "item/burner-mining-drill")
    elseif is_crafting then
      sprite = valid_sprite(hud.icon, "item/iron-gear-wheel")
    else
      sprite = valid_sprite(hud.icon, "item/iron-gear-wheel")
    end
  else
    sprite = valid_sprite(hud.icon, "utility/clock")
  end

  local label
  if eff_state == "thinking" then
    local dots = string.rep(".", (math.floor(now / 30) % 3) + 1)
    if custom_text ~= "" then
      label = "[img=" .. sprite .. "] 思考 · " .. custom_text .. dots
    else
      label = "[img=" .. sprite .. "] 思考中" .. dots
    end
  elseif eff_state == "script" then
    if custom_text ~= "" then
      label = "[img=" .. sprite .. "] 脚本 · " .. custom_text
    else
      label = "[img=" .. sprite .. "] 执行脚本中"
    end
  elseif eff_state == "working" then
    local body = custom_text
    if body == "" then
      if hud.auto_text and hud.auto_text ~= "" and (is_walking or now < (hud.busy_until_tick or 0)) then
        body = hud.auto_text
      elseif is_walking then
        body = "寻路移动中"
      elseif is_mining then
        body = "采集中"
      elseif is_crafting then
        local c_rec = nil
        pcall(function()
          local q = c.crafting_queue
          if q and q[1] and q[1].recipe then c_rec = q[1].recipe end
        end)
        body = c_rec and ("手搓 " .. MCP.cn_name(c_rec)) or "手搓物品中"
      else
        body = "执行中"
      end
    end
    label = "[img=" .. sprite .. "] " .. body
  else
    if custom_text ~= "" then
      label = "[img=" .. sprite .. "] " .. custom_text
    else
      label = "[img=" .. sprite .. "] 待机"
    end
  end

  local col = HUD_COLORS[eff_state] or HUD_COLORS.idle
  local pcol = { r = col.r * col.a, g = col.g * col.a, b = col.b * col.a, a = col.a }

  -- Hot-upgrade existing spawned characters from older tag offsets so nametag & micro-HUD NEVER overlap!
  if rec.tag_ver ~= 2 then
    pcall(function() if rec.tag_obj and rec.tag_obj.valid then rec.tag_obj.destroy() end end)
    pcall(function() if rec.hud_obj and rec.hud_obj.valid then rec.hud_obj.destroy() end end)
    rec.tag_obj = nil
    rec.hud_obj = nil
    local base_col = rec.color or { r = 0.2, g = 0.88, b = 1.0, a = 0.95 }
    local ta = base_col.a or 0.95
    local tcol = { r = (base_col.r or 0.2) * ta, g = (base_col.g or 0.88) * ta, b = (base_col.b or 1.0) * ta, a = ta }
    pcall(function()
      rec.tag_obj = rendering.draw_text({
        text = "[" .. (rec.name or "AI 工程师") .. "]",
        surface = c.surface,
        target = { entity = c, offset = { 0, -2.85 } },
        color = tcol,
        scale = 1.12,
        alignment = "center",
        vertical_alignment = "bottom",
        forces = { c.force },
      })
    end)
    rec.tag_ver = 2
  end

  if not rec.hud_obj or not rec.hud_obj.valid then
    pcall(function()
      rec.hud_obj = rendering.draw_text({
        text = label,
        surface = c.surface,
        target = { entity = c, offset = { 0, -2.55 } },
        color = pcol,
        scale = 0.86,
        alignment = "center",
        vertical_alignment = "top",
        use_rich_text = true,
        forces = { c.force },
      })
    end)
    hud.last_rendered = label
    hud.last_color_key = eff_state
  else
    if hud.last_rendered ~= label then
      pcall(function() rec.hud_obj.text = label end)
      hud.last_rendered = label
    end
    if hud.last_color_key ~= eff_state then
      pcall(function() rec.hud_obj.color = pcol end)
      hud.last_color_key = eff_state
    end
  end
  hud.effective_state = eff_state
end

hud_snapshot = function(rec)
  local hud = ensure_hud_state(rec)
  return {
    state = hud.effective_state or hud.state or "idle",
    text = hud.text or "",
    auto_text = hud.auto_text or "",
    rendered = hud.last_rendered or "",
  }
end

local function set_hud(rec, opts)
  if not rec or not rec.entity or not rec.entity.valid then return nil end
  local hud = ensure_hud_state(rec)
  local now = game.tick
  local is_action_call = (opts.auto_text ~= nil) or (opts.action_scoped == true)
  if opts.clear == true then
    hud.text = ""
    hud.text_expire_tick = 0
    hud.text_is_action = false
  end
  if opts.text ~= nil then
    local clean = sanitize_hud_text(opts.text)
    if clean ~= "" then
      hud.text = clean
      if is_action_call then
        hud.text_is_action = true
        local ttl = math.max(4, math.min(60, (tonumber(opts.hold_secs) or 3) + 2))
        hud.text_expire_tick = now + math.floor(ttl * 60)
      else
        hud.text_is_action = false
        local ttl = math.max(5, math.min(300, tonumber(opts.ttl_secs) or 90))
        hud.text_expire_tick = now + math.floor(ttl * 60)
      end
    end
  elseif hud.text_is_action and (is_action_call or opts.clear_action_text == true or ((opts.state == "thinking" or opts.state == "idle") and opts.clear_icon == true)) then
    -- Clear previous action-scoped caption when that action finishes or a new action begins without an explicit `hud` param
    hud.text = ""
    hud.text_expire_tick = 0
    hud.text_is_action = false
  end
  if opts.auto_text ~= nil then
    hud.auto_text = sanitize_hud_text(opts.auto_text)
  elseif opts.state == "thinking" or opts.state == "idle" then
    hud.auto_text = ""
  end
  if opts.icon ~= nil then
    if opts.icon == "" then
      hud.icon = nil
    else
      hud.icon = opts.icon
    end
  elseif opts.clear_icon then
    hud.icon = nil
  end
  if type(opts.state) == "string" and HUD_COLORS[opts.state] then
    hud.state = opts.state
  end
  if is_action_call or hud.state == "working" or hud.state == "script" then
    rec.last_active_tick = now
  end
  if opts.hold_secs ~= nil then
    local hold = math.max(0, math.min(120, tonumber(opts.hold_secs) or 0))
    hud.busy_until_tick = now + math.floor(hold * 60)
  elseif hud.state == "thinking" or hud.state == "idle" then
    hud.busy_until_tick = 0
  end
  if hud.state == "idle" then
    hud.idle_after_tick = now
  else
    hud.idle_after_tick = now + 2700 -- 45s of inactivity -> idle
  end
  update_hud_render(rec, now)
  return hud_snapshot(rec)
end

__factorio_mcp_hud_update = function(aid, opts)
  local agents = storage and storage.__factorio_mcp_agents
  local rec = agents and agents[aid or "ai"]
  if not rec or not rec.entity or not rec.entity.valid then return nil end
  return set_hud(rec, opts or {})
end

local function attach_fx(rec, col)
  destroy_fx(rec)
  if not rendering then return end
  local c = rec.entity
  local a = col.a or 0.95
  local pcol = { r = (col.r or 0.2) * a, g = (col.g or 0.88) * a, b = (col.b or 1.0) * a, a = a }
  pcall(function()
    rec.ring_obj = rendering.draw_circle({
      color = pcol,
      radius = 0.72,
      width = 2.5,
      filled = false,
      target = c,
      surface = c.surface,
      forces = { c.force },
    })
    rec.tag_obj = rendering.draw_text({
      text = "[" .. (rec.name or "AI 工程师") .. "]",
      surface = c.surface,
      target = { entity = c, offset = { 0, -2.85 } },
      color = pcol,
      scale = 1.12,
      alignment = "center",
      vertical_alignment = "bottom",
      forces = { c.force },
    })
    rec.tag_ver = 2
  end)
  update_hud_render(rec, game.tick)
end

local function chart_around_agent(c)
  -- Real human players organically chart ~3 chunks (~96 tiles) around their character as they walk;
  -- give the AI Engineer a fair 48-tile personal sight radius around its own feet.
  pcall(function()
    local p = c.position
    c.force.chart(c.surface, { { p.x - 48, p.y - 48 }, { p.x + 48, p.y + 48 } })
  end)
end

local function dir_8way(dx, dy, step_offset)
  -- Factorio 2.x 16-way directions: N=0, NE=2, E=4, SE=6, S=8, SW=10, W=12, NW=14
  -- Note: screen/map +Y is South, +X is East.
  local angle = math.atan2(dx, -dy) -- 0 = North, +pi/2 = East
  if angle < 0 then angle = angle + 2 * math.pi end
  local sector = math.floor((angle / (math.pi / 4)) + 0.5) % 8
  local d16 = (sector * 2 + (step_offset or 0)) % 16
  if d16 < 0 then d16 = d16 + 16 end
  -- Snap to 8-way (even numbers 0,2,4,6,8,10,12,14)
  return math.floor(d16 / 2) * 2
end

-- Fair-play anti-belt-sweep helpers: detect moving belts under feet, counter-steer belt drift via real 8-way
-- `walking_state`, and find nearby solid belt-free ground tiles to step off onto. Zero belt-immunity cheats!
local BELT_TYPES = { "transport-belt", "underground-belt", "splitter" }

local function find_belt_under(surface, x, y, margin)
  local m = margin or 0.36
  local ok, belts = pcall(function()
    return surface.find_entities_filtered({
      area = { { x - m, y - m }, { x + m, y + m } },
      type = BELT_TYPES,
    })
  end)
  if not ok or type(belts) ~= "table" then return nil end
  local best, best_d2 = nil, math.huge
  for _, b in ipairs(belts) do
    if b.valid then
      local dx, dy = b.position.x - x, b.position.y - y
      local d2 = dx * dx + dy * dy
      if d2 < best_d2 then
        best_d2 = d2
        best = b
      end
    end
  end
  return best
end

local function belt_push_velocity(belt)
  if not belt or not belt.valid then return 0, 0, 0 end
  local spd = 0.03125
  pcall(function()
    local ps = belt.prototype and belt.prototype.belt_speed
    if ps and ps > 0 then spd = ps end
  end)
  local rad = ((belt.direction or 0) / 16.0) * (2 * math.pi)
  return math.sin(rad) * spd, -math.cos(rad) * spd, spd
end

local function dir_8way_belt_comp(c, dx, dy, steer_offset)
  local len = math.sqrt(dx * dx + dy * dy)
  if len > 0.05 and (steer_offset or 0) == 0 then
    local belt = find_belt_under(c.surface, c.position.x, c.position.y, 0.36)
    if belt then
      local bvx, bvy = belt_push_velocity(belt)
      local run_spd = 0.15
      pcall(function()
        if c.character_running_speed and c.character_running_speed > 0.05 then
          run_spd = c.character_running_speed
        end
      end)
      local ux, uy = dx / len, dy / len
      -- Counter-steer against real belt push so crossing a belt stays dead straight instead of drifting downstream
      local cx = ux - (bvx / run_spd) * 0.95
      local cy = uy - (bvy / run_spd) * 0.95
      if (cx * cx + cy * cy) > 0.04 then
        return dir_8way(cx, cy, 0)
      end
    end
  end
  return dir_8way(dx, dy, steer_offset or 0)
end

local function is_belt_free_spot(surface, c, x, y)
  local ok_tile = true
  pcall(function()
    local t = surface.get_tile(math.floor(x), math.floor(y))
    if not t or not t.valid or (t.collides_with and t.collides_with("player")) then
      ok_tile = false
    end
  end)
  if not ok_tile then return false end
  if find_belt_under(surface, x, y, 0.44) ~= nil then return false end
  local ok_h, hits = pcall(function()
    return surface.find_entities_filtered({
      area = { { x - 0.32, y - 0.32 }, { x + 0.32, y + 0.32 } },
    })
  end)
  if not ok_h or type(hits) ~= "table" then return false end
  for _, e in ipairs(hits) do
    if e.valid and e ~= c then
      local t = e.type
      if t ~= "resource" and t ~= "corpse" and t ~= "item-entity" and t ~= "particle-source"
        and t ~= "entity-ghost" and t ~= "tile-ghost" and t ~= "highlight-box"
      then
        local collides = false
        pcall(function()
          local cm = e.prototype and e.prototype.collision_mask
          if cm and cm.layers and cm.layers.player then
            local bb = e.bounding_box
            if bb then
              collides = (bb.right_bottom.x > x - 0.26) and (bb.left_top.x < x + 0.26)
                and (bb.right_bottom.y > y - 0.26) and (bb.left_top.y < y + 0.26)
            else
              collides = true
            end
          end
        end)
        if collides then return false end
      end
    end
  end
  return true
end

local function find_nearest_off_belt_spot(surface, c, orig_x, orig_y, prefer_x, prefer_y, max_radius, belt_hint)
  local mr = max_radius or 3.0
  local bvx, bvy = 0, 0
  if belt_hint and belt_hint.valid then
    local vx, vy, spd = belt_push_velocity(belt_hint)
    if spd > 0 then bvx, bvy = vx / spd, vy / spd end
  end
  local best = nil
  local best_score = math.huge
  local radii = { 0.75, 1.15, 1.55, 2.05, 2.6, 3.2 }
  local dirs8 = {
    { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 },
    { 0.707, 0.707 }, { -0.707, 0.707 }, { 0.707, -0.707 }, { -0.707, -0.707 },
  }
  for _, r in ipairs(radii) do
    if r > mr + 0.01 then break end
    for _, d in ipairs(dirs8) do
      local cx, cy = orig_x + d[1] * r, orig_y + d[2] * r
      if is_belt_free_spot(surface, c, cx, cy) then
        local score = r
        -- Prefer stepping perpendicular to belt flow (fastest clean exit off a belt line)
        if bvx ~= 0 or bvy ~= 0 then
          local dot = math.abs(d[1] * bvx + d[2] * bvy)
          score = score + dot * 0.45
        end
        if prefer_x and prefer_y then
          local pd = math.sqrt((cx - prefer_x)^2 + (cy - prefer_y)^2)
          score = score + pd * 0.12
        end
        if score < best_score then
          best_score = score
          best = { x = MCP.round(cx, 2), y = MCP.round(cy, 2) }
        end
      end
    end
    if best and r >= 1.15 then break end
  end
  return best
end

active_jobs_snapshot = function(aid, c)
  local walks = storage and storage.__factorio_mcp_walks
  local mines = storage and storage.__factorio_mcp_mines
  local wj = walks and walks[aid]
  local mj = mines and mines[aid]
  local qsz = 0
  pcall(function() qsz = c.crafting_queue_size or 0 end)
  local out = {
    walking = wj ~= nil and wj.active == true,
    mining = mj ~= nil and mj.active == true,
    crafting = qsz > 0,
    crafting_queue_size = qsz,
  }
  if out.walking and c and c.valid then
    local p = c.position
    local d = math.sqrt((wj.tx - p.x)^2 + (wj.ty - p.y)^2)
    out.walk = {
      target = { x = MCP.round(wj.tx, 2), y = MCP.round(wj.ty, 2) },
      distance = MCP.round(d, 2),
      wp_idx = wj.wp_idx or 1,
      waypoints = (wj.waypoints and #wj.waypoints) or 1,
    }
  end
  if out.mining then
    out.mine = {
      target = mj.target_name,
      gained = mj.gained or 0,
      target_count = mj.target_count or 1,
      waiting_walk = mj.waiting_walk == true,
    }
  end
  return out
end

-- Precision mine target selection: checks bounding-box containment first, then closest center distance,
-- never returning the AI character itself or unminable entities.
local function is_single_building(e, c)
  if not e or not e.valid then return false end
  if c and c.valid and e.force == c.force then
    local t = e.type
    return t ~= "resource" and t ~= "tree" and t ~= "simple-entity"
  end
  return false
end

local function is_discrete_obstacle(e)
  if not e or not e.valid then return false end
  local t = e.type
  return t == "simple-entity" or t == "tree" or t == "fish"
end

local function can_mine_reach(c, target)
  local rd = 10
  pcall(function()
    if target.type == "resource" and c.resource_reach_distance then
      rd = c.resource_reach_distance
    else
      rd = c.reach_distance
    end
  end)
  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  local max_mine_dist = (target.type == "resource") and math.max(1.5, rd - 0.15) or (rd + 0.5)
  local engine_ok = nil
  pcall(function()
    if type(c.can_reach_entity) == "function" then
      engine_ok = c.can_reach_entity(target)
    end
  end)
  local reachable = (dist <= max_mine_dist) and (engine_ok ~= false)
  return reachable, dist, rd
end

local function is_zero_yield_entity(e)
  if not e or not e.valid then return false end
  if e.type == "resource" then return false end
  local zero = false
  pcall(function()
    local mp = e.prototype and e.prototype.mineable_properties
    if mp and mp.minable then
      local prods = mp.products
      if not prods or #prods == 0 then
        zero = true
      end
    end
  end)
  return zero
end

-- Fair-play tech-tree lookup: find which technology unlocks a locked recipe on the player's own force.
local function find_unlock_tech(force, recipe_name)
  if not force or type(recipe_name) ~= "string" or recipe_name == "" then return nil end
  local found = nil
  pcall(function()
    for tname, tech in pairs(force.technologies or {}) do
      local proto = tech.prototype
      local effs = proto and proto.effects
      if effs then
        for _, ef in pairs(effs) do
          if ef.type == "unlock-recipe" and ef.recipe == recipe_name then
            local missing_pre = {}
            for pname, pre in pairs(tech.prerequisites or {}) do
              if not pre.researched then
                missing_pre[#missing_pre + 1] = pname
              end
            end
            table.sort(missing_pre)
            found = {
              tech = tname,
              researched = tech.researched == true,
              prerequisites_met = (#missing_pre == 0),
              missing_prerequisites = (#missing_pre > 0) and MCP.arr(missing_pre) or nil,
            }
            return
          end
        end
      end
    end
  end)
  return found
end

local function find_entity_by_unit_number(s, c, un)
  if not un then return nil end
  local near = s.find_entities_filtered({ position = c.position, radius = 64 })
  for _, e in pairs(near) do
    if e.valid and e ~= c and e.unit_number == un then return e end
  end
  local all_own = s.find_entities_filtered({ force = c.force })
  for _, e in pairs(all_own) do
    if e.valid and e ~= c and e.unit_number == un then return e end
  end
  return nil
end

-- Fair-play charted enemy proximity check (never leaks unexplored fog-of-war).
local function find_nearby_charted_enemy(surface, force, x, y, radius)
  local best = nil
  local best_d = radius + 0.001
  pcall(function()
    local enemies = surface.find_entities_filtered({
      position = { x, y },
      radius = radius,
      force = "enemy",
      type = { "unit-spawner", "turret", "unit" },
    })
    for _, en in ipairs(enemies) do
      if en.valid and MCP.can_see(surface, force, en) then
        local dx, dy = en.position.x - x, en.position.y - y
        local d = math.sqrt(dx * dx + dy * dy)
        if d < best_d then
          best_d = d
          best = {
            name = en.name,
            type = en.type,
            position = MCP.P(en.position),
            distance = MCP.round(d, 1),
          }
        end
      end
    end
  end)
  return best
end

-- Inspect colliding entities / water tiles around the character when walking gets stuck (e.g. pipe wall corner).
local function scan_walk_blockers(surface, c, tx, ty)
  local blockers = {}
  local seen = {}
  pcall(function()
    local cp = c.position
    local dx, dy = (tx or cp.x) - cp.x, (ty or cp.y) - cp.y
    local dlen = math.sqrt(dx * dx + dy * dy)
    local ux, uy = 0, 0
    if dlen > 0.01 then ux, uy = dx / dlen, dy / dlen end
    local probe_x, probe_y = cp.x + ux * 0.9, cp.y + uy * 0.9
    local hits = surface.find_entities_filtered({
      position = { probe_x, probe_y },
      radius = 2.4,
    })
    local scored = {}
    for _, e in ipairs(hits) do
      if e.valid and e ~= c then
        local t = e.type
        if t ~= "resource" and t ~= "corpse" and t ~= "item-entity" and t ~= "particle-source"
          and t ~= "transport-belt" and t ~= "underground-belt" and t ~= "splitter"
          and t ~= "entity-ghost" and t ~= "tile-ghost" and t ~= "highlight-box"
        then
          local dist_p = math.sqrt((e.position.x - probe_x)^2 + (e.position.y - probe_y)^2)
          local dist_c = math.sqrt((e.position.x - cp.x)^2 + (e.position.y - cp.y)^2)
          if dist_c <= 3.0 then
            scored[#scored + 1] = { e = e, d = dist_p }
          end
        end
      end
    end
    table.sort(scored, function(a, b) return a.d < b.d end)
    for _, it in ipairs(scored) do
      if #blockers >= 6 then break end
      local e = it.e
      local key = e.unit_number or (e.name .. ":" .. tostring(MCP.round(e.position.x, 1)) .. "," .. tostring(MCP.round(e.position.y, 1)))
      if not seen[key] then
        seen[key] = true
        blockers[#blockers + 1] = {
          name = e.name,
          type = e.type,
          unit_number = e.unit_number,
          position = MCP.P(e.position),
          distance = MCP.round(math.sqrt((e.position.x - cp.x)^2 + (e.position.y - cp.y)^2), 2),
        }
      end
    end
    -- Also check if water tile lies directly ahead
    if dlen > 0.01 then
      local tile = surface.get_tile(math.floor(cp.x + ux * 1.2), math.floor(cp.y + uy * 1.2))
      if tile and tile.valid and tile.collides_with and tile.collides_with("player") then
        blockers[#blockers + 1] = {
          name = tile.name,
          type = "tile",
          position = { x = math.floor(cp.x + ux * 1.2), y = math.floor(cp.y + uy * 1.2) },
          distance = 1.2,
        }
      end
    end
  end)
  return blockers
end

-- Check whether an item is currently queued in the character's hand-crafting queue.
local function find_crafting_queue_match(c, item_name)
  local match = nil
  pcall(function()
    local q = c.crafting_queue or {}
    local recipes = c.force.recipes
    for idx, qi in ipairs(q) do
      if qi.recipe == item_name then
        match = { index = idx, recipe = qi.recipe, count = qi.count or 1 }
        break
      end
      local fr = recipes and recipes[qi.recipe]
      if fr and fr.products then
        for _, prod in pairs(fr.products) do
          if prod.type == "item" and prod.name == item_name then
            match = { index = idx, recipe = qi.recipe, count = qi.count or 1 }
            break
          end
        end
        if match then break end
      end
    end
  end)
  return match
end

local function point_to_seg_dist(px, py, ax, ay, bx, by)
  local abx, aby = bx - ax, by - ay
  local l2 = abx * abx + aby * aby
  if l2 <= 1e-9 then
    return math.sqrt((px - ax)^2 + (py - ay)^2)
  end
  local t = ((px - ax) * abx + (py - ay) * aby) / l2
  if t < 0 then t = 0 elseif t > 1 then t = 1 end
  local cx, cy = ax + t * abx, ay + t * aby
  return math.sqrt((px - cx)^2 + (py - cy)^2)
end

local function find_mine_target(s, c, tx, ty, req_name, exact_radius)
  local r = tonumber(exact_radius) or 1.5
  if r < 0.1 then r = 0.1 elseif r > 4.0 then r = 4.0 end
  local hits = s.find_entities_filtered({ position = { tx, ty }, radius = r })
  local best = nil
  local best_inside = false
  local best_d2 = math.huge
  for _, e in pairs(hits) do
    if e.valid and e ~= c then
      local minable = false
      pcall(function()
        minable = e.prototype and e.prototype.mineable_properties and e.prototype.mineable_properties.minable == true
      end)
      if minable and (not req_name or req_name == "" or e.name == req_name) then
        local inside = false
        pcall(function()
          local bb = e.bounding_box
          if bb then
            inside = (tx >= bb.left_top.x - 0.05 and tx <= bb.right_bottom.x + 0.05
              and ty >= bb.left_top.y - 0.05 and ty <= bb.right_bottom.y + 0.05)
          end
        end)
        local dx = e.position.x - tx
        local dy = e.position.y - ty
        local d2 = dx * dx + dy * dy
        if (inside and not best_inside) or (inside == best_inside and d2 < best_d2) then
          best = e
          best_inside = inside
          best_d2 = d2
        end
      end
    end
  end
  return best
end

local function find_exact_entity(s, c, un, tx, ty, req_name)
  if un ~= nil then
    return find_entity_by_unit_number(s, c, un)
  end
  if tx ~= nil and ty ~= nil then
    return find_mine_target(s, c, tx, ty, req_name, 0.35)
  end
  return nil
end

-- ==================== NATIVE FACTORIO PATHFINDER + 60-HZ WAYPOINT PILOT + LIVE HUD + BG JOBS ====================
__factorio_mcp_tick_fn = function(ev)
  local agents = storage and storage.__factorio_mcp_agents
  local walks = storage and storage.__factorio_mcp_walks
  local mines = storage and storage.__factorio_mcp_mines

  if walks and next(walks) then
    for aid, job in pairs(walks) do
      local rec = agents and agents[aid]
      local c = rec and rec.entity
      if not c or not c.valid then
        if rec then clear_path_fx(rec) end
        walks[aid] = nil
      elseif job.active then
        local function abort_walk(reason)
          c.walking_state = { walking = false }
          job.active = false
          job.aborted_reason = reason
          job.end_tick = ev.tick
          if not job.commute_recorded then
            job.commute_recorded = true
            MCP.record_walk_commute(rec, job.sx, job.sy, c.position.x, c.position.y, job.start_tick or ev.tick, ev.tick, nil)
          end
          clear_path_fx(rec)
          if rec.hud then
            if rec.hud.state == "working" then rec.hud.state = "thinking" end
            rec.hud.auto_text = ""
            rec.hud.busy_until_tick = 0
            rec.hud.icon = nil
            if rec.hud.text_is_action then
              rec.hud.text = ""
              rec.hud.text_expire_tick = 0
              rec.hud.text_is_action = false
            end
          end
          update_hud_render(rec, ev.tick)
        end

        local cur_hp = nil
        pcall(function() cur_hp = c.health end)
        if job.abort_on_damage ~= false and cur_hp and job.start_hp and cur_hp < (job.start_hp - 0.5) then
          job.damage_taken = MCP.round(job.start_hp - cur_hp, 1)
          local en = find_nearby_charted_enemy(c.surface, c.force, c.position.x, c.position.y, 32)
          if en then job.nearest_enemy = en end
          rec.under_attack_tick = ev.tick
          rec.last_damage_taken = job.damage_taken
          rec.last_attacker = en
          rec.last_hp = cur_hp
          abort_walk("took_damage")
          -- Fair-play immediate footstep evasion away from visible attacker instead of freezing in spitter acid
          if rec.auto_evade ~= false and en and en.position then
            local p = c.position
            local sp = c.force.get_spawn_position(c.surface)
            local rdx, rdy = p.x - en.position.x, p.y - en.position.y
            local rlen = math.sqrt(rdx * rdx + rdy * rdy)
            if rlen > 0.1 then
              rdx, rdy = rdx / rlen, rdy / rlen
              local sdx, sdy = sp.x - p.x, sp.y - p.y
              local slen = math.sqrt(sdx * sdx + sdy * sdy)
              if slen > 1.0 then
                rdx = rdx * 0.72 + (sdx / slen) * 0.28
                rdy = rdy * 0.72 + (sdy / slen) * 0.28
                local nlen = math.sqrt(rdx * rdx + rdy * rdy)
                if nlen > 0.05 then rdx, rdy = rdx / nlen, rdy / nlen end
              end
              rec.combat_evade = {
                tx = p.x + rdx * 26.0,
                ty = p.y + rdy * 26.0,
                ex = en.position.x,
                ey = en.position.y,
                start_tick = ev.tick,
                expire_tick = ev.tick + 150,
              }
            end
          end
        elseif ev.tick >= (job.expire_tick or (ev.tick + 1)) then
          job.timed_out = true
          abort_walk("timed_out")
        else
          local p = c.position
          -- Check direct arrival at final destination every single tick (60 Hz -> zero overshoot!)
          local fdx, fdy = job.tx - p.x, job.ty - p.y
          local fdist = math.sqrt(fdx * fdx + fdy * fdy)
          local last_wp = (job.waypoints and #job.waypoints > 0) and job.waypoints[#job.waypoints] or nil
          local arrived_at_belt_safe_goal = false
          if job.step_off_belt ~= false and job.tight_wps == true and last_wp and fdist <= math.max(job.stop_dist + 1.2, 2.6) then
            local lw_d = math.sqrt((last_wp.x - p.x)^2 + (last_wp.y - p.y)^2)
            if lw_d <= 0.55 and find_belt_under(c.surface, p.x, p.y, 0.36) == nil and find_belt_under(c.surface, job.tx, job.ty, 0.36) ~= nil then
              arrived_at_belt_safe_goal = true
            end
          end
          local need_step_off = false
          if job.step_off_target or fdist <= job.stop_dist or arrived_at_belt_safe_goal then
            if job.step_off_belt ~= false and (job.step_off_ticks or 0) < 75 then
              local belt_now = find_belt_under(c.surface, p.x, p.y, 0.36)
              if belt_now then
                if not job.step_off_target or ((job.step_off_ticks or 0) % 20 == 0) then
                  job.step_off_target = find_nearest_off_belt_spot(c.surface, c, p.x, p.y, job.tx, job.ty, 3.2, belt_now)
                end
                if job.step_off_target then
                  need_step_off = true
                  job.step_off_ticks = (job.step_off_ticks or 0) + 1
                  job.stepped_off_belt = true
                  local sdx, sdy = job.step_off_target.x - p.x, job.step_off_target.y - p.y
                  local sdir = dir_8way_belt_comp(c, sdx, sdy, 0)
                  c.walking_state = { walking = true, direction = sdir }
                end
              end
            end
            if not need_step_off then
              c.walking_state = { walking = false }
              job.active = false
              job.arrived = true
              job.step_off_target = nil
              job.final_dist = fdist
              job.end_tick = ev.tick
              if not job.commute_recorded then
                job.commute_recorded = true
                MCP.record_walk_commute(rec, job.sx, job.sy, p.x, p.y, job.start_tick or ev.tick, ev.tick, job.path_length)
              end
              clear_path_fx(rec)
              if rec.hud then
                if rec.hud.state == "working" then rec.hud.state = "thinking" end
                rec.hud.auto_text = ""
                rec.hud.busy_until_tick = 0
                rec.hud.icon = nil
                if rec.hud.text_is_action then
                  rec.hud.text = ""
                  rec.hud.text_expire_tick = 0
                  rec.hud.text_is_action = false
                end
              end
              update_hud_render(rec, ev.tick)
            end
          else
            -- Off-course excursion & divergence brakes (every 15 ticks): prevents wandering into wilderness/nests
            local aborted = false
            if job.steer_offset and job.steer_offset ~= 0 and job.steer_offset_expire_tick and ev.tick >= job.steer_offset_expire_tick then
              job.steer_offset = 0
            end
            if not job.best_dist or fdist < job.best_dist then
              job.best_dist = fdist
            end
            if ev.tick % 15 == 0 then
              if job.steer_offset and job.steer_offset ~= 0 and fdist > (job.best_dist + 10.0) then
                job.steer_offset = 0
              end
              if job.max_excursion and job.max_excursion > 0 and job.sx and job.sy then
                local exc = point_to_seg_dist(p.x, p.y, job.sx, job.sy, job.tx, job.ty)
                if exc > job.max_excursion then
                  job.excursion = MCP.round(exc, 2)
                  abort_walk("off_course_brake")
                  aborted = true
                end
              end
              if not aborted and job.max_diverge and job.max_diverge > 0 and fdist > (job.best_dist + job.max_diverge) then
                job.excursion = MCP.round(fdist - job.best_dist, 2)
                abort_walk("diverging_from_target")
                aborted = true
              end
            end
            -- Runtime charted-enemy proximity brake (every 10 ticks, fair-play visible only):
            -- stops the AI Engineer well outside biter aggro range before walking into nests/worms/swarms.
            -- Never blocks retreating away from an enemy (requires moving strictly closer than start distance).
            if not aborted and ev.tick % 10 == 0 and job.avoid_enemy_detour ~= false then
              local en = find_nearby_charted_enemy(c.surface, c.force, p.x, p.y, 30)
              if en and en.position then
                local ex, ey = en.position.x, en.position.y
                local d_now = en.distance or math.sqrt((ex - p.x)^2 + (ey - p.y)^2)
                local d_start = math.sqrt((ex - (job.sx or p.x))^2 + (ey - (job.sy or p.y))^2)
                local danger_r = (en.type == "unit-spawner" or en.type == "turret") and 26.0 or 24.0
                if d_now <= danger_r and d_now < (d_start - 1.5) then
                  job.nearest_enemy = en
                  abort_walk("enemy_proximity_brake")
                  aborted = true
                end
              end
            end
            -- Background stuck watchdog (every 30 ticks): catches pipe-corner / solid-wall traps
            if not aborted and ev.tick % 30 == 0 then
              if not job.anchor_x then
                job.anchor_x, job.anchor_y, job.anchor_tick = p.x, p.y, ev.tick
              else
                local ad = math.sqrt((p.x - job.anchor_x)^2 + (p.y - job.anchor_y)^2)
                if ad >= 0.85 then
                  job.anchor_x, job.anchor_y, job.anchor_tick = p.x, p.y, ev.tick
                elseif (ev.tick - (job.anchor_tick or ev.tick)) >= (job.stuck_timeout_ticks or 330) then
                  abort_walk("stuck_blocked")
                  aborted = true
                end
              end
            end
            if not aborted then
              -- Advance through native waypoints cleanly & trim passed path segments
              local wps = job.waypoints
              local prev_idx = job.wp_idx or 1
              local idx = prev_idx
              while wps and idx < #wps do
                local wp = wps[idx]
                local wdx, wdy = wp.x - p.x, wp.y - p.y
                local wp_r2 = (job.tight_wps == true) and 0.64 or 1.69
                local passed_plane = false
                if not job.tight_wps then
                  local nxt = wps[idx + 1]
                  local sx, sy = nxt.x - wp.x, nxt.y - wp.y
                  local slen2 = sx * sx + sy * sy
                  if slen2 > 0.04 and (wdx * wdx + wdy * wdy) <= 4.0 then
                    -- If character already crossed past wp along the segment toward nxt, advance smoothly without backtracking
                    if ((p.x - wp.x) * sx + (p.y - wp.y) * sy) >= 0 then
                      passed_plane = true
                    end
                  end
                end
                if (wdx * wdx + wdy * wdy) <= wp_r2 or passed_plane then
                  idx = idx + 1
                else
                  break
                end
              end
              job.wp_idx = idx
              local tgt = (wps and wps[idx]) or { x = job.tx, y = job.ty }
              if idx ~= prev_idx then
                trim_path_fx(rec, idx, tgt)
              end
              local dx, dy = tgt.x - p.x, tgt.y - p.y
              local dir = (job.step_off_belt ~= false)
                and dir_8way_belt_comp(c, dx, dy, job.steer_offset or 0)
                or dir_8way(dx, dy, job.steer_offset or 0)
              c.walking_state = { walking = true, direction = dir }
              if ev.tick % 30 == 0 then
                chart_around_agent(c)
              end
            end
          end
        end
      end
    end
  end

  -- Fair-play combat self-preservation evasion reflex (10 Hz damage watch, 60 Hz footstep retreat):
  -- prevents the AI Engineer from standing still in spitter acid for 25s while read-only tools run.
  -- 100% fair play: uses only visible enemies (MCP.can_see) and real c.walking_state footsteps.
  if agents and next(agents) then
    for aid, rec in pairs(agents) do
      local c = rec and rec.entity
      if c and c.valid then
        local wj = walks and walks[aid]
        local busy_walk = (wj ~= nil and wj.active == true)
        if ev.tick % 10 == 0 then
          local cur_hp = nil
          pcall(function() cur_hp = c.health end)
          if cur_hp then
            if rec.last_hp and cur_hp < (rec.last_hp - 0.5) then
              local dmg = MCP.round(rec.last_hp - cur_hp, 1)
              rec.under_attack_tick = ev.tick
              rec.last_damage_taken = dmg
              local p = c.position
              local en = find_nearby_charted_enemy(c.surface, c.force, p.x, p.y, 32)
              if en then rec.last_attacker = en end
              if not busy_walk and rec.auto_evade ~= false and en and en.position then
                local mj = mines and mines[aid]
                if mj and mj.active then
                  pcall(function() c.mining_state = { mining = false } end)
                  mj.active = false
                end
                local sp = c.force.get_spawn_position(c.surface)
                local edx, edy = p.x - en.position.x, p.y - en.position.y
                local elen = math.sqrt(edx * edx + edy * edy)
                if elen > 0.1 then
                  local rdx, rdy = edx / elen, edy / elen
                  local sdx, sdy = sp.x - p.x, sp.y - p.y
                  local slen = math.sqrt(sdx * sdx + sdy * sdy)
                  if slen > 1.0 then
                    rdx = rdx * 0.72 + (sdx / slen) * 0.28
                    rdy = rdy * 0.72 + (sdy / slen) * 0.28
                  end
                  local rlen = math.sqrt(rdx * rdx + rdy * rdy)
                  if rlen > 0.05 then
                    rdx, rdy = rdx / rlen, rdy / rlen
                    rec.combat_evade = {
                      tx = p.x + rdx * 26.0,
                      ty = p.y + rdy * 26.0,
                      ex = en.position.x,
                      ey = en.position.y,
                      start_tick = ev.tick,
                      expire_tick = ev.tick + 150,
                    }
                  end
                end
              end
            end
            rec.last_hp = cur_hp
          end
        end
        if rec.combat_evade then
          if busy_walk then
            rec.combat_evade = nil
          else
            local evd = rec.combat_evade
            local p = c.position
            local rem = math.sqrt((evd.tx - p.x)^2 + (evd.ty - p.y)^2)
            local far_from_en = evd.ex and evd.ey and (math.sqrt((p.x - evd.ex)^2 + (p.y - evd.ey)^2) >= 28.0)
            if rem <= 1.5 or far_from_en or ev.tick >= (evd.expire_tick or 0) then
              c.walking_state = { walking = false }
              rec.combat_evade = nil
            else
              local edir = dir_8way_belt_comp(c, evd.tx - p.x, evd.ty - p.y, 0)
              c.walking_state = { walking = true, direction = edir }
            end
          end
        end
      end
    end
  end

  -- Fair-play idle anti-belt-sweep reflex (60 Hz while stepping off, 10 Hz belt check while standing still):
  -- prevents belts under the AI Engineer's feet from carrying it away while thinking, crafting, or after placing belts.
  if agents and next(agents) then
    for aid, rec in pairs(agents) do
      local c = rec and rec.entity
      if c and c.valid and rec.step_off_belt ~= false and rec.combat_evade == nil then
        local wj = walks and walks[aid]
        local mj = mines and mines[aid]
        local busy_walk = (wj ~= nil and wj.active == true)
        local busy_mine = (mj ~= nil and mj.active == true)
        if not busy_mine then
          pcall(function() busy_mine = (c.mining_state and c.mining_state.mining == true) end)
        end
        if busy_walk or busy_mine then
          rec.belt_escape = nil
        else
          local p = c.position
          if rec.belt_escape then
            local esc = rec.belt_escape
            local on_b = find_belt_under(c.surface, p.x, p.y, 0.40)
            local ed = math.sqrt((esc.tx - p.x)^2 + (esc.ty - p.y)^2)
            if (not on_b and ed <= 0.45) or (not on_b and (ev.tick - (esc.start_tick or ev.tick)) >= 6) or ev.tick >= (esc.expire_tick or 0) then
              c.walking_state = { walking = false }
              if on_b and ev.tick >= (esc.expire_tick or 0) then
                rec.belt_escape_cooldown_until = ev.tick + 180
              end
              rec.belt_escape = nil
            else
              local sdir = dir_8way_belt_comp(c, esc.tx - p.x, esc.ty - p.y, 0)
              c.walking_state = { walking = true, direction = sdir }
            end
          elseif ev.tick % 6 == 0 and ev.tick >= (rec.belt_escape_cooldown_until or 0) then
            local b = find_belt_under(c.surface, p.x, p.y, 0.36)
            if b then
              local spot = find_nearest_off_belt_spot(c.surface, c, p.x, p.y, nil, nil, 3.2, b)
              if spot then
                rec.belt_escape = { tx = spot.x, ty = spot.y, start_tick = ev.tick, expire_tick = ev.tick + 75 }
                local sdir = dir_8way_belt_comp(c, spot.x - p.x, spot.y - p.y, 0)
                c.walking_state = { walking = true, direction = sdir }
              else
                rec.belt_escape_cooldown_until = ev.tick + 180
              end
            end
          end
        end
      end
    end
  end

  -- Background mining jobs + craft completion trigger tracking + HUD refresh at 4 Hz
  if ev.tick % 15 == 0 then
    if mines and next(mines) then
      for aid, mjob in pairs(mines) do
        local rec = agents and agents[aid]
        local c = rec and rec.entity
        if not c or not c.valid then
          mines[aid] = nil
        elseif mjob.active then
          if ev.tick >= (mjob.expire_tick or (ev.tick + 1)) then
            c.mining_state = { mining = false }
            mjob.active = false
            mjob.timed_out = true
            set_hud(rec, { state = "thinking", clear_icon = true })
          elseif mjob.waiting_walk then
            local wj = walks and walks[aid]
            if not wj or not wj.active then
              mjob.waiting_walk = false
              mjob.start_total = inv_total_count(c)
              mjob.last_total = mjob.start_total
            end
          else
            local cur_tot = inv_total_count(c)
            local step_gain = cur_tot - (mjob.last_total or cur_tot)
            if step_gain > 0 then
              mjob.gained = (mjob.gained or 0) + step_gain
              record_fair_play_trigger(c, "mine", mjob.target_name or "", step_gain, true)
            end
            mjob.last_total = cur_tot
            if (mjob.gained or 0) >= (mjob.target_count or 1) then
              c.mining_state = { mining = false }
              mjob.active = false
              mjob.completed = true
              set_hud(rec, { state = "thinking", clear_icon = true })
            else
              local still_mining = false
              pcall(function() still_mining = c.mining_state.mining end)
              if not still_mining then
                local picked = nil
                if mjob.single_entity then
                  picked = find_exact_entity(c.surface, c, mjob.target_unit_number, mjob.tx, mjob.ty, mjob.target_name)
                  if not picked then
                    -- Target entity was mined: stop immediately without touching neighbors!
                    c.mining_state = { mining = false }
                    mjob.active = false
                    mjob.completed = true
                    set_hud(rec, { state = "thinking", clear_icon = true })
                  end
                else
                  picked = find_mine_target(c.surface, c, mjob.tx, mjob.ty, mjob.target_name, mjob.search_radius or 1.5)
                end
                if picked and mjob.active then
                  local rd = 10
                  pcall(function()
                    if picked.type == "resource" and c.resource_reach_distance then
                      rd = c.resource_reach_distance
                    else
                      rd = c.reach_distance
                    end
                  end)
                  local max_d = (picked.type == "resource") and math.max(1.5, rd - 0.15) or (rd + 0.5)
                  local dist = math.sqrt((picked.position.x - c.position.x)^2 + (picked.position.y - c.position.y)^2)
                  if dist <= max_d then
                    c.walking_state = { walking = false }
                    c.selected = picked
                    c.mining_state = { mining = true, position = picked.position }
                    mjob.target_name = picked.name
                    still_mining = true
                  end
                end
              end
              if mjob.active then
                if not still_mining then
                  mjob.idle_polls = (mjob.idle_polls or 0) + 1
                  if mjob.idle_polls >= 4 then
                    c.mining_state = { mining = false }
                    mjob.active = false
                    mjob.depleted = true
                    set_hud(rec, { state = "thinking", clear_icon = true })
                  end
                else
                  mjob.idle_polls = 0
                  set_hud(rec, {
                    state = "working",
                    auto_text = string.format("采集 %s (%d/%d)", tostring(mjob.target_name or "资源"), mjob.gained or 0, mjob.target_count or 1),
                    icon = "item/burner-mining-drill",
                    hold_secs = 2.0,
                  })
                end
              end
            end
          end
        end
      end
    end

    -- 60Hz fair-play combat safety guard for active `ai_shoot` jobs (instant low-HP stop & moving target tracking)
    local shoots = storage and storage.__factorio_mcp_shoots
    if shoots and next(shoots) then
      for aid, sj in pairs(shoots) do
        if sj and sj.active then
          pcall(function()
            local rec = agents and agents[aid]
            local c = rec and rec.entity
            if not c or not c.valid then
              shoots[aid] = nil
            elseif c.health <= (sj.retreat_hp or 0) then
              sj.active = false
              sj.stopped_reason = "low_hp_retreat"
              c.shooting_state = { state = defines.shooting.not_shooting }
            elseif ev.tick >= (sj.end_tick or 0) then
              sj.active = false
              sj.stopped_reason = "duration_complete"
              c.shooting_state = { state = defines.shooting.not_shooting }
            else
              local te = sj.target_ent
              if te ~= nil then
                if te.valid then
                  sj.tx, sj.ty = te.position.x, te.position.y
                  c.selected = te
                elseif sj.until_dead and not sj.auto_retarget then
                  sj.active = false
                  sj.stopped_reason = "target_destroyed"
                  c.shooting_state = { state = defines.shooting.not_shooting }
                  return
                end
              end
              c.shooting_state = { state = sj.shoot_mode, position = { x = sj.tx, y = sj.ty } }
            end
          end)
        end
      end
    end

    -- Refresh compact overhead HUD + overnight broadcast camera tracking at 4 Hz
    if agents then
      for aid, rec in pairs(agents) do
        if rec and rec.entity and rec.entity.valid then
          rec.agent_id = aid
          sync_craft_completions(aid, rec.entity, true)
          update_hud_render(rec, ev.tick)
        end
      end
    end
    local cams = storage and storage.__factorio_mcp_camera
    if cams and next(cams) then
      for pidx, cam in pairs(cams) do
        if cam and cam.active then
          local pl = game.get_player(pidx)
          local rec = agents and agents[cam.agent_id or "ai"]
          local c = rec and rec.entity
          if pl and pl.valid and pl.connected and c and c.valid then
            pcall(function()
              if pl.centered_on ~= c then
                if pl.controller_type ~= defines.controllers.remote then
                  pl.set_controller({ type = defines.controllers.remote, position = c.position, surface = c.surface })
                end
                pl.centered_on = c
              end
            end)
          end
        end
      end
    end
  end
end

ensure_tick_pilot = function()
  if __factorio_mcp_tick_ver == 4 then return end
  if not __factorio_mcp_tick_hooked then
    __factorio_mcp_prev_tick = script.get_event_handler(defines.events.on_tick)
    __factorio_mcp_tick_hooked = true
  end
  __factorio_mcp_tick_ver = 4
  local prev = __factorio_mcp_prev_tick
  script.on_event(defines.events.on_tick, function(ev)
    if prev then pcall(prev, ev) end
    if type(__factorio_mcp_tick_fn) == "function" then
      pcall(__factorio_mcp_tick_fn, ev)
    end
  end)
  -- Register convenient in-game `/follow-ai [on|off|zoom]` command for overnight livestream camera tracking!
  if commands and type(commands.add_command) == "function" then
    pcall(function()
      if not (commands.commands and commands.commands["follow-ai"]) then
        commands.add_command(
          "follow-ai",
          "Toggle smooth camera tracking of the AI Engineer (/follow-ai [on|off|zoom])",
          function(cmd)
            local pl = cmd.player_index and game.get_player(cmd.player_index)
            if not pl or not pl.valid then return end
            storage.__factorio_mcp_camera = storage.__factorio_mcp_camera or {}
            local cur = storage.__factorio_mcp_camera[pl.index]
            local param = cmd.parameter and cmd.parameter:lower():gsub("^%s+", ""):gsub("%s+$", "") or ""
            local enable
            if param == "off" or param == "stop" or param == "0" then
              enable = false
            elseif param == "on" or param == "1" then
              enable = true
            else
              enable = not (cur and cur.active)
            end
            local zoom_val = tonumber(param)
            if zoom_val and zoom_val >= 0.2 and zoom_val <= 4.0 then enable = true end
            local agents_tbl = storage.__factorio_mcp_agents or {}
            local rec = agents_tbl["ai"]
            if not rec then
              for _, r in pairs(agents_tbl) do if r and r.entity and r.entity.valid then rec = r break end end
            end
            if enable and rec and rec.entity and rec.entity.valid then
              storage.__factorio_mcp_camera[pl.index] = { active = true, agent_id = rec.agent_id or "ai" }
              pcall(function()
                if pl.controller_type ~= defines.controllers.remote then
                  pl.set_controller({ type = defines.controllers.remote, position = rec.entity.position, surface = rec.entity.surface })
                end
                pl.centered_on = rec.entity
                if zoom_val and zoom_val >= 0.2 and zoom_val <= 4.0 then pl.zoom = zoom_val end
              end)
              pl.print("[factorio-mcp] 镜头自动跟随已开启：锁定 AI 工程师（输入 /follow-ai off 解除）")
            else
              storage.__factorio_mcp_camera[pl.index] = { active = false }
              pcall(function() pl.centered_on = nil end)
              pl.print("[factorio-mcp] 镜头自动跟随已关闭")
            end
          end
        )
      end
    end)
  end
end

-- ==================== SPAWN / DISMISS ====================
if action == "spawn" then
  local existing = get_record()
  local handed_over = {}

  local function do_handover(c)
    local pl = MCP.player(args, true)
    if not pl or not pl.valid then return end
    local pinv = pl.get_main_inventory()
    local ainv = c.get_main_inventory()
    if not (pinv and pinv.valid and ainv and ainv.valid) then return end
    if args.handover_from_player == true then
      for _, it in pairs(pinv.get_contents()) do
        local spec = { name = it.name, count = it.count, quality = it.quality or "normal" }
        local ins = ainv.insert(spec)
        if ins > 0 then
          pinv.remove({ name = it.name, count = ins, quality = it.quality or "normal" })
          handed_over[it.name] = (handed_over[it.name] or 0) + ins
        end
      end
    elseif type(args.handover_items) == "table" then
      for iname, req_cnt in pairs(args.handover_items) do
        local n = math.floor(tonumber(req_cnt) or 0)
        if n > 0 then
          local have = pinv.get_item_count(iname)
          local take = math.min(have, n)
          if take > 0 then
            local ins = ainv.insert({ name = iname, count = take })
            if ins > 0 then
              pinv.remove({ name = iname, count = ins })
              handed_over[iname] = (handed_over[iname] or 0) + ins
            end
          end
        end
      end
    end
  end

  if existing then
    do_handover(existing.entity)
    local out = agent_info(existing)
    out.already_existed = true
    out.handed_over = handed_over
    return out
  end

  local surface = MCP.surface(args)
  local force = MCP.force(args)
  local pl = MCP.player(args, true)
  local explicit_pos = false
  local target_pos = args.position
  if target_pos then
    explicit_pos = true
  elseif args.x ~= nil and args.y ~= nil then
    target_pos = { x = tonumber(args.x), y = tonumber(args.y) }
    explicit_pos = true
  end

  local force_spawn = { x = 0, y = 0 }
  pcall(function()
    local fs = force.get_spawn_position(surface)
    if fs then force_spawn = { x = fs.x, y = fs.y } end
  end)

  local spawn_safety_note = nil
  if not explicit_pos then
    -- Only default near the human player when they have an actual physical character body (NEVER Remote View camera
    -- hovering over a biter nest where the AI just died!) and no charted enemies are nearby.
    local use_player_pos = false
    if pl and pl.valid and pl.surface.index == surface.index then
      local is_body = false
      pcall(function() is_body = (pl.controller_type == defines.controllers.character) and (pl.character ~= nil) end)
      if is_body then
        local cand_x, cand_y = pl.position.x + 2, pl.position.y
        if not find_nearby_charted_enemy(surface, force, cand_x, cand_y, 35) then
          target_pos = { x = cand_x, y = cand_y }
          use_player_pos = true
        else
          spawn_safety_note = "player_pos_near_enemies_fell_back_to_base_spawn"
        end
      end
    end
    if not use_player_pos then
      target_pos = force_spawn
      -- Verify default base spawn itself is safe from charted enemies; if not, search expanding ring
      if find_nearby_charted_enemy(surface, force, target_pos.x, target_pos.y, 32) then
        local found_safe = nil
        for _, rad in ipairs({ 20, 36, 52 }) do
          for a = 0, 7 do
            local ang = a * (math.pi / 4)
            local cx = target_pos.x + math.cos(ang) * rad
            local cy = target_pos.y + math.sin(ang) * rad
            if MCP.is_charted(surface, force, cx, cy)
              and not find_nearby_charted_enemy(surface, force, cx, cy, 32)
            then
              local sp = surface.find_non_colliding_position("character", { cx, cy }, 10, 0.5)
              if sp then
                found_safe = sp
                break
              end
            end
          end
          if found_safe then break end
        end
        if found_safe then
          target_pos = { x = found_safe.x, y = found_safe.y }
          spawn_safety_note = "shifted_away_from_enemies"
        end
      end
    end
  elseif args.allow_unsafe ~= true then
    local near_en = find_nearby_charted_enemy(surface, force, target_pos.x or target_pos[1], target_pos.y or target_pos[2], 24)
    if near_en then
      return {
        ok = false,
        spawned = false,
        reason = "unsafe_enemy_proximity",
        requested_position = MCP.P(target_pos),
        nearest_enemy = near_en,
        safe_spawn_position = MCP.P(force_spawn),
        hint = "Requested spawn is within 24 tiles of charted enemies; omit coordinates for safe base spawn or pass allow_unsafe=true to override.",
      }
    end
  end

  local safe_pos = surface.find_non_colliding_position("character", target_pos, 24, 0.5)
  if not safe_pos then MCP.err("no free space to spawn AI Engineer near requested position") end
  if not explicit_pos then
    local sb = find_belt_under(surface, safe_pos.x, safe_pos.y, 0.40)
    if sb then
      local off = find_nearest_off_belt_spot(surface, nil, safe_pos.x, safe_pos.y, safe_pos.x, safe_pos.y, 3.2, sb)
      if off then safe_pos = off end
    end
  end

  local c = surface.create_entity({
    name = "character",
    position = safe_pos,
    force = force,
  })
  if not c or not c.valid then MCP.err("failed to spawn AI Engineer character") end

  local col = args.color or { r = 0.2, g = 0.88, b = 1.0, a = 1.0 }
  pcall(function() c.color = col end)
  local rec = {
    agent_id = agent_id,
    entity = c,
    name = args.name or "AI 工程师",
    color = col,
  }
  storage.__factorio_mcp_agents[agent_id] = rec
  attach_fx(rec, col)
  ensure_tick_pilot()
  if args.hud then
    set_hud(rec, { state = "thinking", text = args.hud })
  end
  chart_around_agent(c)
  do_handover(c)

  local out = agent_info(rec)
  out.spawned = true
  out.handed_over = handed_over
  out.spawn_safety_note = spawn_safety_note
  return out
end

if action == "dismiss" then
  local rec = get_record()
  if not rec then return { ok = true, dismissed = false, note = "agent not active" } end
  local c = rec.entity
  local returned = {}
  local pl = MCP.player(args, true)
  if pl and pl.valid then
    local pinv = pl.get_main_inventory()
    local ainv = c.get_main_inventory()
    if pinv and pinv.valid and ainv and ainv.valid then
      for _, it in pairs(ainv.get_contents()) do
        local ins = pinv.insert({ name = it.name, count = it.count, quality = it.quality or "normal" })
        if ins > 0 then
          ainv.remove({ name = it.name, count = ins, quality = it.quality or "normal" })
          returned[it.name] = (returned[it.name] or 0) + ins
        end
      end
    end
  end
  destroy_fx(rec)
  c.destroy()
  storage.__factorio_mcp_agents[agent_id] = nil
  if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
  if storage.__factorio_mcp_mines then storage.__factorio_mcp_mines[agent_id] = nil end
  if storage.__factorio_mcp_crafts then storage.__factorio_mcp_crafts[agent_id] = nil end
  return { ok = true, dismissed = true, agent_id = agent_id, returned_to_player = returned }
end

-- ==================== STATUS ====================
if action == "status" then
  local rec = get_record()
  if not rec then
    return { active = false, agent_id = agent_id }
  end
  rec.agent_id = agent_id
  ensure_tick_pilot()
  update_hud_render(rec, game.tick)
  local info = agent_info(rec)
  info.active = true
  return info
end

-- ==================== CAMERA FOLLOW (OVERNIGHT BROADCAST MODE) ====================
if action == "camera" then
  local rec = get_record()
  ensure_tick_pilot()
  local follow = args.follow ~= false
  local zoom_val = tonumber(args.zoom)
  storage.__factorio_mcp_camera = storage.__factorio_mcp_camera or {}
  local targets = {}
  local pl_arg = MCP.player(args, true)
  if pl_arg and pl_arg.valid then
    targets[#targets + 1] = pl_arg
  else
    for _, p in pairs(game.connected_players or {}) do
      if p.valid then targets[#targets + 1] = p end
    end
  end
  local updated = {}
  for _, pl in ipairs(targets) do
    if follow and rec and rec.entity and rec.entity.valid then
      storage.__factorio_mcp_camera[pl.index] = { active = true, agent_id = agent_id }
      pcall(function()
        if pl.controller_type ~= defines.controllers.remote then
          pl.set_controller({ type = defines.controllers.remote, position = rec.entity.position, surface = rec.entity.surface })
        end
        pl.centered_on = rec.entity
        if zoom_val and zoom_val >= 0.2 and zoom_val <= 4.0 then pl.zoom = zoom_val end
      end)
      updated[#updated + 1] = { player = pl.name, following = true }
    else
      storage.__factorio_mcp_camera[pl.index] = { active = false }
      pcall(function() pl.centered_on = nil end)
      updated[#updated + 1] = { player = pl.name, following = false }
    end
  end
  return {
    ok = true,
    follow = follow,
    agent_id = agent_id,
    agent_active = rec ~= nil,
    players = MCP.arr(updated),
    chat_command = "/follow-ai [on|off|zoom]",
  }
end

-- ==================== HUD STATUS ====================
if action == "hud" then
  local rec = get_record()
  if not rec then
    return { ok = false, active = false, agent_id = agent_id, reason = "agent_not_spawned" }
  end
  rec.agent_id = agent_id
  ensure_tick_pilot()
  local snap = set_hud(rec, {
    state = args.state,
    text = args.text,
    icon = args.icon,
    ttl_secs = args.ttl_secs,
    hold_secs = args.hold_secs,
    clear = args.clear,
  })
  return { ok = true, active = true, agent_id = agent_id, hud = snap }
end

-- ==================== NATIVE FACTORIO PATHFINDER ====================

if action == "path_request" then
  local rec, c = require_agent()
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if tx == nil or ty == nil then MCP.err("path_request requires numeric x and y") end
  local rad = math.max(1.0, tonumber(args.radius) or 1.5)
  local avoid_belts = (args.avoid_belts == true)

  storage.__factorio_mcp_paths = storage.__factorio_mcp_paths or {}
  __factorio_mcp_path_fn = function(ev)
    local tbl = storage.__factorio_mcp_paths
    if not tbl or not tbl[ev.id] then return end
    local meta = tbl[ev.id]
    local min_d2 = (meta.tight_wps == true) and 1.0 or 2.25
    local pts = {}
    if ev.path then
      local last_x, last_y = nil, nil
      if meta.prepend_start then
        pts[#pts + 1] = meta.prepend_start
        last_x, last_y = meta.prepend_start.x, meta.prepend_start.y
      end
      for i = 1, #ev.path do
        local p = ev.path[i].position
        if i == #ev.path or not last_x or ((p.x - last_x)^2 + (p.y - last_y)^2 >= min_d2) then
          pts[#pts + 1] = { x = MCP.round(p.x, 2), y = MCP.round(p.y, 2) }
          last_x, last_y = p.x, p.y
        end
      end
    end
    tbl[ev.id] = {
      done = true,
      found = ev.path ~= nil and #pts > 0,
      try_again_later = ev.try_again_later == true,
      avoid_belts = meta.avoid_belts == true,
      waypoints = pts,
    }
  end
  if __factorio_mcp_path_ver ~= 2 then
    if not __factorio_mcp_path_hooked then
      __factorio_mcp_prev_path = script.get_event_handler(defines.events.on_script_path_request_finished)
      __factorio_mcp_path_hooked = true
    end
    __factorio_mcp_path_ver = 2
    local prev = __factorio_mcp_prev_path
    script.on_event(defines.events.on_script_path_request_finished, function(ev)
      if prev then pcall(prev, ev) end
      if type(__factorio_mcp_path_fn) == "function" then
        pcall(__factorio_mcp_path_fn, ev)
      end
    end)
  end

  local proto = c.prototype
  local cm = proto.collision_mask
  local start_x = tonumber(args.start_x)
  local start_y = tonumber(args.start_y)
  local req_start = (start_x ~= nil and start_y ~= nil) and { x = start_x, y = start_y } or c.position
  local req_goal = { tx, ty }
  local prepend_start = nil

  -- Fail fast if destination sits on an impassable tile (water/deepwater/lava/out-of-map) with no walkable tile inside `rad`
  local gtile = nil
  pcall(function() gtile = c.surface.get_tile(math.floor(tx), math.floor(ty)) end)
  if gtile and gtile.valid and gtile.collides_with and gtile.collides_with("player") then
    local in_rad = nil
    pcall(function()
      in_rad = c.surface.find_non_colliding_position("character", { tx, ty }, math.max(rad, 1.0), 0.5)
    end)
    if not in_rad then
      local shore = nil
      pcall(function()
        shore = c.surface.find_non_colliding_position("character", { tx, ty }, 28, 0.5)
      end)
      local d_shore = shore and MCP.round(math.sqrt((shore.x - tx)^2 + (shore.y - ty)^2), 2) or nil
      return {
        ok = true,
        request_id = 0,
        immediate_unfound = true,
        unwalkable_target = true,
        tile = gtile.name,
        nearest_walkable_position = shore and MCP.P(shore) or nil,
        distance_to_shore = d_shore,
        start = MCP.P(req_start),
        goal = { x = tx, y = ty },
      }
    else
      -- Snap C++ pathfinder goal to the nearest walkable shore tile inside `rad` so shoreline builds (e.g. offshore-pump) route cleanly!
      req_goal = { in_rad.x, in_rad.y }
    end
  else
    -- On land: if destination (tx, ty) sits directly inside a solid building/chest/pole/pipe footprint,
    -- snap C++ pathfinder goal to the nearest standable tile inside `rad` so native request_path succeeds cleanly!
    pcall(function()
      local exact = c.surface.find_non_colliding_position("character", { tx, ty }, 0.1, 0.1)
      if not exact then
        local near = c.surface.find_non_colliding_position("character", { tx, ty }, math.max(rad, 1.5), 0.5)
        if near then
          req_goal = { near.x, near.y }
        end
      end
    end)
  end

  if avoid_belts then
    local layers = {}
    if cm and cm.layers then
      for k, v in pairs(cm.layers) do layers[k] = v end
    end
    layers.transport_belt = true
    cm = {
      consider_tile_transitions = (cm and cm.consider_tile_transitions) or true,
      layers = layers,
    }
    -- If start or goal itself sits on a belt, snap to the nearest belt-free tile so C++ request_path succeeds!
    local b_start = find_belt_under(c.surface, req_start.x, req_start.y, 0.38)
    if b_start then
      local ss = find_nearest_off_belt_spot(c.surface, c, req_start.x, req_start.y, tx, ty, 2.4, b_start)
      if not ss then
        return { ok = true, request_id = 0, immediate_unfound = true, start = MCP.P(req_start), goal = { x = tx, y = ty } }
      end
      req_start = { ss.x, ss.y }
      prepend_start = ss
    end
    local b_goal = find_belt_under(c.surface, tx, ty, 0.38)
    if b_goal then
      local sg = find_nearest_off_belt_spot(c.surface, c, tx, ty, req_start.x or req_start[1], req_start.y or req_start[2], math.max(1.2, math.min(rad, 5.0)), b_goal)
      if not sg then
        return { ok = true, request_id = 0, immediate_unfound = true, start = MCP.P(req_start), goal = { x = tx, y = ty } }
      end
      req_goal = { sg.x, sg.y }
    end
  end

  local req_id = c.surface.request_path({
    bounding_box = proto.collision_box,
    collision_mask = cm,
    start = req_start,
    goal = req_goal,
    force = c.force,
    radius = rad,
    entity_to_ignore = c,
    pathfind_flags = {
      allow_destroy_friendly_entities = false,
      allow_paths_through_own_entities = false,
      cache = (not avoid_belts) and (args.no_cache ~= true),
      low_priority = false,
    },
  })
  storage.__factorio_mcp_paths[req_id] = {
    done = false,
    avoid_belts = avoid_belts,
    tight_wps = avoid_belts,
    prepend_start = prepend_start,
  }
  return { ok = true, request_id = req_id, avoid_belts = avoid_belts, start = MCP.P(req_start), goal = { x = tx, y = ty } }
end

if action == "path_poll" then
  local rec, c = require_agent()
  local req_id = tonumber(args.request_id)
  if not req_id then MCP.err("path_poll requires request_id") end
  local tbl = storage.__factorio_mcp_paths or {}
  local st = tbl[req_id]
  if not st then return { done = true, found = false, waypoints = MCP.arr({}) } end
  if not st.done then return { done = false } end
  tbl[req_id] = nil
  local wps = st.waypoints or {}
  local sx = tonumber(args.start_x) or c.position.x
  local sy = tonumber(args.start_y) or c.position.y
  local last_wp = wps[#wps]
  local tx = tonumber(args.x) or (last_wp and last_wp.x) or sx
  local ty = tonumber(args.y) or (last_wp and last_wp.y) or sy
  local straight_dist = math.sqrt((tx - sx)^2 + (ty - sy)^2)
  local path_len = 0
  local farthest_wp = nil
  local max_excursion = -1
  local px, py = sx, sy
  local mx, my = (sx + tx) * 0.5, (sy + ty) * 0.5
  for _, wp in ipairs(wps) do
    local dx, dy = wp.x - px, wp.y - py
    path_len = path_len + math.sqrt(dx * dx + dy * dy)
    px, py = wp.x, wp.y
    local exc = math.sqrt((wp.x - mx)^2 + (wp.y - my)^2)
    if exc > max_excursion then
      max_excursion = exc
      farthest_wp = wp
    end
  end
  local enemy_warn = nil
  pcall(function()
    if #wps > 0 then
      local minx, maxx, miny, maxy = sx, sx, sy, sy
      for _, wp in ipairs(wps) do
        if wp.x < minx then minx = wp.x end
        if wp.x > maxx then maxx = wp.x end
        if wp.y < miny then miny = wp.y end
        if wp.y > maxy then maxy = wp.y end
      end
      local enemies = c.surface.find_entities_filtered({
        area = { { minx - 50, miny - 50 }, { maxx + 50, maxy + 50 } },
        force = "enemy",
        type = { "unit-spawner", "turret", "unit" },
      })
      local best_d = 45.0
      for _, en in ipairs(enemies) do
        if en.valid and MCP.can_see(c.surface, c.force, en) then
          local ex, ey = en.position.x, en.position.y
          local ds = math.sqrt((ex - sx)^2 + (ey - sy)^2)
          local dg = math.sqrt((ex - tx)^2 + (ey - ty)^2)
          local min_end = math.min(ds, dg)
          local is_long_detour = path_len > (straight_dist * 1.35 + 15.0)
          local is_unit = (en.type == "unit")
          for _, wp in ipairs(wps) do
            local dw = math.sqrt((ex - wp.x)^2 + (ey - wp.y)^2)
            local is_danger_detour
            if is_unit then
              is_danger_detour = (ds > 30.0 and dg > 30.0 and dw < 28.0 and dw < best_d)
                or (dw < 24.0 and dw < (min_end - 3.0) and dw < best_d)
            else
              is_danger_detour = (ds > 50.0 and dg > 50.0 and dw < best_d)
                or (dw < 26.0 and dw < (min_end - 4.0) and dw < best_d)
                or (is_long_detour and dw < 36.0 and dw < (min_end - 4.0) and dw < best_d)
            end
            if is_danger_detour then
              best_d = dw
              enemy_warn = {
                name = en.name,
                type = en.type,
                position = MCP.P(en.position),
                min_distance = MCP.round(dw, 1),
                waypoint = { x = wp.x, y = wp.y },
              }
            end
          end
        end
      end
    end
  end)
  local run_tps = MCP.agent_run_speed(c)
  local eff_len = (path_len > 0) and path_len or straight_dist
  return {
    done = true,
    found = st.found == true,
    try_again_later = st.try_again_later == true,
    straight_distance = MCP.round(straight_dist, 2),
    path_length = MCP.round(path_len, 2),
    run_speed_tiles_per_sec = run_tps,
    est_walk_secs = MCP.est_walk_secs(eff_len, run_tps),
    farthest_waypoint = farthest_wp,
    enemy_warning = enemy_warn,
    waypoints = MCP.arr(wps),
  }
end

if action == "walk_start" then
  local rec, c = require_agent()
  rec.agent_id = agent_id
  rec.belt_escape = nil
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if tx == nil or ty == nil then MCP.err("walk_start requires numeric x and y") end
  local stop_dist = math.max(0.4, tonumber(args.stop_distance) or 1.5)
  local max_ticks = math.max(60, math.floor((tonumber(args.timeout_secs) or 20) * 60))
  local avoid_belts = (args.avoid_belts == true)
  local step_off_belt = (args.step_off_belt ~= false)
  rec.avoid_belts = avoid_belts
  rec.step_off_belt = step_off_belt
  ensure_tick_pilot()
  chart_around_agent(c)
  c.mining_state = { mining = false }

  local p = c.position
  local dist = math.sqrt((tx - p.x)^2 + (ty - p.y)^2)
  local init_step_off = nil
  if dist <= stop_dist then
    if step_off_belt then
      local b_here = find_belt_under(c.surface, p.x, p.y, 0.36)
      if b_here then
        init_step_off = find_nearest_off_belt_spot(c.surface, c, p.x, p.y, tx, ty, 3.2, b_here)
      end
    end
    if not init_step_off then
      c.walking_state = { walking = false }
      clear_path_fx(rec)
      if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
      set_hud(rec, { state = "thinking", text = args.hud, action_scoped = true, hold_secs = 2.0, clear_icon = true })
      return { arrived = true, position = MCP.P(p), distance = MCP.round(dist, 2), hud = hud_snapshot(rec) }
    end
  end

  local used_native = (args.used_native ~= false)
  if not used_native and dist > 4.5 then
    c.walking_state = { walking = false }
    clear_path_fx(rec)
    if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
    local bl = scan_walk_blockers(c.surface, c, tx, ty)
    local near_walk = nil
    pcall(function()
      near_walk = c.surface.find_non_colliding_position("character", { tx, ty }, 16, 0.5)
    end)
    return {
      ok = false,
      active = false,
      arrived = false,
      reason = "no_walkable_path_found",
      position = MCP.P(p),
      distance = MCP.round(dist, 2),
      nearest_walkable_position = near_walk and MCP.P(near_walk) or nil,
      blocking_entities = (#bl > 0) and MCP.arr(bl) or nil,
      path_visible = false,
      hint = "Native C++ pathfinder could not find a walkable path (target may be in water or sealed behind pipes/buildings). Walk to `nearest_walkable_position`, pass land `waypoints: [{x, y}, ...]`, increase `stop_distance`, or replace blocking pipes with pipe-to-ground.",
    }
  end

  local wps = args.waypoints
  if type(wps) ~= "table" or #wps == 0 then wps = { { x = tx, y = ty } } end
  -- Skip leading waypoints already behind the character (e.g. if character kept moving during async pathfind RTT)
  local init_wp_idx = 1
  if #wps > 1 and args.tight_wps ~= true then
    while init_wp_idx < #wps do
      local wp = wps[init_wp_idx]
      local nxt = wps[init_wp_idx + 1]
      local wx, wy = tonumber(wp.x), tonumber(wp.y)
      local nx, ny = tonumber(nxt.x), tonumber(nxt.y)
      if wx and wy and nx and ny then
        local d2 = (wx - p.x)^2 + (wy - p.y)^2
        local sx, sy = nx - wx, ny - wy
        if d2 <= 1.69 or (d2 <= 9.0 and ((p.x - wx) * sx + (p.y - wy) * sy) >= 0) then
          init_wp_idx = init_wp_idx + 1
        else
          break
        end
      else
        break
      end
    end
  end
  local start_hp = nil
  pcall(function() start_hp = c.health end)
  local planned_max_exc = 0.0
  local planned_max_fdist = dist
  for _, wp in ipairs(wps) do
    local wx, wy = tonumber(wp.x), tonumber(wp.y)
    if wx and wy then
      local e_wp = point_to_seg_dist(wx, wy, p.x, p.y, tx, ty)
      if e_wp > planned_max_exc then planned_max_exc = e_wp end
      local fd_wp = math.sqrt((tx - wx)^2 + (ty - wy)^2)
      if fd_wp > planned_max_fdist then planned_max_fdist = fd_wp end
    end
  end
  local max_exc = tonumber(args.max_excursion)
  if max_exc == nil then
    max_exc = math.max(30.0, planned_max_exc + 20.0)
  end
  local max_div = (max_exc == 0) and 0 or math.max(24.0, (planned_max_fdist - dist) + 22.0)
  local stuck_ticks = math.max(150, math.floor((tonumber(args.stuck_timeout_secs) or 5.5) * 60))
  local run_tps = MCP.agent_run_speed(c)
  local planned_len = tonumber(args.path_length) or dist
  if planned_len < dist then planned_len = dist end
  local est_secs = MCP.est_walk_secs(math.max(0, planned_len - stop_dist), run_tps)
  storage.__factorio_mcp_walks = storage.__factorio_mcp_walks or {}
  storage.__factorio_mcp_walks[agent_id] = {
    active = true,
    arrived = false,
    timed_out = false,
    aborted_reason = nil,
    start_tick = game.tick,
    end_tick = nil,
    path_length = planned_len,
    est_walk_secs = est_secs,
    commute_recorded = false,
    sx = p.x,
    sy = p.y,
    tx = tx,
    ty = ty,
    best_dist = dist,
    start_hp = start_hp,
    abort_on_damage = (args.abort_on_damage ~= false),
    avoid_enemy_detour = (args.avoid_enemy_detour ~= false),
    avoid_belts = avoid_belts,
    step_off_belt = step_off_belt,
    tight_wps = (args.tight_wps == true),
    step_off_target = init_step_off,
    step_off_ticks = 0,
    stepped_off_belt = (init_step_off ~= nil),
    max_excursion = max_exc,
    max_diverge = max_div,
    anchor_x = p.x,
    anchor_y = p.y,
    anchor_tick = game.tick,
    stuck_timeout_ticks = stuck_ticks,
    stop_dist = stop_dist,
    waypoints = wps,
    wp_idx = init_wp_idx,
    steer_offset = tonumber(args.steer_offset) or 0,
    steer_offset_expire_tick = game.tick + 90,
    expire_tick = game.tick + max_ticks,
  }
  if args._stream_fx and used_native then
    draw_path_fx(rec, wps, tx, ty, max_ticks)
  else
    clear_path_fx(rec)
  end
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = string.format("寻路前往 (%d, %d)", math.floor(tx + 0.5), math.floor(ty + 0.5)),
    clear_icon = true,
    hold_secs = max_ticks / 60,
  })
  return {
    arrived = false,
    position = MCP.P(p),
    distance = MCP.round(dist, 2),
    walk_distance_tiles = MCP.round(planned_len, 1),
    run_speed_tiles_per_sec = run_tps,
    est_walk_secs = est_secs,
    waypoints = #wps,
    path_visible = rec.path_tether ~= nil,
  }
end

if action == "walk_poll" then
  local rec, c = require_agent()
  local walks = storage.__factorio_mcp_walks or {}
  local job = walks[agent_id]
  local p = c.position
  if not job then
    clear_path_fx(rec)
    return { active = false, arrived = false, position = MCP.P(p), path_visible = false }
  end
  -- Always synchronize steer_offset (defaults to 0 when omitted so a stale detour angle can NEVER stay latched!)
  local new_so = tonumber(args.steer_offset) or 0
  job.steer_offset = new_so
  if new_so ~= 0 then
    job.steer_offset_expire_tick = game.tick + 90
  else
    job.steer_offset_expire_tick = nil
  end
  local dist = math.sqrt((job.tx - p.x)^2 + (job.ty - p.y)^2)
  local on_belt_now = (find_belt_under(c.surface, p.x, p.y, 0.36) ~= nil)
  local stepping_off = (job.step_off_target ~= nil)
  if job.arrived or (dist <= job.stop_dist and not stepping_off and not (job.step_off_belt ~= false and on_belt_now)) then
    local stepped = (job.stepped_off_belt == true) or nil
    local end_t = job.end_tick or game.tick
    local st_t = job.start_tick or end_t
    local actual_secs = MCP.round(math.max(0, (end_t - st_t) / 60.0), 2)
    local straight_moved = math.sqrt((p.x - (job.sx or p.x))^2 + (p.y - (job.sy or p.y))^2)
    local walk_tiles = MCP.round(math.max(straight_moved, job.path_length or 0), 1)
    if not job.commute_recorded then
      job.commute_recorded = true
      MCP.record_walk_commute(rec, job.sx, job.sy, p.x, p.y, st_t, end_t, job.path_length)
    end
    local run_tps = MCP.agent_run_speed(c)
    local comm = MCP.commute_summary(rec, c, actual_secs)
    c.walking_state = { walking = false }
    walks[agent_id] = nil
    clear_path_fx(rec)
    set_hud(rec, { state = "thinking", clear_icon = true })
    return {
      active = false,
      arrived = true,
      position = MCP.P(p),
      distance = MCP.round(dist, 2),
      walk_distance_tiles = walk_tiles,
      est_walk_secs = job.est_walk_secs,
      actual_walk_secs = actual_secs,
      run_speed_tiles_per_sec = run_tps,
      commute = comm,
      stepped_off_belt = stepped,
      path_visible = false,
    }
  end
  if not job.active then
    local ab_reason = job.aborted_reason
    local dmg_taken = job.damage_taken
    local start_hp = job.start_hp
    local exc = job.excursion
    local near_en = job.nearest_enemy
    local jtx, jty = job.tx, job.ty
    local timed_out = job.timed_out == true
    walks[agent_id] = nil
    clear_path_fx(rec)
    set_hud(rec, { state = "thinking", clear_icon = true })
    local cur_hp = nil
    pcall(function() cur_hp = MCP.round(c.health, 1) end)
    local blockers = nil
    if ab_reason == "stuck_blocked" then
      local bl = scan_walk_blockers(c.surface, c, jtx, jty)
      if #bl > 0 then blockers = MCP.arr(bl) end
    end
    local retreat_pos = nil
    if (ab_reason == "enemy_proximity_brake" or ab_reason == "took_damage") and near_en and near_en.position then
      local rdx, rdy = p.x - near_en.position.x, p.y - near_en.position.y
      local rlen = math.sqrt(rdx * rdx + rdy * rdy)
      if rlen > 0.1 then
        retreat_pos = {
          x = MCP.round(p.x + (rdx / rlen) * 24.0, 1),
          y = MCP.round(p.y + (rdy / rlen) * 24.0, 1),
        }
      end
    end
    return {
      active = false,
      arrived = false,
      timed_out = timed_out,
      aborted_reason = ab_reason,
      damage_taken = dmg_taken,
      health = cur_hp,
      start_health = start_hp and MCP.round(start_hp, 1) or nil,
      excursion = exc,
      nearest_enemy = near_en,
      retreat_position = retreat_pos,
      blocking_entities = blockers,
      position = MCP.P(p),
      distance = MCP.round(dist, 2),
      path_visible = false,
    }
  end
  local cur_hp = nil
  pcall(function() cur_hp = MCP.round(c.health, 1) end)
  return {
    active = true,
    arrived = false,
    position = MCP.P(p),
    distance = MCP.round(dist, 2),
    health = cur_hp,
    start_health = job.start_hp and MCP.round(job.start_hp, 1) or nil,
    wp_idx = job.wp_idx,
    on_belt = on_belt_now,
    stepping_off_belt = stepping_off,
    path_visible = rec.path_tether ~= nil and rec.path_tether.valid == true,
  }
end

-- ==================== WALK ====================
if action == "walk_step" then
  local rec, c = require_agent()
  rec.belt_escape = nil
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if tx == nil or ty == nil then MCP.err("walk_step requires numeric x and y") end
  local stop_dist = tonumber(args.stop_distance) or 1.5
  chart_around_agent(c)
  local p = c.position
  local dx, dy = tx - p.x, ty - p.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist <= stop_dist then
    c.walking_state = { walking = false }
    return { arrived = true, position = MCP.P(p), distance = MCP.round(dist, 2) }
  end
  local dir = dir_8way(dx, dy, tonumber(args.steer_offset) or 0)
  c.mining_state = { mining = false }
  c.walking_state = { walking = true, direction = dir }
  if args.show_marker and args._stream_fx then
    MCP.fx_area(
      c.surface,
      c.force,
      { { tx - 1, ty - 1 }, { tx + 1, ty + 1 } },
      "[" .. (rec.name or "AI") .. "] 前往目标",
      { r = 0.25, g = 0.9, b = 1.0, a = 0.95 },
      360
    )
  end
  return {
    arrived = false,
    position = MCP.P(p),
    distance = MCP.round(dist, 2),
    direction = MCP.dir(dir),
  }
end

if action == "walk_stop" then
  local rec = get_record()
  local prev_job = storage.__factorio_mcp_walks and storage.__factorio_mcp_walks[agent_id] or nil
  if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
  if not rec then return { ok = true } end
  rec.belt_escape = nil
  local c = rec.entity
  local actual_secs = nil
  local walk_tiles = nil
  local est_secs = nil
  local comm = nil
  if prev_job then
    local end_t = prev_job.end_tick or game.tick
    local st_t = prev_job.start_tick or end_t
    actual_secs = MCP.round(math.max(0, (end_t - st_t) / 60.0), 2)
    est_secs = prev_job.est_walk_secs
    local straight_moved = math.sqrt((c.position.x - (prev_job.sx or c.position.x))^2 + (c.position.y - (prev_job.sy or c.position.y))^2)
    walk_tiles = MCP.round(math.max(straight_moved, prev_job.path_length or 0), 1)
    if not prev_job.commute_recorded then
      prev_job.commute_recorded = true
      MCP.record_walk_commute(rec, prev_job.sx, prev_job.sy, c.position.x, c.position.y, st_t, end_t, prev_job.path_length)
    end
    comm = MCP.commute_summary(rec, c, actual_secs)
  end
  c.walking_state = { walking = false }
  clear_path_fx(rec)
  set_hud(rec, { state = "thinking", clear_icon = true })
  local blockers = nil
  if args.inspect_blockers == true then
    local btx = tonumber(args.x) or (prev_job and prev_job.tx) or c.position.x
    local bty = tonumber(args.y) or (prev_job and prev_job.ty) or c.position.y
    local bl = scan_walk_blockers(c.surface, c, btx, bty)
    if #bl > 0 then blockers = MCP.arr(bl) end
  end
  return {
    ok = true,
    position = MCP.P(c.position),
    walk_distance_tiles = walk_tiles,
    est_walk_secs = est_secs,
    actual_walk_secs = actual_secs,
    run_speed_tiles_per_sec = MCP.agent_run_speed(c),
    commute = comm,
    path_visible = false,
    blocking_entities = blockers,
  }
end

-- ==================== VERIFY PROBE (FAST FAIL-FAST PRODUCTION / MACHINE CHECK FOR ai_wait) ====================
if action == "verify_probe" then
  local force = MCP.force(args)
  local surface = MCP.surface(args)
  local rec = get_record()
  if rec and rec.entity and rec.entity.valid then
    surface = rec.entity.surface
    force = rec.entity.force
  end
  local item_totals = {}
  if type(args.watch_items) == "table" and #args.watch_items > 0 then
    local istats = force.get_item_production_statistics(surface)
    local fstats = force.get_fluid_production_statistics(surface)
    local iq = istats and istats.input_quality_counts or {}
    local fc = fstats and fstats.input_counts or {}
    for _, nm in ipairs(args.watch_items) do
      local key = tostring(nm)
      local tot = 0
      for _, tbl in pairs(iq) do
        if tbl[key] then tot = tot + tbl[key] end
      end
      if fc[key] then tot = tot + fc[key] end
      item_totals[key] = MCP.round(tot, 2)
    end
  end
  local ent_states = {}
  if type(args.watch_entities) == "table" and #args.watch_entities > 0 then
    local want_set = {}
    for _, un in ipairs(args.watch_entities) do
      local n = tonumber(un)
      if n then want_set[n] = true end
    end
    local found_map = {}
    local all = surface.find_entities_filtered({ force = force })
    for _, e in ipairs(all) do
      if e.valid and e.unit_number and want_set[e.unit_number] then
        found_map[e.unit_number] = e
      end
    end
    for _, un in ipairs(args.watch_entities) do
      local n = tonumber(un)
      local e = n and found_map[n] or nil
      if not e or not e.valid then
        ent_states[#ent_states + 1] = { unit_number = n, found = false, stalled = true, status = "not_found" }
      elseif not MCP.can_see(surface, force, e) then
        ent_states[#ent_states + 1] = { unit_number = n, found = false, stalled = true, status = "fog_of_war" }
      else
        local sname = MCP.status_name(e) or "unknown"
        local is_work = (e.status == defines.entity_status.working or e.status == defines.entity_status.normal)
        local pf, cp, rname = 0, 0, nil
        pcall(function() pf = e.products_finished or 0 end)
        pcall(function() cp = MCP.round(e.crafting_progress or 0, 4) end)
        pcall(function() local rr = e.get_recipe() if rr then rname = rr.name end end)
        local row = {
          unit_number = e.unit_number,
          found = true,
          name = e.name,
          position = MCP.P(e.position),
          recipe = rname,
          status = sname,
          working = is_work,
          stalled = not is_work,
          products_finished = pf,
          crafting_progress = cp,
        }
        -- Check for stacked/overlapping entities on the exact same tile
        pcall(function()
          local co = surface.find_entities_filtered({ force = force, position = e.position, radius = 0.25 })
          local dups = {}
          for _, oe in ipairs(co) do
            if oe.valid and oe ~= e and oe.type ~= "entity-ghost" and oe.type ~= "character" and oe.unit_number then
              dups[#dups + 1] = { unit_number = oe.unit_number, name = oe.name }
            end
          end
          if #dups > 0 then row.overlapping_entities = MCP.arr(dups) end
        end)
        if not is_work and args.include_diagnosis == true then
          if sname == "item_ingredient_shortage" or sname == "no_ingredients" then
            local sd = MCP.diagnose_starved_machine(surface, force, e, true)
            if sd then row.diagnosis = sd end
          elseif sname == "no_input_fluid" or sname == "fluid_ingredient_shortage" then
            local _, fd = MCP.read_fluids(surface, force, e, true)
            if fd then row.fluid_diagnosis = fd end
          end
        end
        ent_states[#ent_states + 1] = row
      end
    end
  end
  return {
    tick = game.tick,
    item_totals = item_totals,
    entities = MCP.arr(ent_states),
  }
end

-- ==================== JOB STATUS / CANCEL (MULTITASKING) ====================
if action == "job_status" then
  local rec = get_record()
  if not rec then return { active = false, agent_id = agent_id } end
  local c = rec.entity
  ensure_tick_pilot()
  local unlocked = sync_craft_completions(agent_id, c, args._stream_fx == true)
  local walks = storage.__factorio_mcp_walks or {}
  local mines = storage.__factorio_mcp_mines or {}
  local wj, mj = walks[agent_id], mines[agent_id]
  return {
    active = true,
    agent_id = agent_id,
    position = MCP.P(c.position),
    active_jobs = active_jobs_snapshot(agent_id, c),
    walk_result = wj and not wj.active and { arrived = wj.arrived == true, timed_out = wj.timed_out == true } or nil,
    mine_result = mj and not mj.active and {
      target = mj.target_name,
      gained = mj.gained or 0,
      completed = mj.completed == true,
      depleted = mj.depleted == true,
      timed_out = mj.timed_out == true,
    } or nil,
    unlocked_technologies = (#unlocked > 0) and MCP.arr(unlocked) or nil,
    inventory = inv_snapshot(c),
    hud = hud_snapshot(rec),
  }
end

if action == "cancel" then
  local rec = get_record()
  if not rec then return { ok = true, active = false, agent_id = agent_id } end
  local c = rec.entity
  local wanted = {}
  if type(args.jobs) == "table" and #args.jobs > 0 then
    for _, j in ipairs(args.jobs) do wanted[tostring(j)] = true end
  else
    wanted.walk = true; wanted.mine = true; wanted.craft = true; wanted.shoot = true
  end
  local cancelled = {}
  if wanted.shoot then
    if storage.__factorio_mcp_shoots then storage.__factorio_mcp_shoots[agent_id] = nil end
    pcall(function() c.shooting_state = { state = defines.shooting.not_shooting } end)
    cancelled[#cancelled + 1] = "shoot"
  end
  if wanted.walk then
    if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
    rec.belt_escape = nil
    c.walking_state = { walking = false }
    clear_path_fx(rec)
    cancelled[#cancelled + 1] = "walk"
  end
  if wanted.mine then
    if storage.__factorio_mcp_mines then storage.__factorio_mcp_mines[agent_id] = nil end
    c.mining_state = { mining = false }
    cancelled[#cancelled + 1] = "mine"
  end
  if wanted.craft then
    local qsz = c.crafting_queue_size or 0
    if qsz > 0 then
      -- Fair-play cancel_crafting refunds unused ingredients into character's real backpack
      for _ = 1, qsz do
        local q = c.crafting_queue
        if not q or #q == 0 then break end
        pcall(function() c.cancel_crafting({ index = 1, count = q[1].count }) end)
      end
    end
    if storage.__factorio_mcp_crafts then storage.__factorio_mcp_crafts[agent_id] = nil end
    cancelled[#cancelled + 1] = "craft"
  end
  set_hud(rec, { state = "thinking", clear_icon = true })
  return {
    ok = true,
    agent_id = agent_id,
    cancelled = MCP.arr(cancelled),
    position = MCP.P(c.position),
    active_jobs = active_jobs_snapshot(agent_id, c),
    inventory = inv_snapshot(c),
  }
end

if action == "prepare_mp_rejoin" then
  -- Cleanly stop tick-driven AI jobs and detach dynamic `/sc` event hooks (`on_tick` and
  -- `on_script_path_request_finished`) so a multiplayer rendering/spectator client can rejoin
  -- a running headless server without hitting `multiplayer.script-event-mismatch`.
  -- The next AI action call automatically re-registers both hooks in lockstep across all peers.
  local stopped_agents = {}
  local cancel_crafting = args.cancel_crafting == true
  if storage and type(storage.__factorio_mcp_agents) == "table" then
    for aid, rec in pairs(storage.__factorio_mcp_agents) do
      if rec and rec.entity and rec.entity.valid then
        local c = rec.entity
        pcall(function()
          rec.belt_escape = nil
          c.walking_state = { walking = false }
          c.mining_state = { mining = false }
          c.shooting_state = { state = defines.shooting.not_shooting }
          clear_path_fx(rec)
          if cancel_crafting then
            local qsz = c.crafting_queue_size or 0
            for _ = 1, qsz do
              local q = c.crafting_queue
              if not q or #q == 0 then break end
              pcall(function() c.cancel_crafting({ index = 1, count = q[1].count }) end)
            end
          end
        end)
        stopped_agents[#stopped_agents + 1] = tostring(aid)
      end
    end
  end
  if storage then
    storage.__factorio_mcp_walks = {}
    storage.__factorio_mcp_mines = {}
    storage.__factorio_mcp_shoots = {}
    storage.__factorio_mcp_paths = {}
    if cancel_crafting then
      storage.__factorio_mcp_crafts = {}
    end
  end

  local had_tick = false
  local had_path = false
  pcall(function() had_tick = script.get_event_handler(defines.events.on_tick) ~= nil end)
  pcall(function() had_path = script.get_event_handler(defines.events.on_script_path_request_finished) ~= nil end)

  local restore_tick = (args.force_clear_handlers == true) and nil or __factorio_mcp_prev_tick
  local restore_path = (args.force_clear_handlers == true) and nil or __factorio_mcp_prev_path
  pcall(function() script.on_event(defines.events.on_tick, restore_tick) end)
  pcall(function() script.on_event(defines.events.on_script_path_request_finished, restore_path) end)

  __factorio_mcp_tick_ver = nil
  __factorio_mcp_tick_hooked = nil
  __factorio_mcp_tick_fn = nil
  __factorio_mcp_prev_tick = nil
  __factorio_mcp_path_ver = nil
  __factorio_mcp_path_hooked = nil
  __factorio_mcp_path_fn = nil
  __factorio_mcp_prev_path = nil

  local tick_after = false
  local path_after = false
  pcall(function() tick_after = script.get_event_handler(defines.events.on_tick) ~= nil end)
  pcall(function() path_after = script.get_event_handler(defines.events.on_script_path_request_finished) ~= nil end)

  return {
    ok = true,
    ready_for_mp_rejoin = (not tick_after and not path_after),
    had_on_tick = had_tick,
    had_on_path = had_path,
    on_tick_registered = tick_after,
    on_path_registered = path_after,
    stopped_agents = MCP.arr(stopped_agents),
    hint = (not tick_after and not path_after)
      and "Detached runtime /sc event hooks (on_tick, on_script_path_request_finished). A multiplayer rendering/spectator client can now join without multiplayer.script-event-mismatch; hooks will re-register automatically in lockstep on the next AI action."
      or "Restored pre-MCP scenario event handlers; if a non-MCP scenario handler remains registered, pass force_clear_handlers=true only if you are sure on_load does not register it.",
  }
end

-- ==================== MINE BACKGROUND (ON_TICK MULTITASKING) ====================
if action == "mine_bg" then
  local rec, c = require_agent()
  rec.belt_escape = nil
  local s = c.surface
  ensure_tick_pilot()
  local exact = (args.exact == true)
  local search_radius = tonumber(args.radius) or (exact and 0.65 or 1.5)
  local target = nil
  if args.unit_number then
    target = find_entity_by_unit_number(s, c, tonumber(args.unit_number))
  end
  if not target and args.x ~= nil and args.y ~= nil then
    target = find_mine_target(s, c, tonumber(args.x), tonumber(args.y), args.name, search_radius)
  end
  if not target or not target.valid then
    return { ok = false, reason = "no_mineable_target" }
  end
  if not MCP.can_see(s, c.force, target) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end
  local reachable, dist, rd = can_mine_reach(c, target)
  local need_walk = not reachable
  if need_walk and args.auto_walk == false then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end
  local req_count = tonumber(args.count)
  local single_entity = (args.unit_number ~= nil) or exact
    or ((is_single_building(target, c) or is_zero_yield_entity(target)) and args._count_explicit ~= true)
    or (is_discrete_obstacle(target) and (args._count_explicit ~= true or req_count == 1))
    or (target.type ~= "resource" and req_count == 1)
  local target_count = single_entity and 1 or math.max(1, math.min(50, math.floor(req_count or 5)))
  local max_ticks = math.max(120, math.floor((tonumber(args.timeout_secs) or 25) * 60))
  storage.__factorio_mcp_mines = storage.__factorio_mcp_mines or {}
  local cur_tot = inv_total_count(c)
  storage.__factorio_mcp_mines[agent_id] = {
    active = true,
    waiting_walk = need_walk,
    tx = target.position.x,
    ty = target.position.y,
    target_name = target.name,
    target_unit_number = target.unit_number,
    single_entity = single_entity,
    search_radius = search_radius,
    target_count = target_count,
    start_total = cur_tot,
    last_total = cur_tot,
    gained = 0,
    idle_polls = 0,
    expire_tick = game.tick + max_ticks,
  }
  if need_walk then
    local has_native_wps = (type(args.waypoints) == "table" and #args.waypoints > 0)
    local wps = has_native_wps and args.waypoints or { { x = target.position.x, y = target.position.y } }
    storage.__factorio_mcp_walks = storage.__factorio_mcp_walks or {}
    storage.__factorio_mcp_walks[agent_id] = {
      active = true,
      arrived = false,
      timed_out = false,
      tx = target.position.x,
      ty = target.position.y,
      stop_dist = (target.type == "resource") and 2.0 or 3.0,
      waypoints = wps,
      wp_idx = 1,
      steer_offset = 0,
      expire_tick = game.tick + max_ticks,
    }
    if args._stream_fx and has_native_wps then
      draw_path_fx(rec, wps, target.position.x, target.position.y, max_ticks)
    else
      clear_path_fx(rec)
    end
  else
    c.walking_state = { walking = false }
    clear_path_fx(rec)
    c.selected = target
    c.mining_state = { mining = true, position = target.position }
  end
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = string.format("采集 %s (0/%d)", target.name, target_count),
    icon = "item/burner-mining-drill",
    hold_secs = max_ticks / 60,
  })
  return {
    ok = true,
    started = true,
    background = true,
    waiting_walk = need_walk,
    target_name = target.name,
    target_unit_number = target.unit_number,
    single_entity = single_entity,
    target_position = MCP.P(target.position),
    target_count = target_count,
    active_jobs = active_jobs_snapshot(agent_id, c),
  }
end

-- ==================== MINE ====================
if action == "mine_batch_plan" then
  local rec, c = require_agent()
  local s = c.surface
  local f = c.force
  local max_t = math.max(1, math.min(40, math.floor(tonumber(args.max_targets) or 40)))
  local found = {}
  local seen = {}
  local function add_ent(e)
    if not e or not e.valid or e == c then return end
    if e.type == "resource" or e.type == "character" then return end
    local is_own = (e.force == f)
    local is_obs = (e.type == "tree" or e.type == "simple-entity")
    if not is_own and not is_obs then return end
    if not MCP.can_see(s, f, e) then return end
    local k = e.unit_number and ("u:" .. tostring(e.unit_number))
      or string.format("p:%.2f,%.2f:%s", e.position.x, e.position.y, e.name)
    if seen[k] then return end
    seen[k] = true
    found[#found + 1] = {
      unit_number = e.unit_number,
      name = e.name,
      x = MCP.round(e.position.x, 2),
      y = MCP.round(e.position.y, 2),
    }
  end

  if type(args.targets) == "table" and #args.targets > 0 then
    for i = 1, math.min(#args.targets, max_t) do
      local t = args.targets[i]
      if type(t) == "table" then
        local e = nil
        if t.unit_number then
          e = find_entity_by_unit_number(s, c, tonumber(t.unit_number))
        end
        if not e and t.x ~= nil and t.y ~= nil then
          e = find_mine_target(s, c, tonumber(t.x), tonumber(t.y), t.name, 0.9)
        end
        add_ent(e)
      end
    end
  elseif args.area ~= nil then
    local has_names = (type(args.names) == "table" and #args.names > 0)
    local has_types = (type(args.types) == "table" and #args.types > 0)
    if not has_names and not has_types then
      return {
        ok = false,
        reason = "area_requires_filter",
        hint = "Batch ai_mine(area=...) requires non-empty `names` (e.g. ['transport-belt', 'inserter']) or `types` to prevent accidental mass demolition.",
      }
    end
    local area = MCP.area(args, nil)
    if not area then
      return { ok = false, reason = "invalid_area" }
    end
    local flt = { area = area, force = f }
    if has_names then flt.name = args.names end
    if has_types then flt.type = args.types end
    local ents = s.find_entities_filtered(flt)
    for i = 1, #ents do
      add_ent(ents[i])
    end
  else
    return { ok = false, reason = "missing_targets_or_area" }
  end

  local total_found = #found
  -- Nearest-neighbor TSP starting from agent's current position
  local ordered = {}
  local used = {}
  local cx, cy = c.position.x, c.position.y
  local take = math.min(#found, max_t)
  for _ = 1, take do
    local best_i, best_d2 = nil, 1e18
    for i = 1, #found do
      if not used[i] then
        local dx, dy = found[i].x - cx, found[i].y - cy
        local d2 = dx * dx + dy * dy
        if d2 < best_d2 then
          best_d2 = d2
          best_i = i
        end
      end
    end
    if not best_i then break end
    used[best_i] = true
    local pick = found[best_i]
    ordered[#ordered + 1] = pick
    cx, cy = pick.x, pick.y
  end
  return {
    ok = true,
    total_found = total_found,
    truncated = (total_found > #ordered) or nil,
    targets = MCP.arr(ordered),
    agent_position = MCP.P(c.position),
  }
end

if action == "mine_start" then
  local rec, c = require_agent()
  rec.belt_escape = nil
  local s = c.surface
  local exact = (args.exact == true)
  local search_radius = tonumber(args.radius) or (exact and 0.65 or 1.5)
  local target = nil
  if args.unit_number then
    target = find_entity_by_unit_number(s, c, tonumber(args.unit_number))
  end
  if not target and args.x ~= nil and args.y ~= nil then
    target = find_mine_target(s, c, tonumber(args.x), tonumber(args.y), args.name, search_radius)
  end
  if not target or not target.valid then
    return { ok = false, reason = "no_mineable_target" }
  end
  if not MCP.can_see(s, c.force, target) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end
  local reachable, dist, rd = can_mine_reach(c, target)
  if not reachable then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end
  local req_count = tonumber(args.count)
  local single_entity = (args.unit_number ~= nil) or exact
    or ((is_single_building(target, c) or is_zero_yield_entity(target)) and args._count_explicit ~= true)
    or (is_discrete_obstacle(target) and (args._count_explicit ~= true or req_count == 1))
    or (target.type ~= "resource" and req_count == 1)
  c.walking_state = { walking = false }
  clear_path_fx(rec)
  c.selected = target
  c.mining_state = { mining = true, position = target.position }
  ensure_tick_pilot()
  local t_cn = MCP.cn_name(target.name)
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = (single_entity and "拆除 " or "采集 ") .. t_cn,
    icon = "item/burner-mining-drill",
    hold_secs = 25,
  })
  if args._stream_fx then
    MCP.fx_entity(s, c.force, target, "[" .. (rec.name or "AI") .. "] " .. (single_entity and "拆除: " or "采集中: ") .. t_cn, { r = 1.0, g = 0.78, b = 0.2, a = 0.95 }, 300)
  end
  return {
    ok = true,
    target_name = target.name,
    target_type = target.type,
    target_unit_number = target.unit_number,
    single_entity = single_entity,
    target_position = MCP.P(target.position),
    inventory = inv_snapshot(c),
  }
end

if action == "mine_poll" then
  local _, c = require_agent()
  local still_mining = false
  local single_done = false
  local interrupted_reason = nil
  local out_dist, out_rd = nil, nil
  local is_walking = false
  pcall(function() still_mining = c.mining_state.mining end)
  pcall(function() is_walking = c.walking_state.walking == true end)
  if args.single_entity == true then
    local un = tonumber(args.unit_number)
    local tx, ty = tonumber(args.x), tonumber(args.y)
    local same = find_exact_entity(c.surface, c, un, tx, ty, args.target_name)
    if not same or not same.valid then
      -- Target entity has been mined! Stop immediately so we never touch neighboring belts/buildings.
      c.mining_state = { mining = false }
      still_mining = false
      single_done = true
    elseif not still_mining then
      local reachable, dist, rd = can_mine_reach(c, same)
      if not reachable then
        interrupted_reason = is_walking and "interrupted_by_walk" or "interrupted_out_of_reach"
        out_dist, out_rd = MCP.round(dist, 2), MCP.round(rd, 2)
      elseif is_walking then
        interrupted_reason = "interrupted_by_walk"
        out_dist, out_rd = MCP.round(dist, 2), MCP.round(rd, 2)
      else
        c.selected = same
        c.mining_state = { mining = true, position = same.position }
        still_mining = true
      end
    end
  elseif not still_mining and args.x ~= nil and args.y ~= nil then
    local tx, ty = tonumber(args.x), tonumber(args.y)
    local picked = find_mine_target(c.surface, c, tx, ty, args.target_name, tonumber(args.radius) or 1.5)
    if picked then
      local reachable, dist, rd = can_mine_reach(c, picked)
      if not reachable then
        interrupted_reason = is_walking and "interrupted_by_walk" or "interrupted_out_of_reach"
        out_dist, out_rd = MCP.round(dist, 2), MCP.round(rd, 2)
      elseif is_walking then
        interrupted_reason = "interrupted_by_walk"
        out_dist, out_rd = MCP.round(dist, 2), MCP.round(rd, 2)
      else
        c.selected = picked
        c.mining_state = { mining = true, position = picked.position }
        still_mining = true
      end
    end
  end
  return {
    mining = still_mining,
    single_entity_done = single_done or nil,
    interrupted_reason = interrupted_reason,
    distance = out_dist,
    reach_distance = out_rd,
    position = MCP.P(c.position),
    inventory = inv_snapshot(c),
  }
end

if action == "mine_stop" then
  local rec = get_record()
  if storage.__factorio_mcp_mines then storage.__factorio_mcp_mines[agent_id] = nil end
  if not rec then return { ok = true } end
  local c = rec.entity
  c.mining_state = { mining = false }
  if type(args.target_name) == "string" and tonumber(args.gained) and tonumber(args.gained) > 0 then
    record_fair_play_trigger(c, "mine", args.target_name, tonumber(args.gained), args._stream_fx == true)
  end
  local target_removed = nil
  local dangling_inserters = nil
  if args.single_entity == true or args.unit_number ~= nil or (args.x ~= nil and args.y ~= nil) then
    local still = find_exact_entity(c.surface, c, tonumber(args.unit_number), tonumber(args.x), tonumber(args.y), args.target_name)
    target_removed = (still == nil)
    if target_removed and args.single_entity == true and args.x ~= nil and args.y ~= nil then
      pcall(function()
        local tx, ty = tonumber(args.x), tonumber(args.y)
        local near_ins = c.surface.find_entities_filtered({
          force = c.force,
          type = "inserter",
          position = { tx, ty },
          radius = 3.0,
        })
        local dang = {}
        for _, ins in ipairs(near_ins) do
          if ins.valid then
            local info = MCP.inspect_inserter_targets(c.surface, c.force, ins)
            if info and info.issue then
              dang[#dang + 1] = {
                unit_number = ins.unit_number,
                name = ins.name,
                position = MCP.P(ins.position),
                direction = MCP.dir(ins.direction),
                issue = info.issue,
              }
            end
          end
        end
        if #dang > 0 then dangling_inserters = MCP.arr(dang) end
      end)
    end
  end
  local free_slots = nil
  pcall(function()
    local ainv = c.get_main_inventory()
    if ainv and ainv.valid then free_slots = ainv.count_empty_stacks() end
  end)
  set_hud(rec, { state = "thinking", clear_icon = true })
  return {
    ok = true,
    target_removed = target_removed,
    dangling_inserters = dangling_inserters,
    free_slots = free_slots,
    position = MCP.P(c.position),
    inventory = inv_snapshot(c),
    active_jobs = active_jobs_snapshot(agent_id, c),
  }
end

-- ==================== CRAFT ====================
if action == "craft" then
  local rec, c = require_agent()
  ensure_tick_pilot()
  local recipe = args.recipe
  local count = math.max(1, math.floor(tonumber(args.count) or 1))
  if type(recipe) ~= "string" or recipe == "" then MCP.err("recipe name is required") end
  local fr = c.force.recipes[recipe]
  if not fr then return { ok = false, reason = "unknown_recipe", recipe = recipe } end
  if not fr.enabled then
    local ul = find_unlock_tech(c.force, recipe)
    local hint = (ul and ul.tech)
      and string.format("Recipe '%s' is locked; research technology '%s' first (ai_research(technology='%s')).", recipe, ul.tech, ul.tech)
      or string.format("Recipe '%s' is not yet unlocked on your force.", recipe)
    return {
      ok = false,
      reason = "recipe_locked",
      recipe = recipe,
      required_tech = ul and ul.tech or nil,
      prerequisites_met = ul and ul.prerequisites_met or nil,
      missing_prerequisites = ul and ul.missing_prerequisites or nil,
      hint = hint,
    }
  end
  local inv_before = inv_snapshot(c)
  local crafted = 0
  local ok_c, err_c = pcall(function()
    crafted = c.begin_crafting({ count = count, recipe = recipe })
  end)
  if not ok_c then
    return { ok = false, reason = "cannot_hand_craft", recipe = recipe, detail = tostring(err_c) }
  end
  if crafted == 0 then
    local missing = {}
    pcall(function()
      local ainv = c.get_main_inventory()
      for _, ing in pairs(fr.ingredients or {}) do
        if ing.type == "item" then
          local need = (ing.amount or 1) * count
          local have = ainv.get_item_count(ing.name)
          if have < need then missing[ing.name] = need - have end
        end
      end
    end)
    return {
      ok = false,
      reason = "missing_ingredients_or_not_hand_craftable",
      recipe = recipe,
      requested = count,
      missing = next(missing) and missing or nil,
      inventory = inv_snapshot(c),
    }
  end
  local inv_after = inv_snapshot(c)
  local consumed = {}
  for item_name, before_cnt in pairs(inv_before) do
    local diff = (tonumber(before_cnt) or 0) - (tonumber(inv_after[item_name]) or 0)
    if diff > 0 then
      consumed[item_name] = diff
    end
  end
  -- Track real queued craft products so on_tick records production stats & research_trigger fairly on completion
  pcall(function()
    local ainv = c.get_main_inventory()
    storage.__factorio_mcp_crafts = storage.__factorio_mcp_crafts or {}
    local cw = storage.__factorio_mcp_crafts[agent_id] or { items = {} }
    storage.__factorio_mcp_crafts[agent_id] = cw
    for _, prod in pairs(fr.products or {}) do
      if prod.type == "item" and prod.name then
        local per = tonumber(prod.amount) or tonumber(prod.amount_max) or 1
        local expected = math.max(1, math.floor(per * crafted))
        local entry = cw.items[prod.name]
        if entry then
          entry.remaining = (entry.remaining or 0) + expected
          entry.last_count = ainv.get_item_count(prod.name)
        else
          cw.items[prod.name] = { remaining = expected, last_count = ainv.get_item_count(prod.name) }
        end
      end
    end
  end)
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = "手搓 " .. MCP.cn_name(recipe) .. " ×" .. tostring(crafted),
    icon = "item/iron-gear-wheel",
    hold_secs = 15,
  })
  return {
    ok = true,
    recipe = recipe,
    queued = crafted,
    requested = count,
    consumed = next(consumed) and consumed or nil,
    crafting_queue_size = c.crafting_queue_size or 0,
    crafting_queue = crafting_snapshot(c),
    active_jobs = active_jobs_snapshot(agent_id, c),
    inventory = inv_after,
  }
end

-- ==================== PLACE FROM AI BACKPACK ====================
if action == "place" then
  local rec, c = require_agent()
  local surface = c.surface
  local force = c.force
  local ent = args.entity
  if type(ent) ~= "table" then MCP.err("entity object is required") end
  local name = ent.name
  local x, y = tonumber(ent.x), tonumber(ent.y)
  if (x == nil or y == nil) and type(ent.position) == "table" then
    x = tonumber(ent.position.x or ent.position[1])
    y = tonumber(ent.position.y or ent.position[2])
  end
  if type(name) ~= "string" or x == nil or y == nil then MCP.err("entity requires name, x, y (or position: {x, y})") end

  local proto = prototypes.entity[name]
  if not proto then return { ok = false, reason = "unknown_entity", name = name } end
  local items_req = proto.items_to_place_this
  if not items_req or #items_req == 0 then return { ok = false, reason = "not_player_placeable", name = name } end
  if not MCP.is_charted(surface, force, x, y) then return { ok = false, reason = "unexplored_fog_of_war" } end

  local reach = 10
  pcall(function() reach = c.build_distance end)
  local ent_radius = 0.5
  pcall(function()
    local bb = proto.collision_box
    if bb then
      local ew = bb.right_bottom.x - bb.left_top.x
      local eh = bb.right_bottom.y - bb.left_top.y
      ent_radius = math.sqrt(ew * ew + eh * eh) * 0.5
    end
  end)
  local dx, dy = x - c.position.x, y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > reach + ent_radius + 0.5 then
    return {
      ok = false,
      reason = "out_of_reach",
      name = name,
      position = { x = x, y = y },
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      max_reach = MCP.round(reach, 2),
    }
  end

  local is_typed_belt = (proto.type == "underground-belt" or proto.type == "loader" or proto.type == "loader-1x1")
  local raw_btype = ent.type
  if raw_btype == nil then raw_btype = ent.belt_to_ground_type end
  if raw_btype == nil then raw_btype = ent.underground_type end
  if raw_btype == nil then raw_btype = ent.loader_type end
  local belt_type = nil
  if raw_btype ~= nil and raw_btype ~= "" then
    local low_t = string.lower(tostring(raw_btype))
    if low_t == "input" or low_t == "output" then
      if is_typed_belt then belt_type = low_t end
    elseif is_typed_belt then
      return {
        ok = false,
        reason = "invalid_underground_type",
        name = name,
        type = tostring(raw_btype),
        expected = MCP.arr({ "input", "output" }),
      }
    end
  end

  local dir = defines.direction.north
  local has_explicit_dir = (ent.direction ~= nil)
  if has_explicit_dir then
    if type(ent.direction) == "number" then
      dir = math.floor(ent.direction) % 16
    elseif type(ent.direction) == "string" then
      local d = defines.direction[string.lower(ent.direction)]
      if d ~= nil then dir = d end
    end
  end

  local recipe = ent.recipe
  -- Same-tile same-force ghost inheritance (zero-cheat: still consumes real item from backpack!):
  -- prevents silent loss of direction / underground-belt `output` type / recipe when building over a blueprint ghost.
  local inherited_from_ghost = false
  pcall(function()
    local ghosts = surface.find_entities_filtered({
      force = force,
      type = "entity-ghost",
      position = { x, y },
      radius = 0.5,
    })
    for _, g in ipairs(ghosts) do
      if g.valid and g.ghost_name == name then
        if not has_explicit_dir and g.direction ~= nil then
          dir = g.direction
          inherited_from_ghost = true
        end
        if is_typed_belt and belt_type == nil then
          local ok_bt, gbt = pcall(function()
            if proto.type == "underground-belt" then return g.belt_to_ground_type end
            return g.loader_type
          end)
          if ok_bt and (gbt == "input" or gbt == "output") then
            belt_type = gbt
            inherited_from_ghost = true
          end
        end
        if (recipe == nil or recipe == "") then
          local ok_gr, gr = pcall(function() return g.get_recipe() end)
          if ok_gr and gr and gr.name then
            local fr = force.recipes[gr.name]
            if fr and fr.enabled then
              recipe = gr.name
              inherited_from_ghost = true
            end
          end
        end
        break
      end
    end
  end)

  if recipe ~= nil and recipe ~= "" then
    local fr = force.recipes[recipe]
    if not fr then return { ok = false, reason = "unknown_recipe", recipe = recipe } end
    if not fr.enabled then return { ok = false, reason = "recipe_locked", recipe = recipe } end
  end

  local quality = ent.quality or "normal"
  local ainv = c.get_main_inventory()
  local chosen_item, chosen_count, have = nil, 1, 0
  for i = 1, #items_req do
    local req = items_req[i]
    local ic = req.count or 1
    local h = ainv.get_item_count({ name = req.name, quality = quality })
    if h >= ic then
      chosen_item, chosen_count, have = req.name, ic, h
      break
    elseif chosen_item == nil then
      chosen_item, chosen_count, have = req.name, ic, h
    end
  end

  local replace_existing = (ent.replace_existing == true) or (args.replace_existing == true)
  local is_belt_modifier = (proto.type == "splitter")
  local explicit_rb = ent.replace_belt
  if explicit_rb == nil then explicit_rb = args.replace_belt end
  local replace_belt = (explicit_rb == true) or (explicit_rb == nil and is_belt_modifier)
  local replaced_list = {}
  local mined_belt_backup = {}
  local rolled_back_belts = 0
  local mine_failed = false
  local foreign_blocker_name = nil
  local fast_replace_target = nil
  local fast_replace_blocked = nil
  local use_fast_replace = false
  local fast_replace_return_item = nil
  local fast_replace_return_count = 1
  local fast_replace_return_quality = "normal"

  -- Compute Factorio build-grid snapped center & rotated collision box up front so we NEVER silently stack
  -- fast-replaceable entities (e.g. AM1 on top of AM2, stone-furnace on steel-furnace, belt on fast-belt),
  -- because Factorio 2.1 `can_place_entity(manual/script)` returns `true` for fast-replaceable pairs!
  local p_bb = proto.collision_box
  local p_ltx = p_bb and p_bb.left_top.x or -0.45
  local p_lty = p_bb and p_bb.left_top.y or -0.45
  local p_rbx = p_bb and p_bb.right_bottom.x or 0.45
  local p_rby = p_bb and p_bb.right_bottom.y or 0.45
  if dir == defines.direction.east then
    p_ltx, p_lty, p_rbx, p_rby = -p_rby, p_ltx, -p_lty, p_rbx
  elseif dir == defines.direction.south then
    p_ltx, p_lty, p_rbx, p_rby = -p_rbx, -p_rby, -p_ltx, -p_lty
  elseif dir == defines.direction.west then
    p_ltx, p_lty, p_rbx, p_rby = p_lty, -p_rbx, p_rby, -p_ltx
  end
  local p_tw = proto.tile_width or math.max(1, math.ceil(p_rbx - p_ltx))
  local p_th = proto.tile_height or math.max(1, math.ceil(p_rby - p_lty))
  if dir == defines.direction.east or dir == defines.direction.west then
    p_tw, p_th = p_th, p_tw
  end
  local snap_x = (p_tw % 2 == 1) and (math.floor(x) + 0.5) or math.floor(x + 0.5)
  local snap_y = (p_th % 2 == 1) and (math.floor(y) + 0.5) or math.floor(y + 0.5)
  local p_tx1, p_ty1, p_tx2, p_ty2 = snap_x + p_ltx + 0.02, snap_y + p_lty + 0.02, snap_x + p_rbx - 0.02, snap_y + p_rby - 0.02
  if p_tx1 >= p_tx2 then p_tx1, p_tx2 = snap_x - 0.15, snap_x + 0.15 end
  if p_ty1 >= p_ty2 then p_ty1, p_ty2 = snap_y - 0.15, snap_y + 0.15 end

  local my_frg = proto.fast_replaceable_group
  pcall(function()
    local existing_hits = surface.find_entities_filtered({ force = force, area = { { p_tx1, p_ty1 }, { p_tx2, p_ty2 } } })
    for _, e in ipairs(existing_hits) do
      if e.valid and e ~= c and e.type ~= "entity-ghost" and e.type ~= "character" and e.type ~= "resource" and e.type ~= "item-entity" and e.type ~= "corpse" then
        local same_center = (math.abs(e.position.x - snap_x) < 0.2 and math.abs(e.position.y - snap_y) < 0.2)
        local e_frg = e.prototype and e.prototype.fast_replaceable_group
        if same_center and (e.name == name or (my_frg and my_frg ~= "" and e_frg == my_frg)) then
          fast_replace_target = e
          break
        end
      end
    end
  end)

  local can_m = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.manual })
  local can_s = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.script })

  -- CRITICAL ANTI-STACKING GUARD:
  -- Factorio 2.1 `can_place_entity` returns true for fast-replaceable pairs (e.g. AM1 over AM2).
  -- Without `replace_existing=true`, refuse placement rather than stacking two buildings on the same tile!
  if fast_replace_target and fast_replace_target.valid then
    if not replace_existing then
      can_m = false
      can_s = false
      if fast_replace_target.name ~= name then
        local e_dir, e_rec = nil, nil
        pcall(function() if fast_replace_target.supports_direction then e_dir = MCP.dir(fast_replace_target.direction) end end)
        pcall(function() local er = fast_replace_target.get_recipe() if er then e_rec = er.name end end)
        fast_replace_blocked = {
          unit_number = fast_replace_target.unit_number,
          name = fast_replace_target.name,
          position = MCP.P(fast_replace_target.position),
          direction = e_dir,
          recipe = e_rec,
        }
      end
    elseif fast_replace_target.name ~= name and have >= chosen_count then
      -- Atomic fair-play fast_replace upgrade/downgrade (preserves recipe, internal items & modules with ZERO gap!):
      local old_reqs = fast_replace_target.prototype and fast_replace_target.prototype.items_to_place_this
      local old_item = old_reqs and old_reqs[1] and old_reqs[1].name or nil
      local old_cnt = (old_reqs and old_reqs[1] and old_reqs[1].count) or 1
      local old_qual = "normal"
      pcall(function() if fast_replace_target.quality and fast_replace_target.quality.name then old_qual = fast_replace_target.quality.name end end)
      if old_item and can_m and can_s then
        if ainv.can_insert({ name = old_item, count = old_cnt, quality = old_qual }) then
          use_fast_replace = true
          fast_replace_return_item = old_item
          fast_replace_return_count = old_cnt
          fast_replace_return_quality = old_qual
        else
          mine_failed = true
          can_m = false
          can_s = false
        end
      end
    end
  end

  if (not (can_m and can_s) or (fast_replace_target and fast_replace_target.valid and replace_existing and not use_fast_replace)) and (replace_existing or replace_belt) and have >= chosen_count and not mine_failed then
    -- Fair-play own-force replacement (e.g. transport-belt -> splitter / underground-belt / same-tier replace):
    -- When `replace_existing=false` and only `replace_belt=true` (auto-enabled for splitters & underground belts!),
    -- ONLY picks up own-force plain `transport-belt` entities in the footprint (never machines/inserters/chests!).
    -- ONLY picks up minable own-force entities within footprint via native character.mine_entity (100% item conservation).
    -- Never touches neutral rocks/trees or enemy entities.
    local tx1, ty1, tx2, ty2 = p_tx1, p_ty1, p_tx2, p_ty2

    local skip_types = {
      resource = true, corpse = true, ["character-corpse"] = true, ["item-entity"] = true,
      ["particle-source"] = true, ["smoke-with-trigger"] = true, ["highlight-box"] = true,
      ["flying-text"] = true, ["speech-bubble"] = true, ["deconstructible-tile-proxy"] = true,
      ["item-request-proxy"] = true, ["tile-ghost"] = true, ["optimized-particle"] = true,
      ["construction-robot"] = true, ["logistic-robot"] = true, ["combat-robot"] = true,
      fire = true, sticker = true, projectile = true, stream = true, beam = true,
      explosion = true, arrow = true,
    }
    local hits = surface.find_entities_filtered({ area = { { tx1, ty1 }, { tx2, ty2 } } })
    local to_mine = {}
    local ghosts_to_clear = {}
    local foreign_blocker = false
    for _, e in pairs(hits) do
      if e.valid and e ~= c and not skip_types[e.type] then
        if e.type == "entity-ghost" and e.force == force then
          if e.ghost_name ~= name then
            ghosts_to_clear[#ghosts_to_clear + 1] = e
          end
        elseif e.force == force and e.type ~= "character" and e.prototype and e.prototype.mineable_properties and e.prototype.mineable_properties.minable then
          if replace_existing or e.type == "transport-belt" then
            to_mine[#to_mine + 1] = e
          else
            foreign_blocker = true
            break
          end
        else
          foreign_blocker = true
          foreign_blocker_name = e.name
          break
        end
      end
    end
    if not foreign_blocker and (#to_mine + #ghosts_to_clear) > 0 and #to_mine <= 8 then
      for _, g in ipairs(ghosts_to_clear) do
        if g.valid then pcall(function() g.destroy() end) end
      end
      for _, old in ipairs(to_mine) do
        if old.valid then
          local oname = old.name
          local otype = old.type
          local opos = MCP.P(old.position)
          local odir = old.direction
          local oqual = "normal"
          pcall(function() if old.quality and old.quality.name then oqual = old.quality.name end end)
          local ok_m, mined = pcall(function() return c.mine_entity(old, false) end)
          if ok_m and mined then
            replaced_list[#replaced_list + 1] = { name = oname, position = opos }
            if otype == "transport-belt" then
              mined_belt_backup[#mined_belt_backup + 1] = {
                name = oname,
                position = opos,
                direction = odir,
                quality = oqual,
              }
            end
          else
            mine_failed = true
          end
        end
      end
      can_m = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.manual })
      can_s = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.script })
      -- Atomic rollback: if belt pickup succeeded but placement STILL cannot proceed (e.g. obstacle/character on
      -- the second tile of a splitter), restore mined plain belts from the AI backpack (100% item-conserving)
      -- so a failed splitter/underground placement NEVER leaves a live trunk snapped in half!
      if not (can_m and can_s) and #mined_belt_backup > 0 then
        for _, bk in ipairs(mined_belt_backup) do
          local bproto = prototypes.entity[bk.name]
          local breqs = bproto and bproto.items_to_place_this
          local bitem = breqs and breqs[1] and breqs[1].name
          local bcnt = (breqs and breqs[1] and breqs[1].count) or 1
          if bitem and ainv.get_item_count({ name = bitem, quality = bk.quality }) >= bcnt then
            local ok_rb, rb_ent = pcall(function()
              return surface.create_entity({
                name = bk.name,
                position = { bk.position.x, bk.position.y },
                direction = bk.direction,
                force = force,
                quality = bk.quality,
                raise_built = false,
              })
            end)
            if ok_rb and rb_ent and rb_ent.valid then
              ainv.remove({ name = bitem, count = bcnt, quality = bk.quality })
              rolled_back_belts = rolled_back_belts + 1
            end
          end
        end
        if rolled_back_belts > 0 then
          replaced_list = {}
        end
      end
    end
  end

  if not (can_m and can_s) then
    local blocked_by = {}
    local only_self = false
    local self_seen = false
    local other_seen = false
    local exact_existing = nil
    local wrong_dir_existing = nil
    local wrong_dir_ent = nil
    pcall(function()
      local bb = proto.collision_box
      local ltx = bb and bb.left_top.x or -0.45
      local lty = bb and bb.left_top.y or -0.45
      local rbx = bb and bb.right_bottom.x or 0.45
      local rby = bb and bb.right_bottom.y or 0.45
      if dir == defines.direction.east then
        ltx, lty, rbx, rby = -rby, ltx, -lty, rbx
      elseif dir == defines.direction.south then
        ltx, lty, rbx, rby = -rbx, -rby, -ltx, -lty
      elseif dir == defines.direction.west then
        ltx, lty, rbx, rby = lty, -rbx, rby, -ltx
      end
      local tw = proto.tile_width or math.max(1, math.ceil(rbx - ltx))
      local th = proto.tile_height or math.max(1, math.ceil(rby - lty))
      if dir == defines.direction.east or dir == defines.direction.west then
        tw, th = th, tw
      end
      -- Match Factorio's entity build-grid snapping so edge belts/rocks in the snapped footprint are never missed
      local sx = (tw % 2 == 1) and (math.floor(x) + 0.5) or math.floor(x + 0.5)
      local sy = (th % 2 == 1) and (math.floor(y) + 0.5) or math.floor(y + 0.5)
      local tx1, ty1, tx2, ty2 = sx + ltx, sy + lty, sx + rbx, sy + rby
      local r_x = math.max(1.2, math.max(math.abs(ltx), math.abs(rbx), tw * 0.5) + 0.75)
      local r_y = math.max(1.2, math.max(math.abs(lty), math.abs(rby), th * 0.5) + 0.75)
      local hits = surface.find_entities_filtered({ area = { { sx - r_x, sy - r_y }, { sx + r_x, sy + r_y } } })

      local function collect_blocker(e)
        if e == c then
          self_seen = true
        else
          other_seen = true
        end
        if #blocked_by < 8 then
          local binfo = {
            name = e.name,
            type = e.type,
            unit_number = e.unit_number,
            position = MCP.P(e.position),
            force = (e.force and e.force.name) or nil,
          }
          if e.type == "entity-ghost" then
            pcall(function() binfo.ghost_name = e.ghost_name end)
          end
          pcall(function()
            if e.supports_direction then binfo.direction = MCP.dir(e.direction) end
          end)
          pcall(function()
            local st = e.status
            if st ~= nil then
              for k, v in pairs(defines.entity_status) do
                if v == st then binfo.status = k break end
              end
            end
          end)
          pcall(function()
            if e.type == "ammo-turret" or e.type == "artillery-turret" then
              local ainv = e.get_inventory(defines.inventory.turret_ammo)
              if ainv and ainv.valid then
                local tot = 0
                for _, it in pairs(ainv.get_contents()) do tot = tot + (it.count or 0) end
                binfo.ammo_count = tot
              end
            end
          end)
          pcall(function()
            local is_minable = e.prototype and e.prototype.mineable_properties and e.prototype.mineable_properties.minable
            if is_minable then
              if e.force == force and e.type ~= "character" then
                binfo.minable = true
              elseif e.type == "simple-entity" or e.type == "tree" then
                binfo.natural_obstacle = true
                binfo.can_mine = true
              end
            end
          end)
          blocked_by[#blocked_by + 1] = binfo
        end
      end

      local function is_potential_blocker(e)
        if not e.valid then return false end
        local et = e.type
        if et == "resource" or et == "corpse" or et == "fish" or et == "item-entity" or et == "particle-source" or et == "smoke-with-trigger" or et == "highlight-box" then
          return false
        end
        if et == "entity-ghost" and e.force == force and e.ghost_name == name then
          return false
        end
        return true
      end

      for _, e in pairs(hits) do
        if is_potential_blocker(e) then
          if e ~= c and e.force == force and e.name == name and e.position then
            local ep = e.position
            if math.abs(ep.x - sx) < 0.15 and math.abs(ep.y - sy) < 0.15 then
              local e_dir = nil
              local e_supports_dir = false
              pcall(function()
                e_supports_dir = (e.supports_direction == true)
                if e_supports_dir then e_dir = e.direction end
              end)
              local dir_ok = true
              if e_supports_dir then
                local ignore_default_dir = (not has_explicit_dir) and (
                  proto.type == "assembling-machine" or proto.type == "furnace" or proto.type == "lab"
                  or proto.type == "container" or proto.type == "logistic-container" or proto.type == "electric-pole"
                  or proto.type == "ammo-turret" or proto.type == "solar-panel" or proto.type == "accumulator"
                  or proto.type == "radar" or proto.type == "beacon" or proto.type == "rocket-silo"
                )
                if not ignore_default_dir then
                  dir_ok = (e_dir == dir)
                end
              end
              local e_btype = nil
              local btype_ok = true
              if is_typed_belt then
                pcall(function()
                  e_btype = (proto.type == "underground-belt") and e.belt_to_ground_type or e.loader_type
                end)
                if belt_type ~= nil and e_btype ~= nil then
                  btype_ok = (e_btype == belt_type)
                end
              end
              local e_rec = nil
              pcall(function()
                local er = e.get_recipe()
                if er and er.name then e_rec = er.name end
              end)
              local ex_info = {
                unit_number = e.unit_number,
                name = e.name,
                position = MCP.P(ep),
                direction = (e_dir ~= nil) and MCP.dir(e_dir) or nil,
                belt_to_ground_type = e_btype,
                recipe = e_rec,
              }
              if dir_ok and btype_ok then
                exact_existing = ex_info
              else
                wrong_dir_existing = ex_info
                wrong_dir_ent = e
              end
            end
          end
          local overlaps = false
          local ebb = e.bounding_box
          if ebb then
            overlaps = (ebb.right_bottom.x > tx1 + 0.005)
              and (ebb.left_top.x < tx2 - 0.005)
              and (ebb.right_bottom.y > ty1 + 0.005)
              and (ebb.left_top.y < ty2 - 0.005)
          else
            overlaps = true
          end
          if overlaps then collect_blocker(e) end
        end
      end

      -- Fallback footprint scan if tight collision_box check missed a boundary obstacle (e.g. unsnapped coords or rock/belt on footprint edge)
      if #blocked_by == 0 then
        local fx1, fy1, fx2, fy2 = sx - tw * 0.5 - 0.1, sy - th * 0.5 - 0.1, sx + tw * 0.5 + 0.1, sy + th * 0.5 + 0.1
        for _, e in pairs(hits) do
          if is_potential_blocker(e) then
            local ep = e.position
            local ebb = e.bounding_box
            local in_fp = false
            if ebb then
              in_fp = (ebb.right_bottom.x > fx1) and (ebb.left_top.x < fx2) and (ebb.right_bottom.y > fy1) and (ebb.left_top.y < fy2)
            elseif ep then
              in_fp = (ep.x >= fx1 and ep.x <= fx2 and ep.y >= fy1 and ep.y <= fy2)
            end
            if in_fp then collect_blocker(e) end
          end
        end
      end
      only_self = self_seen and (not other_seen)
    end)
    local sidestep_pos = nil
    if only_self then
      pcall(function()
        local step_d = math.max(2.4, ent_radius + 1.6)
        local offsets = {
          { step_d, 0 }, { -step_d, 0 }, { 0, step_d }, { 0, -step_d },
          { step_d, step_d }, { -step_d, step_d }, { step_d, -step_d }, { -step_d, -step_d },
        }
        local fallback_sp = nil
        for _, off in ipairs(offsets) do
          local cx, cy = x + off[1], y + off[2]
          local sp = surface.find_non_colliding_position("character", { cx, cy }, 3, 0.5)
          if sp and MCP.is_charted(surface, force, sp.x, sp.y) then
            local sd = math.sqrt((sp.x - x)^2 + (sp.y - y)^2)
            if sd >= ent_radius + 1.1 then
              if find_belt_under(surface, sp.x, sp.y, 0.42) == nil then
                sidestep_pos = MCP.P(sp)
                break
              elseif not fallback_sp then
                fallback_sp = MCP.P(sp)
              end
            end
          end
        end
        if not sidestep_pos then sidestep_pos = fallback_sp end
      end)
    end
    local near_free = nil
    pcall(function()
      local nf = surface.find_non_colliding_position(name, { x, y }, 10, 0.5)
      if nf and MCP.is_charted(surface, force, nf.x, nf.y) then
        near_free = MCP.P(nf)
      end
    end)
    local same_name_blocker = false
    local minable_blocker = nil
    local natural_blocker = nil
    for _, b in ipairs(blocked_by) do
      if b.name == name then
        same_name_blocker = true
      end
      if b.minable and not minable_blocker then
        minable_blocker = b
      end
      if b.natural_obstacle and not natural_blocker then
        natural_blocker = b
      end
    end
    -- Native Factorio player UX (Issue #1 RFC 8035772374): when rotate_in_place=true, placing the exact same
    -- transport-belt on an existing own-force tile with a different direction rotates it in-place for 0 items
    -- consumed and 0 spilled items (default false preserves the wrong-direction safety guard).
    local allow_rot_in_place = (ent.rotate_in_place == true) or (args.rotate_in_place == true)
    if allow_rot_in_place and wrong_dir_ent and wrong_dir_ent.valid and proto.type == "transport-belt" and has_explicit_dir then
      local before_d = wrong_dir_ent.direction
      local rotated_ok = false
      pcall(function()
        if wrong_dir_ent.direction ~= dir then
          wrong_dir_ent.direction = dir
        end
        rotated_ok = (wrong_dir_ent.direction == dir)
      end)
      if rotated_ok then
        ensure_tick_pilot()
        local rot_ent = {
          name = wrong_dir_ent.name,
          unit_number = wrong_dir_ent.unit_number,
          position = MCP.P(wrong_dir_ent.position),
          before_direction = MCP.dir(before_d),
          direction = MCP.dir(wrong_dir_ent.direction),
        }
        local mb_warn = MCP.check_belt_contamination_risk(surface, force, wrong_dir_ent)
        if mb_warn then rot_ent.mixed_belt_warning = mb_warn end
        local memos = MCP.matching_spatial_memos(surface, wrong_dir_ent.position, true)
        return {
          ok = true,
          rotated_in_place = true,
          entity = rot_ent,
          mixed_belt_warning = mb_warn,
          spatial_memos = memos,
          consumed = { item = chosen_item, count = 0, quality = quality },
          remaining_in_inventory = ainv.get_item_count({ name = chosen_item, quality = quality }),
          agent_position = MCP.P(c.position),
          active_jobs = active_jobs_snapshot(agent_id, c),
        }
      end
    end

    local tile_diag = MCP.diagnose_placement_failure(surface, force, proto, x, y, dir, blocked_by, true)
    if not near_free and tile_diag and tile_diag.valid_shore_candidates and type(tile_diag.valid_shore_candidates) == "table" and tile_diag.valid_shore_candidates[1] then
      near_free = tile_diag.valid_shore_candidates[1].position
    end
    local place_hint = nil
    local fail_reason = "placement_blocked"
    if mine_failed then
      place_hint = "Existing entity could not be mined (backpack full?); use ai_configure to change chest bar, recipe, filters, or splitter priority in-place without mining."
    elseif foreign_blocker_name then
      place_hint = "replace_existing skipped because footprint contains non-own-force blocker '" .. tostring(foreign_blocker_name) .. "'; clear it first with ai_mine."
    elseif fast_replace_blocked then
      place_hint = string.format("Own-force '%s' already occupies (%.1f, %.1f) (unit_number=%s) in the same fast-replaceable group — refused to stack '%s' on top! Pass replace_existing=true for atomic fast-replace (preserves recipe & contents), or keep the existing entity.", tostring(fast_replace_blocked.name), fast_replace_blocked.position.x, fast_replace_blocked.position.y, tostring(fast_replace_blocked.unit_number or ""), tostring(name))
    elseif exact_existing then
      fail_reason = "already_placed"
      if recipe ~= nil and recipe ~= "" and exact_existing.recipe ~= recipe then
        place_hint = string.format("Identical entity already exists at (%.1f, %.1f) (unit_number=%s) with recipe '%s'; call ai_configure(unit_number=%s, recipe='%s') in-place without mining.", exact_existing.position.x, exact_existing.position.y, tostring(exact_existing.unit_number or ""), tostring(exact_existing.recipe or "none"), tostring(exact_existing.unit_number or ""), tostring(recipe))
      else
        place_hint = string.format("Identical own-force entity already exists at (%.1f, %.1f) (unit_number=%s, direction=%s); skipped without consuming items. Use ai_configure to change recipe/filters/splitter settings in-place.", exact_existing.position.x, exact_existing.position.y, tostring(exact_existing.unit_number or ""), tostring(exact_existing.direction or "none"))
      end
    elseif wrong_dir_existing then
      place_hint = string.format("Same entity already exists at (%.1f, %.1f) (unit_number=%s) facing '%s' instead of '%s'; call ai_rotate(unit_number=%s, direction='%s') in-place (or pass rotate_in_place=true for transport-belt) instead of mining.", wrong_dir_existing.position.x, wrong_dir_existing.position.y, tostring(wrong_dir_existing.unit_number or ""), tostring(wrong_dir_existing.direction or "unknown"), tostring(MCP.dir(dir)), tostring(wrong_dir_existing.unit_number or ""), tostring(MCP.dir(dir)))
    elseif same_name_blocker then
      place_hint = "Same-name entity already exists here; use ai_configure to change chest bar, recipe, filters, or splitter priority in-place without mining, or ai_rotate to turn it."
    elseif minable_blocker then
      place_hint = "Blocked by own-force minable entity (" .. tostring(minable_blocker.name) .. "); pass replace_existing=true or remove it with ai_mine(unit_number=" .. tostring(minable_blocker.unit_number or "") .. ")."
    elseif natural_blocker then
      local bp = natural_blocker.position or { x = x, y = y }
      place_hint = string.format("Blocked by natural obstacle (%s) at (%.1f, %.1f); clear it with ai_mine(x=%.1f, y=%.1f, name='%s').", tostring(natural_blocker.name), bp.x or x, bp.y or y, bp.x or x, bp.y or y, tostring(natural_blocker.name))
    elseif tile_diag and tile_diag.hint then
      place_hint = tile_diag.hint
    end
    return {
      ok = false,
      reason = fail_reason,
      already_placed = (exact_existing ~= nil) or nil,
      same_entity_wrong_direction = (wrong_dir_existing ~= nil) or nil,
      same_group_conflict = (fast_replace_blocked ~= nil) or nil,
      existing_entity = exact_existing or wrong_dir_existing or fast_replace_blocked or nil,
      failure_detail = tile_diag and tile_diag.failure_detail or nil,
      tile = tile_diag and tile_diag.tile or nil,
      name = name,
      position = { x = x, y = y },
      blocked_by = (#blocked_by > 0) and MCP.arr(blocked_by) or nil,
      blocked_by_self = only_self or nil,
      sidestep_position = sidestep_pos,
      valid_shore_candidates = tile_diag and tile_diag.valid_shore_candidates or nil,
      nearest_free_position = near_free,
      replaced = (#replaced_list > 0) and MCP.arr(replaced_list) or nil,
      rolled_back_belts = (rolled_back_belts > 0) and rolled_back_belts or nil,
      mine_failed = mine_failed or nil,
      hint = place_hint,
    }
  end

  if have < chosen_count then
    local cq = find_crafting_queue_match(c, chosen_item)
    return {
      ok = false,
      reason = "missing_item",
      name = name,
      item = chosen_item,
      quality = quality,
      required = chosen_count,
      available = have,
      in_crafting_queue = cq ~= nil or nil,
      crafting_queue_index = cq and cq.index or nil,
      crafting_queue_count = cq and cq.count or nil,
      hint = cq
        and string.format("'%s' is currently in crafting_queue (slot #%d, count=%d); call ai_wait(until=['craft']) before placing.", chosen_item, cq.index, cq.count)
        or string.format("Missing '%s' in inventory (have %d, need %d); craft with ai_craft or fetch from chests before placing.", chosen_item, have, chosen_count),
    }
  end

  -- Fair-play self-entrapment guard: before placing a player-colliding building right next to the AI Engineer,
  -- check if placing it would seal the engineer inside a 0-exit 1x1 dead pocket. If so, ask Rust auto_walk to
  -- physically step out BEFORE placing (zero teleport!).
  if args.prevent_entrapment == true then
    local collides_player = false
    pcall(function()
      local cm = proto.collision_mask
      if cm and cm.layers and (cm.layers.player or cm.layers.object) then
        collides_player = true
      end
    end)
    if proto.type == "transport-belt" or proto.type == "underground-belt" or proto.type == "splitter" or proto.type == "loader" or proto.type == "loader-1x1" then
      collides_player = false
    end
    local cx, cy = c.position.x, c.position.y
    local d_snap = math.sqrt((snap_x - cx)^2 + (snap_y - cy)^2)
    if collides_player and d_snap <= (ent_radius + 2.5) then
      local trapped_escape = nil
      pcall(function()
        local pad = 0.22
        local ex1, ey1, ex2, ey2 = p_tx1 - pad, p_ty1 - pad, p_tx2 + pad, p_ty2 + pad
        local step = 0.5
        local R = 5 -- 2.5 tiles escape radius (11x11 max = 121 cells, early-exits in 5 steps in open ground)
        local walkable_cache = {}
        local function is_cell_free(ix, iy, block_new)
          local px, py = cx + ix * step, cy + iy * step
          if block_new and (px >= ex1 and px <= ex2 and py >= ey1 and py <= ey2) then
            return false
          end
          local key = ix * 32 + iy
          local cached = walkable_cache[key]
          if cached ~= nil then return cached end
          local ok = surface.can_place_entity({ name = "character", position = { px, py }, force = force })
          walkable_cache[key] = ok
          return ok
        end
        local function bfs_escape(block_new)
          local vis = { [0] = true }
          local qx, qy = { 0 }, { 0 }
          local head = 1
          while head <= #qx do
            local ux, uy = qx[head], qy[head]
            head = head + 1
            if math.abs(ux) >= R or math.abs(uy) >= R then
              return { x = cx + ux * step, y = cy + uy * step }
            end
            local dirs = { { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }
            for _, d in ipairs(dirs) do
              local nx, ny = ux + d[1], uy + d[2]
              if math.abs(nx) <= R and math.abs(ny) <= R then
                local k = nx * 32 + ny
                if not vis[k] and is_cell_free(nx, ny, block_new) then
                  vis[k] = true
                  qx[#qx + 1] = nx
                  qy[#qy + 1] = ny
                end
              end
            end
          end
          return nil
        end
        -- Fast path: if character can still escape WITH the new entity placed, no entrapment!
        if not bfs_escape(true) then
          local esc = bfs_escape(false)
          if esc and MCP.is_charted(surface, force, esc.x, esc.y) then
            local sp = surface.find_non_colliding_position("character", { esc.x, esc.y }, 1.5, 0.25)
            if sp and MCP.is_charted(surface, force, sp.x, sp.y) then
              trapped_escape = MCP.P(sp)
            else
              trapped_escape = MCP.P(esc)
            end
          end
        end
      end)
      if trapped_escape then
        return {
          ok = false,
          reason = "placement_blocked",
          name = name,
          position = { x = x, y = y },
          blocked_by_self = true,
          blocked_by_self_entrapment = true,
          sidestep_position = trapped_escape,
          hint = string.format("Placing '%s' at (%.1f, %.1f) would seal the AI Engineer into a 0-exit 1x1 pocket; stepping out to (%.1f, %.1f) first.", name, x, y, trapped_escape.x, trapped_escape.y),
        }
      end
    end
  end

  local removed = ainv.remove({ name = chosen_item, count = chosen_count, quality = quality })
  if removed < chosen_count then
    if removed > 0 then ainv.insert({ name = chosen_item, count = removed, quality = quality }) end
    return { ok = false, reason = "missing_item", item = chosen_item, required = chosen_count }
  end

  local spec = {
    name = name,
    position = { x, y },
    direction = dir,
    force = force,
    raise_built = true,
    create_build_effect_smoke = true,
  }
  if use_fast_replace then
    spec.fast_replace = true
    spec.spill = false
  end
  if belt_type ~= nil then spec.type = belt_type end
  if quality ~= "normal" then spec.quality = quality end
  local fr_old_name = (use_fast_replace and fast_replace_target and fast_replace_target.valid) and fast_replace_target.name or nil
  local fr_old_pos = (use_fast_replace and fast_replace_target and fast_replace_target.valid) and MCP.P(fast_replace_target.position) or nil
  local created = surface.create_entity(spec)
  if not created or not created.valid then
    ainv.insert({ name = chosen_item, count = chosen_count, quality = quality })
    return { ok = false, reason = "create_failed", name = name }
  end
  if use_fast_replace and fast_replace_return_item then
    -- Fair-play item conservation: return the replaced lower/other-tier entity item to AI backpack
    ainv.insert({ name = fast_replace_return_item, count = fast_replace_return_count, quality = fast_replace_return_quality })
    replaced_list[#replaced_list + 1] = {
      name = fr_old_name or fast_replace_return_item,
      position = fr_old_pos or MCP.P(created.position),
      fast_replaced = true,
    }
  end

  local applied_recipe = nil
  local recipe_warning = nil
  if recipe ~= nil and recipe ~= "" then
    pcall(function()
      created.set_recipe(recipe)
      local actual_r = created.get_recipe()
      if actual_r then applied_recipe = actual_r.name end
    end)
    if applied_recipe ~= recipe then
      recipe_warning = "requested recipe '" .. tostring(recipe) .. "' could not be applied to " .. tostring(created.name)
    end
  elseif created.type == "assembling-machine" then
    pcall(function()
      local actual_r = created.get_recipe()
      if actual_r then
        applied_recipe = actual_r.name
      elseif not created.prototype.fixed_recipe then
        recipe_warning = "no_recipe_set"
      end
    end)
  end
  if ent.bar ~= nil then
    pcall(function()
      local cinv = created.get_inventory(defines.inventory.chest)
      if cinv and cinv.supports_bar() then cinv.set_bar(math.floor(tonumber(ent.bar)) + 1) end
    end)
  end
  local filter_warning = nil
  local def_fq = ent.default_quality or args.default_quality
  local def_fc = ent.default_comparator or args.default_comparator
  if created.type == "inserter" then
    if type(ent.filters) == "table" then
      pcall(function()
        local slot_count = created.filter_slot_count or 0
        local bad = {}
        local valid_f = {}
        for _, raw_f in ipairs(ent.filters) do
          local parsed, ferr, fval = MCP.parse_item_filter(raw_f, def_fq, def_fc)
          if parsed then
            valid_f[#valid_f + 1] = parsed
          else
            bad[#bad + 1] = tostring(ferr) .. (fval and (":" .. tostring(fval)) or "")
          end
        end
        if #bad > 0 then
          filter_warning = "invalid_item_filter: " .. table.concat(bad, ", ")
        elseif #valid_f > slot_count then
          filter_warning = string.format("too_many_filters: requested %d, max %d", #valid_f, slot_count)
        end
        if #valid_f > 0 and slot_count > 0 then
          created.use_filters = true
          for idx = 1, math.min(#valid_f, slot_count) do
            created.set_filter(idx, valid_f[idx])
          end
        end
      end)
    end
    if type(ent.filter_mode) == "string" then
      local fm = string.lower(ent.filter_mode)
      if fm == "whitelist" or fm == "blacklist" then
        pcall(function() created.inserter_filter_mode = fm end)
      end
    end
    if ent.override_stack_size ~= nil then
      local oss = math.floor(tonumber(ent.override_stack_size) or -1)
      if oss >= 0 then
        pcall(function() created.inserter_stack_size_override = oss end)
      end
    end
  elseif type(ent.filters) == "table" then
    pcall(function()
      created.use_filters = true
      for idx, raw_f in ipairs(ent.filters) do
        local parsed = MCP.parse_item_filter(raw_f, def_fq, def_fc)
        if parsed then created.set_filter(idx, parsed) end
      end
    end)
  end
  if created.type == "splitter" or created.type == "lane-splitter" then
    pcall(function()
      if type(ent.input_priority) == "string" then
        local p = string.lower(ent.input_priority)
        if p == "left" or p == "right" or p == "none" then created.splitter_input_priority = p end
      end
      if type(ent.output_priority) == "string" then
        local p = string.lower(ent.output_priority)
        if p == "left" or p == "right" or p == "none" then created.splitter_output_priority = p end
      end
      local raw_sf = ent.splitter_filter
      if raw_sf == nil then raw_sf = ent.filter end
      if raw_sf ~= nil and raw_sf ~= false and not (type(raw_sf) == "string" and (raw_sf == "" or string.lower(raw_sf) == "none")) then
        local parsed, ferr, fval = MCP.parse_item_filter(raw_sf, def_fq, def_fc)
        if parsed then
          created.splitter_filter = parsed
        else
          filter_warning = tostring(ferr) .. (fval and (":" .. tostring(fval)) or "")
        end
      end
    end)
  end

  ensure_tick_pilot()
  local unlocked = record_fair_play_trigger(c, "build", created.name, 1, args._stream_fx == true)
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = "放置 " .. MCP.cn_name(name),
    icon = "item/" .. chosen_item,
    hold_secs = 2.0,
  })
  if args._stream_fx then
    draw_place_fx(rec, surface, force, created, name)
  end
  local ent_out = {
    name = created.name,
    unit_number = created.unit_number,
    position = MCP.P(created.position),
    direction = MCP.dir(created.direction),
    recipe = applied_recipe,
    recipe_warning = recipe_warning,
  }
  if created.type == "container" or created.type == "logistic-container" then
    pcall(function()
      local cinv = created.get_inventory(defines.inventory.chest)
      if cinv and cinv.valid then
        ent_out.inventory_size = #cinv
        if cinv.supports_bar() then
          local b = cinv.get_bar()
          ent_out.bar_limited = (b <= #cinv)
          ent_out.usable_slots = (b <= #cinv) and (b - 1) or #cinv
          if b <= #cinv then ent_out.bar = b - 1 end
        end
      end
    end)
  elseif created.type == "underground-belt" then
    pcall(function()
      ent_out.belt_to_ground_type = created.belt_to_ground_type
      local nb = created.underground_belt_neighbour
      if nb and nb.valid then
        ent_out.underground_neighbour = { unit_number = nb.unit_number, position = MCP.P(nb.position) }
        local do_clear_span = (ent.clear_span ~= nil and ent.clear_span == true) or (ent.clear_span == nil and args.clear_span ~= false)
        if do_clear_span then
          local p1, p2 = created.position, nb.position
          local dx, dy = p2.x - p1.x, p2.y - p1.y
          local steps = math.floor(math.max(math.abs(dx), math.abs(dy)) + 0.5)
          if (math.abs(dx) < 0.1 or math.abs(dy) < 0.1) and steps >= 2 and steps <= 16 then
            local sx = dx > 0.1 and 1 or (dx < -0.1 and -1 or 0)
            local sy = dy > 0.1 and 1 or (dy < -0.1 and -1 or 0)
            local px_off, py_off = -sy, sx
            local axis_dir = created.direction
            local cleared_pos, ordered_pos = {}, {}
            local reach = (c.reach_distance or 10) + 0.75
            for k = 1, steps - 1 do
              local tx, ty = p1.x + sx * k, p1.y + sy * k
              local belts = surface.find_entities_filtered({ force = force, type = "transport-belt", position = { x = tx, y = ty }, radius = 0.45 })
              local mid = belts[1]
              if mid and mid.valid and mid.direction == axis_dir then
                -- Skip if perpendicular side-loading belt/underground/splitter or inserter interacts with this tile
                local has_branch = false
                for _, sgn in ipairs({ -1, 1 }) do
                  local nx, ny = tx + px_off * sgn, ty + py_off * sgn
                  local side = surface.find_entities_filtered({ force = force, type = { "transport-belt", "underground-belt", "splitter" }, position = { x = nx, y = ny }, radius = 0.45 })
                  for _, se in ipairs(side) do
                    if se.valid then
                      local dv = MCP.dir_vec(se.direction)
                      if dv and math.abs((se.position.x + dv.x) - tx) < 0.6 and math.abs((se.position.y + dv.y) - ty) < 0.6 then
                        has_branch = true
                        break
                      end
                    end
                  end
                  if has_branch then break end
                end
                if not has_branch then
                  local ins = surface.find_entities_filtered({ force = force, type = "inserter", position = { x = tx, y = ty }, radius = 2.5 })
                  for _, ie in ipairs(ins) do
                    if ie.valid then
                      local dp, pp = ie.drop_position, ie.pickup_position
                      if (dp and math.abs(dp.x - tx) < 0.6 and math.abs(dp.y - ty) < 0.6)
                        or (pp and math.abs(pp.x - tx) < 0.6 and math.abs(pp.y - ty) < 0.6)
                      then
                        has_branch = true
                        break
                      end
                    end
                  end
                end
                if not has_branch then
                  local d_ch = math.sqrt((tx - c.position.x) ^ 2 + (ty - c.position.y) ^ 2)
                  if d_ch <= reach and c.mine_entity(mid, false) then
                    cleared_pos[#cleared_pos + 1] = MCP.P({ x = tx, y = ty })
                  elseif mid.valid and mid.order_deconstruction(force) then
                    ordered_pos[#ordered_pos + 1] = MCP.P({ x = tx, y = ty })
                  end
                end
              end
            end
            if #cleared_pos > 0 then
              ent_out.cleared_span_count = #cleared_pos
              ent_out.cleared_span_positions = MCP.arr(cleared_pos)
            end
            if #ordered_pos > 0 then
              ent_out.deconstruct_span_count = #ordered_pos
              ent_out.deconstruct_span_positions = MCP.arr(ordered_pos)
            end
          end
        end
      end
    end)
  elseif created.type == "pipe-to-ground" then
    pcall(function()
      local pinfo = MCP.inspect_underground_pipe(surface, force, created)
      ent_out.pipe_to_ground = pinfo
      local do_clear_span = (ent.clear_span ~= nil and ent.clear_span == true) or (ent.clear_span == nil and args.clear_span ~= false)
      local nb_pos = pinfo and pinfo.paired and ((pinfo.partner and pinfo.partner.position) or (pinfo.neighbour and pinfo.neighbour.position)) or nil
      if do_clear_span and nb_pos then
        local p1, p2 = created.position, nb_pos
        local dx, dy = p2.x - p1.x, p2.y - p1.y
        local steps = math.floor(math.max(math.abs(dx), math.abs(dy)) + 0.5)
        if (math.abs(dx) < 0.1 or math.abs(dy) < 0.1) and steps >= 2 and steps <= 16 then
          local sx = dx > 0.1 and 1 or (dx < -0.1 and -1 or 0)
          local sy = dy > 0.1 and 1 or (dy < -0.1 and -1 or 0)
          local px_off, py_off = -sy, sx
          local cleared_pos, ordered_pos = {}, {}
          local reach = (c.reach_distance or 10) + 0.75
          for k = 1, steps - 1 do
            local tx, ty = p1.x + sx * k, p1.y + sy * k
            local pipes = surface.find_entities_filtered({ force = force, type = "pipe", position = { x = tx, y = ty }, radius = 0.45 })
            local mid = pipes[1]
            if mid and mid.valid then
              -- Skip if either perpendicular neighbor is a fluid-bearing entity (T-junction / machine branch)
              local has_branch = false
              for _, sgn in ipairs({ -1, 1 }) do
                local nx, ny = tx + px_off * sgn, ty + py_off * sgn
                local side = surface.find_entities_filtered({ force = force, position = { x = nx, y = ny }, radius = 0.45 })
                for _, se in ipairs(side) do
                  if se.valid and se ~= mid then
                    local fc = 0
                    pcall(function() fc = se.fluids_count or 0 end)
                    if fc > 0 then
                      has_branch = true
                      break
                    end
                  end
                end
                if has_branch then break end
              end
              if not has_branch then
                local d_ch = math.sqrt((tx - c.position.x) ^ 2 + (ty - c.position.y) ^ 2)
                if d_ch <= reach and c.mine_entity(mid, false) then
                  cleared_pos[#cleared_pos + 1] = MCP.P({ x = tx, y = ty })
                elseif mid.valid and mid.order_deconstruction(force) then
                  ordered_pos[#ordered_pos + 1] = MCP.P({ x = tx, y = ty })
                end
              end
            end
          end
          if #cleared_pos > 0 then
            ent_out.cleared_span_count = #cleared_pos
            ent_out.cleared_span_positions = MCP.arr(cleared_pos)
          end
          if #ordered_pos > 0 then
            ent_out.deconstruct_span_count = #ordered_pos
            ent_out.deconstruct_span_positions = MCP.arr(ordered_pos)
          end
        end
      end
    end)
  elseif created.type == "loader" or created.type == "loader-1x1" then
    pcall(function() ent_out.loader_type = created.loader_type end)
  elseif created.type == "splitter" or created.type == "lane-splitter" then
    pcall(function()
      ent_out.input_priority = created.splitter_input_priority
      ent_out.output_priority = created.splitter_output_priority
      local sf = MCP.serialize_item_filter(created.splitter_filter)
      if sf and sf.name then
        ent_out.splitter_filter = sf.name
        ent_out.splitter_filter_detail = sf
      end
      if filter_warning then ent_out.filter_warning = filter_warning end
    end)
  elseif created.type == "inserter" then
    pcall(function()
      if created.use_filters then
        ent_out.use_filters = true
        ent_out.filter_mode = created.inserter_filter_mode
        local flt = {}
        local flt_det = {}
        local n = created.filter_slot_count or 0
        for idx = 1, n do
          local sf = MCP.serialize_item_filter(created.get_filter(idx), idx)
          if sf and sf.name then
            flt[#flt + 1] = sf.name
            flt_det[#flt_det + 1] = sf
          end
        end
        ent_out.filters = MCP.arr(flt)
        ent_out.filter_details = MCP.arr(flt_det)
      end
      if (created.inserter_stack_size_override or 0) > 0 then
        ent_out.override_stack_size = created.inserter_stack_size_override
      end
      if filter_warning then ent_out.filter_warning = filter_warning end
    end)
    pcall(function()
      local ins_info = MCP.inspect_inserter_targets(surface, force, created)
      if ins_info then
        ent_out.pickup_position = ins_info.pickup_position
        ent_out.drop_position = ins_info.drop_position
        ent_out.pickup_target = ins_info.pickup_target
        ent_out.drop_target = ins_info.drop_target
        local p_name = (type(ins_info.pickup_target) == "string" and ins_info.pickup_target)
          or (type(ins_info.pickup_target) == "table" and ins_info.pickup_target.name)
          or nil
        local d_name = (type(ins_info.drop_target) == "string" and ins_info.drop_target)
          or (type(ins_info.drop_target) == "table" and ins_info.drop_target.name)
          or nil
        local p_lbl = p_name
          or (ins_info.pickup_position and string.format("empty(%.1f,%.1f)", ins_info.pickup_position.x, ins_info.pickup_position.y))
          or "empty"
        local d_lbl = d_name
          or (ins_info.drop_position and string.format("empty(%.1f,%.1f)", ins_info.drop_position.x, ins_info.drop_position.y))
          or "empty"
        ent_out.flow_summary = p_lbl .. " -> " .. d_lbl
        if ins_info.issue then
          ent_out.inserter_warning = ins_info.issue
          if ins_info.nearby_unreached_pickup then
            ent_out.nearby_unreached_pickup = ins_info.nearby_unreached_pickup
          end
        end
      end
      -- Real-time mixed-belt contamination guard on inserter pickup/drop
      local mb_warn = MCP.check_belt_contamination_risk(surface, force, created)
      if mb_warn then
        ent_out.mixed_belt_warning = mb_warn
      end
    end)
  elseif created.type == "transport-belt" or created.type == "underground-belt" or created.type == "splitter" or created.type == "mining-drill" then
    pcall(function()
      local mb_warn = MCP.check_belt_contamination_risk(surface, force, created)
      if mb_warn then
        ent_out.mixed_belt_warning = mb_warn
      end
    end)
  end
  pcall(function()
    local function grid_has_power_source(pole_ent, net_id)
      local p_ent = pole_ent
      if not p_ent then
        local near_poles = surface.find_entities_filtered({ force = force, type = "electric-pole", position = created.position, radius = 18 })
        for _, np in ipairs(near_poles) do
          if np.valid and np.electric_network_id == net_id then p_ent = np break end
        end
      end
      -- Factorio 2.1: electric_network_id is 1-based while LuaElectricSubNetwork.id is 0-based!
      -- Keep the two ID namespaces strictly separate so consecutive IDs (e.g. N and N+1) never collide.
      local net_ids = { [net_id] = true }
      local sub_ids = {}
      local parent_net = nil
      if p_ent and p_ent.valid then
        pcall(function()
          local sub = p_ent.electric_network
          if sub then
            if sub.id ~= nil then sub_ids[sub.id] = true end
            parent_net = sub.parent_network
            if parent_net then
              for _, subn in pairs(parent_net.sub_networks or {}) do
                if subn.id ~= nil then sub_ids[subn.id] = true end
              end
            end
          end
        end)
        if parent_net then
          local sat = nil
          pcall(function()
            local fl = parent_net.flow_last_tick
            if fl and fl.consumption_satisfaction ~= nil then sat = fl.consumption_satisfaction end
          end)
          if sat and sat > 0 then return true end
        end
        local stats = (parent_net and parent_net.statistics) or p_ent.electric_network_statistics
        if stats then
          local prod = 0
          pcall(function()
            for pname in pairs(stats.output_counts or {}) do
              prod = prod + (stats.get_flow_count({ name = pname, category = "output", precision_index = defines.flow_precision_index.five_seconds }) or 0)
            end
          end)
          if prod > 0 then return true end
        end
      end
      local gens = surface.find_entities_filtered({
        force = force,
        type = { "generator", "solar-panel", "accumulator", "fusion-generator", "electric-energy-interface" },
      })
      for _, g in ipairs(gens) do
        if g.valid and g.electric_network_id then
          if net_ids[g.electric_network_id] then
            return true
          end
          if next(sub_ids) then
            local matched_sub = false
            pcall(function()
              local gsub = g.electric_network
              if gsub and gsub.id ~= nil and sub_ids[gsub.id] then matched_sub = true end
            end)
            if matched_sub then return true end
          end
        end
      end
      return false
    end

    if created.type == "electric-pole" then
      local nid = created.electric_network_id
      local reach = 7.5
      pcall(function()
        local r = created.prototype.get_max_wire_distance(created.quality)
        if type(r) == "number" and r > 0 then reach = r end
      end)
      ent_out.max_wire_distance = MCP.round(reach, 2)
      local conn_cnt = nil
      pcall(function()
        local cid = defines.wire_connector_id and defines.wire_connector_id.pole_copper
        if cid then
          local wc = created.get_wire_connector(cid, false)
          if wc and wc.connection_count ~= nil then conn_cnt = wc.connection_count end
        end
      end)
      if conn_cnt ~= nil then ent_out.connected_poles_count = conn_cnt end
      if nid ~= nil then
        ent_out.electric_network_id = nid
        local has_gen = grid_has_power_source(created, nid)
        ent_out.grid_has_power = has_gen
        if not has_gen then
          ent_out.grid_warning = "unpowered_island"
          -- Locate nearest charted powered pole so callers can immediately place a bridge pole
          pcall(function()
            local cx, cy = created.position.x, created.position.y
            local best, best_d2 = nil, 1e18
            local net_cache = { [nid] = false }
            local cid = defines.wire_connector_id and defines.wire_connector_id.pole_copper
            for _, pe in ipairs(surface.find_entities_filtered({ force = force, type = "electric-pole" })) do
              if pe.valid and pe.unit_number ~= created.unit_number and pe.electric_network_id ~= nil
                and MCP.is_charted(surface, force, pe.position.x, pe.position.y)
              then
                local pnid = pe.electric_network_id
                local pgen = net_cache[pnid]
                if pgen == nil then
                  pgen = grid_has_power_source(pe, pnid)
                  net_cache[pnid] = pgen
                end
                if pgen then
                  local dx, dy = cx - pe.position.x, cy - pe.position.y
                  local d2 = dx * dx + dy * dy
                  if d2 < best_d2 then best = pe; best_d2 = d2 end
                end
              end
            end
            if best then
              local dist = math.sqrt(best_d2)
              local breach = 7.5
              pcall(function()
                local r = best.prototype.get_max_wire_distance(best.quality)
                if type(r) == "number" and r > 0 then breach = r end
              end)
              local bconn = 0
              if cid then
                pcall(function()
                  local wc = best.get_wire_connector(cid, false)
                  if wc and wc.connection_count then bconn = wc.connection_count end
                end)
              end
              local eff = math.min(reach, breach)
              ent_out.nearest_powered_pole = {
                name = best.name,
                position = MCP.P(best.position),
                distance = MCP.round(dist, 2),
                effective_wire_reach = MCP.round(eff, 2),
                copper_connections = bconn,
                network_id = best.electric_network_id,
              }
              if dist <= eff * 2.0 and bconn < 5 then
                local mx = math.floor((cx + best.position.x) * 0.5) + 0.5
                local my = math.floor((cy + best.position.y) * 0.5) + 0.5
                local bpos = { x = mx, y = my }
                pcall(function()
                  if not surface.can_place_entity({ name = created.name, position = { mx, my }, force = force }) then
                    local alt = surface.find_non_colliding_position(created.name, { mx, my }, 2.5, 0.5)
                    if alt and MCP.is_charted(surface, force, alt.x, alt.y) then bpos = MCP.P(alt) end
                  end
                end)
                ent_out.suggested_bridge_position = bpos
                ent_out.grid_hint = string.format(
                  "Placed %s at (%.1f, %.1f) is an unpowered island (nearest powered %s at (%.1f, %.1f) is %.2f tiles away, max wire reach %.1f). Place a bridge pole near (%.1f, %.1f).",
                  created.name, cx, cy, best.name, best.position.x, best.position.y, dist, eff, bpos.x, bpos.y
                )
              elseif bconn >= 5 and dist <= eff + 0.01 then
                ent_out.grid_hint = string.format(
                  "Placed %s at (%.1f, %.1f) did not connect because nearest powered %s at (%.1f, %.1f) already has %d/5 copper wire connections.",
                  created.name, cx, cy, best.name, best.position.x, best.position.y, bconn
                )
              else
                ent_out.grid_hint = string.format(
                  "Placed %s at (%.1f, %.1f) is an unpowered island: nearest powered %s at (%.1f, %.1f) is %.2f tiles away (max wire reach %.1f).",
                  created.name, cx, cy, best.name, best.position.x, best.position.y, dist, eff
                )
              end
            end
          end)
        end
      end
    else
      local ep = created.prototype.electric_energy_source_prototype
      if ep ~= nil then
        local nid = created.electric_network_id
        local has_pole = (nid ~= nil)
        ent_out.powered = has_pole
        if has_pole then
          ent_out.electric_network_id = nid
          local has_gen = grid_has_power_source(nil, nid)
          ent_out.grid_has_power = has_gen
          if not has_gen then
            ent_out.grid_warning = "unpowered_island"
          end
        else
          ent_out.power_warning = "no_electric_pole_coverage"
        end
      end
      -- Zero-cheat roboport suicide-bridge guard: warn immediately if a newly placed roboport's
      -- construction zone overlaps charted enemy spawners/worms or active attack/destruction alerts.
      if created.type == "roboport" then
        pcall(function()
          local cr = 25
          if created.logistic_cell and created.logistic_cell.valid and created.logistic_cell.construction_radius then
            cr = created.logistic_cell.construction_radius
          end
          local reach = cr + 8
          local rx, ry = created.position.x, created.position.y
          local box = { { rx - reach, ry - reach }, { rx + reach, ry + reach } }
          local fair = args._fair_play == true
          local enemies = surface.find_entities_filtered({ area = box, type = { "unit-spawner", "turret" } })
          local sp_cnt, wm_cnt = 0, 0
          local first_threat = nil
          for _, en in ipairs(enemies) do
            if en.valid and en.force ~= force and (not fair or MCP.can_see(surface, force, en)) then
              if en.type == "unit-spawner" then sp_cnt = sp_cnt + 1 else wm_cnt = wm_cnt + 1 end
              if not first_threat then first_threat = MCP.P(en.position) end
            end
          end
          local al_cnt = 0
          local pl = nil
          for _, p in pairs(game.connected_players) do
            if p.valid and p.force == force then pl = p break end
          end
          if not pl then
            for _, p in pairs(game.players) do
              if p.valid and p.force == force then pl = p break end
            end
          end
          if pl then
            local raw = pl.get_alerts({ surface = surface })
            local by_type = raw and raw[surface.index]
            if by_type then
              for _, atype in ipairs({ defines.alert_type.entity_destroyed, defines.alert_type.entity_under_attack }) do
                if atype then
                  for _, al in ipairs(by_type[atype] or {}) do
                    if al.position and math.abs(al.position.x - rx) <= reach and math.abs(al.position.y - ry) <= reach then
                      al_cnt = al_cnt + 1
                      if not first_threat then first_threat = MCP.P(al.position) end
                    end
                  end
                end
              end
            end
          end
          if sp_cnt > 0 or wm_cnt > 0 or al_cnt > 0 then
            ent_out.roboport_hazard_warning = {
              nearby_spawners = sp_cnt,
              nearby_worms = wm_cnt,
              attack_alerts = al_cnt,
              nearest_threat_pos = first_threat,
              hint = string.format(
                "ROBOPORT HAZARD: construction zone (±%.0f) overlaps %d enemy spawner(s), %d worm(s), %d active attack alert(s) — construction bots dispatched into this zone risk wipeout! Clear nests or disconnect this roboport before expanding coverage here.",
                cr, sp_cnt, wm_cnt, al_cnt
              ),
            }
          end
        end)
      end
    end
  end)

  -- Fair-play automatic turret ammo loading: when placing an ammo-turret (e.g. gun-turret),
  -- load up to `auto_load_ammo` (default 10; pass false/0 to skip) real compatible magazines
  -- directly from the AI Engineer's own backpack (100% item conservation), or emit an explicit
  -- warning if the newly placed turret is left unloaded at 0 ammo.
  local auto_loaded_ammo = nil
  pcall(function()
    if created.valid and created.type == "ammo-turret" then
      local raw_auto = ent.auto_load_ammo
      if raw_auto == nil then raw_auto = args.auto_load_ammo end
      local want_ammo = 10
      if raw_auto == false or raw_auto == 0 then
        want_ammo = 0
      elseif type(raw_auto) == "number" then
        want_ammo = math.max(0, math.min(200, math.floor(raw_auto)))
      end
      local tinv = created.get_inventory(defines.inventory.turret_ammo)
      if want_ammo > 0 and tinv and tinv.valid and ainv and ainv.valid then
        local candidates = {}
        local req_ammo = ent.ammo_item or args.ammo_item
        if type(req_ammo) == "string" and req_ammo ~= "" then
          candidates[#candidates + 1] = req_ammo
        else
          candidates = { "uranium-rounds-magazine", "piercing-rounds-magazine", "firearm-magazine" }
        end
        for _, aname in ipairs(candidates) do
          local have = ainv.get_item_count(aname)
          if have > 0 and tinv.can_insert({ name = aname, count = 1 }) then
            local to_load = math.min(want_ammo, have)
            local removed = ainv.remove({ name = aname, count = to_load })
            if removed > 0 then
              local inserted = tinv.insert({ name = aname, count = removed })
              if inserted < removed then
                ainv.insert({ name = aname, count = removed - inserted })
              end
              if inserted > 0 then
                auto_loaded_ammo = { item = aname, count = inserted }
                ent_out.auto_loaded_ammo = auto_loaded_ammo
                break
              end
            end
          end
        end
      end
      if tinv and tinv.valid then
        local cur_ammo = 0
        for _, it in pairs(tinv.get_contents()) do cur_ammo = cur_ammo + (it.count or 0) end
        ent_out.ammo_count = cur_ammo
        if cur_ammo == 0 then
          ent_out.turret_ammo_warning = "empty_turret_no_ammo_in_backpack"
        end
      end
    end
  end)

  local place_memos = MCP.matching_spatial_memos(surface, created.position, true)
  return {
    ok = true,
    entity = ent_out,
    mixed_belt_warning = ent_out.mixed_belt_warning,
    spatial_memos = place_memos,
    applied_recipe = applied_recipe,
    recipe_warning = recipe_warning,
    auto_loaded_ammo = auto_loaded_ammo,
    consumed = { item = chosen_item, count = chosen_count, quality = quality },
    fast_replaced = use_fast_replace or nil,
    inherited_from_ghost = inherited_from_ghost or nil,
    replaced = (#replaced_list > 0) and MCP.arr(replaced_list) or nil,
    remaining_in_inventory = ainv.get_item_count({ name = chosen_item, quality = quality }),
    unlocked_technologies = (#unlocked > 0) and MCP.arr(unlocked) or nil,
    agent_position = MCP.P(c.position),
    active_jobs = active_jobs_snapshot(agent_id, c),
  }
end

-- 2.0 + 2.1 safe output/storage inventory helper:
-- NEVER uses defines.inventory.chest (id=1) on furnaces/boilers/drills because defines.inventory.fuel == 1!
local function safe_output_invs(target)
  local out = {}
  local seen = {}
  local function add_inv(inv)
    if inv and inv.valid and not seen[inv.index] then
      seen[inv.index] = true
      out[#out + 1] = inv
    end
  end
  local ok_o, oi = pcall(function() return target.get_output_inventory() end)
  if ok_o and oi and oi.valid then
    add_inv(oi)
  else
    local t = target.type
    if t == "container" or t == "logistic-container" then
      local ok_c, ci = pcall(function() return target.get_inventory(defines.inventory.chest) end)
      if ok_c then add_inv(ci) end
    elseif t == "cargo-wagon" then
      local ok_w, wi = pcall(function() return target.get_inventory(defines.inventory.cargo_wagon) end)
      if ok_w then add_inv(wi) end
    elseif t == "car" or t == "spider-vehicle" then
      local ok_v, vi = pcall(function() return target.get_inventory(defines.inventory.car_trunk) end)
      if ok_v then add_inv(vi) end
    end
  end
  -- Only read burnt_result when entity genuinely has a burner (never touches fuel slot!)
  if target.burner and defines.inventory.burnt_result then
    local ok_b, bi = pcall(function() return target.get_inventory(defines.inventory.burnt_result) end)
    if ok_b then add_inv(bi) end
  end
  return out
end

local function find_friendly_entity(s, force, pos, unit_number, x, y, want_name, prefer_fn)
  if unit_number then
    local un = tonumber(unit_number)
    -- Fast path within 64 tiles, then full-surface fallback so auto_walk reaches distant machines
    local near = s.find_entities_filtered({ force = force, position = pos, radius = 64 })
    for _, e in pairs(near) do
      if e.valid and e.unit_number == un then return e end
    end
    local all = s.find_entities_filtered({ force = force })
    for _, e in pairs(all) do
      if e.valid and e.unit_number == un then return e end
    end
  elseif x ~= nil and y ~= nil then
    local tx, ty = tonumber(x), tonumber(y)
    local hits = s.find_entities_filtered({ force = force, position = { tx, ty }, radius = 1.5 })
    local best = nil
    local best_pref, best_inside, best_d2 = false, false, math.huge
    for _, e in pairs(hits) do
      if e.valid and e.type ~= "character" then
        if not want_name or e.name == want_name then
          local pref = false
          if type(prefer_fn) == "function" then
            pcall(function() pref = prefer_fn(e) == true end)
          end
          local inside = false
          pcall(function()
            local bb = e.bounding_box
            if bb then
              inside = (tx >= bb.left_top.x - 0.05 and tx <= bb.right_bottom.x + 0.05
                and ty >= bb.left_top.y - 0.05 and ty <= bb.right_bottom.y + 0.05)
            end
          end)
          local d2 = (e.position.x - tx)^2 + (e.position.y - ty)^2
          local better = false
          if not best then
            better = true
          elseif pref ~= best_pref then
            better = pref
          elseif inside ~= best_inside then
            better = inside
          elseif d2 < best_d2 then
            better = true
          end
          if better then
            best, best_pref, best_inside, best_d2 = e, pref, inside, d2
          end
        end
      end
    end
    return best
  end
  return nil
end

-- ==================== ROTATE / FLIP OWN BUILDING IN REACH (FAIR-PLAY R KEY) ====================
if action == "rotate" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if (tx == nil or ty == nil) and type(args.position) == "table" then
    tx = tonumber(args.position.x or args.position[1])
    ty = tonumber(args.position.y or args.position[2])
  end
  local target = find_friendly_entity(s, force, c.position, args.unit_number, tx, ty, args.name)
  if not target or not target.valid then
    return { ok = false, reason = "target_entity_not_found" }
  end
  if target.force ~= force then
    return { ok = false, reason = "not_own_force" }
  end
  if not MCP.can_see(s, force, target) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local ent_r = 0.5
  pcall(function()
    local bb = target.bounding_box
    if bb then
      local ew = bb.right_bottom.x - bb.left_top.x
      local eh = bb.right_bottom.y - bb.left_top.y
      ent_r = math.sqrt(ew * ew + eh * eh) * 0.5
    end
  end)
  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > rd + ent_r + 0.5 then
    return {
      ok = false,
      reason = "out_of_reach",
      target = { name = target.name, unit_number = target.unit_number },
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end

  local before_dir = nil
  pcall(function() before_dir = target.direction end)
  local before_btype = nil
  if target.type == "underground-belt" then
    pcall(function() before_btype = target.belt_to_ground_type end)
  elseif target.type == "loader" or target.type == "loader-1x1" then
    pcall(function() before_btype = target.loader_type end)
  end

  local want_dir = nil
  if args.direction ~= nil then
    if type(args.direction) == "number" then
      want_dir = math.floor(args.direction) % 16
    elseif type(args.direction) == "string" and args.direction ~= "" then
      local d = defines.direction[string.lower(args.direction)]
      if d == nil then
        return { ok = false, reason = "invalid_direction", direction = tostring(args.direction) }
      end
      want_dir = d
    end
  end
  local raw_wt = args.type
  if raw_wt == nil then raw_wt = args.belt_to_ground_type end
  if raw_wt == nil then raw_wt = args.underground_type end
  if raw_wt == nil then raw_wt = args.loader_type end
  local want_type = nil
  if raw_wt ~= nil and raw_wt ~= "" then
    local low_wt = string.lower(tostring(raw_wt))
    if low_wt ~= "input" and low_wt ~= "output" then
      return { ok = false, reason = "invalid_underground_type", type = tostring(raw_wt), expected = MCP.arr({ "input", "output" }) }
    end
    want_type = low_wt
  end

  -- Inspect live belt lanes before rotating to guard against accidentally severing a shared dual-lane line
  local carried_by_lane = nil
  local shared_lane_warning = nil
  if target.type == "transport-belt" or target.type == "underground-belt" or target.type == "splitter" then
    local left_items, right_items = {}, {}
    local has_left, has_right = false, false
    pcall(function()
      local l1 = target.get_transport_line(1)
      if l1 and l1.valid then
        for _, it in pairs(l1.get_contents() or {}) do
          if (it.count or 0) > 0 then left_items[it.name] = (left_items[it.name] or 0) + it.count; has_left = true end
        end
      end
      local l2 = target.get_transport_line(2)
      if l2 and l2.valid then
        for _, it in pairs(l2.get_contents() or {}) do
          if (it.count or 0) > 0 then right_items[it.name] = (right_items[it.name] or 0) + it.count; has_right = true end
        end
      end
    end)
    if has_left or has_right then
      carried_by_lane = { left = left_items, right = right_items }
      local distinct = {}
      local n_dist = 0
      for k, _ in pairs(left_items) do if not distinct[k] then distinct[k] = true; n_dist = n_dist + 1 end end
      for k, _ in pairs(right_items) do if not distinct[k] then distinct[k] = true; n_dist = n_dist + 1 end end
      if n_dist >= 2 then
        shared_lane_warning = "CAUTION: this belt carries distinct items across its two lanes! Verify downstream consumers on BOTH lanes are not cut off (use a splitter or bus_tap instead of turning a shared belt)."
        if args.guard_loaded_lanes == true and args.force ~= true then
          return {
            ok = false,
            reason = "loaded_belt_shared_lane_guard",
            unit_number = target.unit_number,
            name = target.name,
            position = MCP.P(target.position),
            direction = before_dir and MCP.dir(before_dir) or nil,
            carried_by_lane = carried_by_lane,
            warning = shared_lane_warning,
            hint = "Refused to rotate a loaded dual-lane belt because guard_loaded_lanes=true. Pass force=true if intentional, or place a splitter with ai_place(name='splitter', replace_belt=true).",
          }
        end
      end
    end
  end

  local reverse = (args.reverse == true)
  local rotations = 0
  local reached = true
  local fail_reason = nil

  local function read_btype()
    if target.type == "underground-belt" then
      local ok, v = pcall(function() return target.belt_to_ground_type end)
      return ok and v or nil
    elseif target.type == "loader" or target.type == "loader-1x1" then
      local ok, v = pcall(function() return target.loader_type end)
      return ok and v or nil
    end
    return nil
  end

  if want_dir ~= nil or want_type ~= nil then
    local function matches()
      local d_ok = (want_dir == nil) or (target.direction == want_dir)
      local t_ok = (want_type == nil) or (read_btype() == want_type)
      return d_ok and t_ok
    end
    if not matches() then
      reached = false
      for _ = 1, 4 do
        local ok_r, res_r = pcall(function() return target.rotate({ reverse = reverse }) end)
        if not ok_r or not res_r then
          fail_reason = "not_rotatable"
          break
        end
        rotations = rotations + 1
        if matches() then
          reached = true
          break
        end
      end
      if not reached and not fail_reason then
        fail_reason = "cannot_reach_target_orientation_by_rotate"
      end
    end
  else
    local times = math.max(1, math.min(3, math.floor(tonumber(args.times) or 1)))
    for _ = 1, times do
      local ok_r, res_r = pcall(function() return target.rotate({ reverse = reverse }) end)
      if not ok_r or not res_r then
        reached = false
        fail_reason = "not_rotatable"
        break
      end
      rotations = rotations + 1
    end
  end

  local after_dir = nil
  pcall(function() after_dir = target.direction end)
  local after_btype = read_btype()
  local nb_info = nil
  local ug_pipe_info = nil
  if target.type == "underground-belt" then
    pcall(function()
      local nb = target.underground_belt_neighbour
      if nb and nb.valid then
        nb_info = { unit_number = nb.unit_number, position = MCP.P(nb.position) }
      end
    end)
  elseif target.type == "pipe-to-ground" then
    pcall(function()
      ug_pipe_info = MCP.inspect_underground_pipe(s, force, target)
    end)
  end

  if not reached then
    local hint = nil
    if target.type == "underground-belt" then
      hint = "Factorio's native R-key flips underground belts in-place (reversing direction and input/output together). To change axis or hood side, use ai_place with replace_existing=true, direction=..., and type='input'|'output'."
    end
    return {
      ok = false,
      reason = fail_reason or "rotate_failed",
      hint = hint,
      rotations = rotations,
      entity = {
        name = target.name,
        type = target.type,
        unit_number = target.unit_number,
        position = MCP.P(target.position),
        before_direction = MCP.dir(before_dir),
        direction = MCP.dir(after_dir),
        before_belt_to_ground_type = before_btype,
        belt_to_ground_type = after_btype,
        underground_neighbour = nb_info,
      },
    }
  end

  ensure_tick_pilot()
  local cn = MCP.cn_name(target.name)
  if rotations > 0 then
    set_hud(rec, {
      state = "working",
      text = args.hud,
      auto_text = "旋转 " .. cn,
      icon = "item/" .. target.name,
      hold_secs = 2.0,
    })
    if args._stream_fx then
      MCP.fx_entity(s, force, target, "[AI] 旋转: " .. cn, { r = 0.35, g = 0.92, b = 1.0, a = 0.95 }, 210)
    end
  end

  local rot_ent_out = {
    name = target.name,
    type = target.type,
    unit_number = target.unit_number,
    position = MCP.P(target.position),
    before_direction = MCP.dir(before_dir),
    direction = MCP.dir(after_dir),
    before_belt_to_ground_type = before_btype,
    belt_to_ground_type = after_btype,
    underground_neighbour = nb_info,
    pipe_to_ground = ug_pipe_info,
  }
  if target.type == "rocket-silo" then
    local rs_info = {}
    pcall(function()
      rs_info.rocket_parts = target.rocket_parts or 0
      local sp = prototypes.entity["rocket-silo"]
      if sp and sp.rocket_parts_required then rs_info.parts_required = sp.rocket_parts_required end
      local st_rev = MCP.rev(defines.rocket_silo_status or {})
      rs_info.rocket_silo_status = st_rev[target.rocket_silo_status] or tostring(target.rocket_silo_status)
      rs_info.send_to_orbit_automatically = target.send_to_orbit_automatically
      rs_info.use_transitional_requests = target.use_transitional_requests
      local rinv = target.get_inventory(defines.inventory.rocket_silo_rocket)
      if rinv and rinv.valid then rs_info.rocket_cargo = MCP.contents(rinv) end
      if launch_result ~= nil then rs_info.launched = launch_result end
    end)
    ent_out.rocket_silo = rs_info
  end
  if target.type == "inserter" then
    pcall(function()
      local ins_info = MCP.inspect_inserter_targets(s, force, target)
      if ins_info then
        rot_ent_out.pickup_position = ins_info.pickup_position
        rot_ent_out.drop_position = ins_info.drop_position
        rot_ent_out.pickup_target = ins_info.pickup_target
        rot_ent_out.drop_target = ins_info.drop_target
        local p_name = (type(ins_info.pickup_target) == "string" and ins_info.pickup_target)
          or (type(ins_info.pickup_target) == "table" and ins_info.pickup_target.name)
          or nil
        local d_name = (type(ins_info.drop_target) == "string" and ins_info.drop_target)
          or (type(ins_info.drop_target) == "table" and ins_info.drop_target.name)
          or nil
        local p_lbl = p_name
          or (ins_info.pickup_position and string.format("empty(%.1f,%.1f)", ins_info.pickup_position.x, ins_info.pickup_position.y))
          or "empty"
        local d_lbl = d_name
          or (ins_info.drop_position and string.format("empty(%.1f,%.1f)", ins_info.drop_position.x, ins_info.drop_position.y))
          or "empty"
        rot_ent_out.flow_summary = p_lbl .. " -> " .. d_lbl
      end
    end)
  end

  local rot_mixed_warn = nil
  pcall(function()
    rot_mixed_warn = MCP.check_belt_contamination_risk(s, force, target)
    if rot_mixed_warn then
      rot_ent_out.mixed_belt_warning = rot_mixed_warn
    end
  end)
  local combined_warn = shared_lane_warning
  if rot_mixed_warn and rot_mixed_warn.hint then
    combined_warn = combined_warn and (combined_warn .. " | " .. rot_mixed_warn.hint) or rot_mixed_warn.hint
  end

  local rot_memos = MCP.matching_spatial_memos(s, target.position, true)
  return {
    ok = true,
    rotated = rotations > 0,
    rotations = rotations,
    carried_by_lane = carried_by_lane,
    warning = combined_warn,
    mixed_belt_warning = rot_mixed_warn,
    spatial_memos = rot_memos,
    entity = rot_ent_out,
    agent_position = MCP.P(c.position),
  }
end

-- ==================== CONFIGURE OWN BUILDING IN-PLACE (FAIR-PLAY GUI CLICKS) ====================
if action == "configure" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if (tx == nil or ty == nil) and type(args.position) == "table" then
    tx = tonumber(args.position.x or args.position[1])
    ty = tonumber(args.position.y or args.position[2])
  end
  local has_bar = (args.bar ~= nil) or (args.clear_bar == true)
  local has_recipe = (args.recipe ~= nil) or (args.clear_recipe == true)
  local has_filters = (args.filters ~= nil) or (args.clear_filters == true)
  local has_filter_mode = (args.filter_mode ~= nil)
  local has_stack = (args.override_stack_size ~= nil)
  local has_sp_in = (args.input_priority ~= nil)
  local has_sp_out = (args.output_priority ~= nil)
  local has_sp_filter = (args.splitter_filter ~= nil) or (args.filter ~= nil)
  local has_circuit_en = (args.circuit_enable_disable ~= nil)
  local has_circuit_cond = (type(args.circuit_condition) == "table")
  local has_logi_en = (args.connect_to_logistic_network ~= nil)
  local has_logi_cond = (type(args.logistic_condition) == "table")
  local has_read_contents = (args.read_contents ~= nil) or (args.read_hand_contents ~= nil) or (args.read_mode ~= nil)
  local has_asm_cb = (args.circuit_set_recipe ~= nil) or (args.set_recipe ~= nil)
    or (args.circuit_read_contents ~= nil) or (args.include_in_crafting ~= nil)
    or (args.circuit_read_ingredients ~= nil) or (args.read_ingredients ~= nil)
    or (args.circuit_read_recipe_finished ~= nil) or (args.read_recipe_finished ~= nil)
    or (args.circuit_recipe_finished_signal ~= nil)
    or (args.circuit_read_working ~= nil) or (args.read_working ~= nil)
    or (args.circuit_working_signal ~= nil)
  local has_const_cb = (args.constant_signals ~= nil) or (args.signals ~= nil)
    or (args.clear_signals == true) or (args.combinator_enabled ~= nil) or (args.enabled ~= nil)
  local has_comb_params = (type(args.combinator_parameters) == "table") or (type(args.parameters) == "table")
    or (args.operation ~= nil) or (type(args.conditions) == "table") or (type(args.outputs) == "table")
  local has_stop_cb = (args.send_to_train ~= nil) or (args.read_from_train ~= nil) or (args.read_stopped_train ~= nil)
    or (args.set_trains_limit ~= nil) or (args.read_trains_count ~= nil) or (args.set_priority ~= nil)
    or (args.trains_limit_signal ~= nil) or (args.trains_count_signal ~= nil)
    or (args.stopped_train_signal ~= nil) or (args.priority_signal ~= nil)
  local has_roboport_cb = (args.read_robot_stats ~= nil) or (args.read_logistics ~= nil) or (args.read_items_mode ~= nil)
    or (args.available_logistic_output_signal ~= nil) or (args.total_logistic_output_signal ~= nil)
    or (args.available_construction_output_signal ~= nil) or (args.total_construction_output_signal ~= nil)
    or (args.roboport_count_output_signal ~= nil)
  local has_circuit = has_circuit_en or has_circuit_cond or has_logi_en or has_logi_cond
    or has_read_contents or has_asm_cb or has_const_cb or has_comb_params or has_stop_cb or has_roboport_cb
  local has_station_name = (args.station_name ~= nil) or (args.backer_name ~= nil)
  local has_trains_limit = (args.trains_limit ~= nil) or (args.clear_trains_limit == true)
  local has_priority = (args.priority ~= nil) or (args.train_stop_priority ~= nil)
  local has_color = (type(args.color) == "table")
  local has_train_stop = has_station_name or has_trains_limit or has_priority or has_stop_cb
  local has_manual_mode = (args.manual_mode ~= nil)
  local has_train_group = (args.train_group ~= nil)
  local has_schedule = (type(args.schedule) == "table") or (args.clear_schedule == true)
  local has_interrupts = (type(args.interrupts) == "table") or (args.clear_interrupts == true)
  local has_couple = (args.couple ~= nil) or (args.uncouple ~= nil)
  local has_train_ctrl = has_manual_mode or has_train_group or has_schedule or has_interrupts or has_couple
  local has_wagon_filters = (type(args.slot_filters) == "table") or (type(args.wagon_filters) == "table") or (args.clear_slot_filters == true)
  local has_rocket_silo = (args.send_to_orbit_automatically ~= nil)
    or (args.use_transitional_requests ~= nil)
    or (args.launch_rocket == true)
    or (args.create_space_platform ~= nil)
  local prefer_fn = nil
  if not args.name then
    if has_rocket_silo then
      prefer_fn = function(e) return e.type == "rocket-silo" end
    elseif has_recipe or has_asm_cb then
      prefer_fn = function(e) return e.type == "assembling-machine" end
    elseif has_const_cb then
      prefer_fn = function(e) return e.type == "constant-combinator" end
    elseif has_comb_params then
      prefer_fn = function(e)
        local t = e.type
        return t == "arithmetic-combinator" or t == "decider-combinator" or t == "selector-combinator"
      end
    elseif has_train_stop then
      prefer_fn = function(e) return e.type == "train-stop" end
    elseif has_roboport_cb then
      prefer_fn = function(e) return e.type == "roboport" end
    elseif has_train_ctrl then
      prefer_fn = function(e)
        local t = e.type
        return t == "locomotive" or t == "cargo-wagon" or t == "fluid-wagon" or t == "artillery-wagon"
      end
    elseif has_wagon_filters then
      prefer_fn = function(e) return e.type == "cargo-wagon" end
    elseif has_bar then
      prefer_fn = function(e)
        local t = e.type
        return t == "container" or t == "logistic-container" or t == "cargo-wagon" or t == "car" or t == "spider-vehicle"
      end
    elseif has_filters or has_filter_mode or has_stack then
      prefer_fn = function(e) return e.type == "inserter" end
    elseif has_sp_in or has_sp_out or has_sp_filter then
      prefer_fn = function(e) return e.type == "splitter" or e.type == "lane-splitter" end
    end
  end
  local target = find_friendly_entity(s, force, c.position, args.unit_number, tx, ty, args.name, prefer_fn)
  if not target or not target.valid then
    return { ok = false, reason = "target_entity_not_found" }
  end
  if target.force ~= force then
    return { ok = false, reason = "not_own_force" }
  end
  if not MCP.can_see(s, force, target) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local ent_r = 0.5
  pcall(function()
    local bb = target.bounding_box
    if bb then
      local ew = bb.right_bottom.x - bb.left_top.x
      local eh = bb.right_bottom.y - bb.left_top.y
      ent_r = math.sqrt(ew * ew + eh * eh) * 0.5
    end
  end)
  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > rd + ent_r + 0.5 then
    return {
      ok = false,
      reason = "out_of_reach",
      target = { name = target.name, unit_number = target.unit_number },
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end

  if not (has_bar or has_recipe or has_filters or has_filter_mode or has_stack or has_sp_in or has_sp_out or has_sp_filter or has_circuit or has_train_stop or has_color or has_train_ctrl or has_wagon_filters or has_rocket_silo) then
    return {
      ok = false,
      reason = "no_config_fields_specified",
      hint = "Provide at least one of: bar, clear_bar, recipe, clear_recipe, filters, clear_filters, filter_mode, override_stack_size, input_priority, output_priority, splitter_filter, circuit_enable_disable, circuit_condition, connect_to_logistic_network, logistic_condition, read_contents, circuit_set_recipe, circuit_read_ingredients, constant_signals, combinator_parameters, read_robot_stats, read_logistics, available_construction_output_signal, station_name, trains_limit, priority, color, manual_mode, train_group, schedule, interrupts, slot_filters, couple, uncouple, send_to_orbit_automatically, use_transitional_requests, launch_rocket, create_space_platform.",
    }
  end

  local changes = {}
  local refunded = {}
  local spilled_overflow = {}
  local cleared_held_stack = nil
  local mismatched_held_stack = nil
  local previous_bar = nil
  local bar_changed = false

  -- 1. Container inventory bar limit (strictly container/wagon/vehicle inventories — NEVER furnace fuel!)
  if has_bar then
    local inv = nil
    local t = target.type
    if t == "container" or t == "logistic-container" then
      pcall(function() inv = target.get_inventory(defines.inventory.chest) end)
    elseif t == "cargo-wagon" then
      pcall(function() inv = target.get_inventory(defines.inventory.cargo_wagon) end)
    elseif t == "car" or t == "spider-vehicle" then
      pcall(function() inv = target.get_inventory(defines.inventory.car_trunk) end)
    end
    if not inv or not inv.valid or not inv.supports_bar() then
      return {
        ok = false,
        reason = "bar_not_supported",
        entity = { name = target.name, type = target.type, unit_number = target.unit_number },
      }
    end
    local prev_sz = #inv
    local prev_b = inv.get_bar()
    previous_bar = (prev_b <= prev_sz) and (prev_b - 1) or nil
    bar_changed = true
    local clear_bar = (args.clear_bar == true)
      or (type(args.bar) == "string" and (string.lower(args.bar) == "none" or string.lower(args.bar) == "clear" or args.bar == ""))
      or (type(args.bar) == "number" and args.bar < 0)
    if clear_bar then
      inv.set_bar()
      changes[#changes + 1] = "clear_bar"
    else
      local want_slots = math.floor(tonumber(args.bar) or -1)
      if want_slots < 0 then
        return { ok = false, reason = "invalid_bar", bar = tostring(args.bar) }
      end
      local max_slots = #inv
      if want_slots >= max_slots then
        inv.set_bar()
      else
        inv.set_bar(want_slots + 1)
      end
      changes[#changes + 1] = "bar=" .. tostring(math.min(want_slots, max_slots))
    end
  end

  -- 2. Crafting machine recipe (strictly unlocked force recipes + 100% item refund to AI backpack / spill)
  if has_recipe then
    local clear_rec = (args.clear_recipe == true) or (args.recipe == "")
    local want_rec = nil
    if not clear_rec then
      want_rec = tostring(args.recipe)
      local fr = force.recipes[want_rec]
      if not fr then
        return { ok = false, reason = "unknown_recipe", recipe = want_rec }
      end
      if not fr.enabled then
        local ul = find_unlock_tech(force, want_rec)
        return {
          ok = false,
          reason = "recipe_locked",
          recipe = want_rec,
          required_tech = ul and ul.tech or nil,
          prerequisites_met = ul and ul.prerequisites_met or nil,
          missing_prerequisites = ul and ul.missing_prerequisites or nil,
          hint = (ul and ul.tech)
            and string.format("Recipe '%s' is locked; research technology '%s' first.", want_rec, ul.tech)
            or string.format("Recipe '%s' is not yet unlocked on your force.", want_rec),
        }
      end
    end
    local ok_sr, ret_items = pcall(function()
      if clear_rec then
        return target.set_recipe(nil)
      elseif args.quality ~= nil and args.quality ~= "" and args.quality ~= "normal" then
        return target.set_recipe(want_rec, tostring(args.quality))
      else
        return target.set_recipe(want_rec)
      end
    end)
    if not ok_sr then
      return {
        ok = false,
        reason = "set_recipe_failed",
        detail = tostring(ret_items),
        entity = { name = target.name, type = target.type, unit_number = target.unit_number, position = MCP.P(target.position) },
      }
    end
    -- Conserve every refunded ingredient/product item (zero deletion, zero duplication)
    if type(ret_items) == "table" then
      local ainv = c.get_main_inventory()
      for _, it in pairs(ret_items) do
        if type(it) == "table" and it.name and (it.count or 0) > 0 then
          local qname = "normal"
          if type(it.quality) == "string" then
            qname = it.quality
          elseif type(it.quality) == "table" and it.quality.name then
            qname = it.quality.name
          end
          local stack = { name = it.name, count = it.count, quality = qname }
          local inserted = 0
          if ainv and ainv.valid then
            local ok_i, n = pcall(function() return ainv.insert(stack) end)
            if ok_i and n then inserted = n end
          end
          if inserted > 0 then
            refunded[it.name] = (refunded[it.name] or 0) + inserted
          end
          local rem = it.count - inserted
          if rem > 0 then
            pcall(function()
              s.spill_item_stack({
                position = c.position,
                stack = { name = it.name, count = rem, quality = qname },
                enable_looted = true,
                force = force,
              })
            end)
            spilled_overflow[it.name] = (spilled_overflow[it.name] or 0) + rem
          end
        end
      end
    end
    local actual_rec = nil
    pcall(function()
      local ar = target.get_recipe()
      if ar then actual_rec = ar.name end
    end)
    if not clear_rec and actual_rec ~= want_rec then
      return {
        ok = false,
        reason = "recipe_not_applied",
        requested_recipe = want_rec,
        current_recipe = actual_rec,
        entity = { name = target.name, type = target.type, unit_number = target.unit_number, position = MCP.P(target.position) },
        refunded_items = next(refunded) and refunded or nil,
        spilled_overflow = next(spilled_overflow) and spilled_overflow or nil,
        agent_position = MCP.P(c.position),
        hint = string.format(
          "Recipe '%s' could not be applied to '%s' (current recipe: %s). Check machine crafting category, fluid-box mixing conflicts on connected pipes, or ingredient count limits.",
          want_rec,
          tostring(target.name),
          tostring(actual_rec or "none")
        ),
      }
    elseif clear_rec and actual_rec ~= nil then
      return {
        ok = false,
        reason = "recipe_not_cleared",
        current_recipe = actual_rec,
        entity = { name = target.name, type = target.type, unit_number = target.unit_number, position = MCP.P(target.position) },
        agent_position = MCP.P(c.position),
      }
    end
    changes[#changes + 1] = clear_rec and "clear_recipe" or ("recipe=" .. want_rec)
  end

  -- 3. Inserter filters / filter_mode / override_stack_size
  if has_filters or has_filter_mode or has_stack then
    if target.type ~= "inserter" then
      return {
        ok = false,
        reason = "not_an_inserter",
        entity = { name = target.name, type = target.type, unit_number = target.unit_number },
      }
    end
    if has_filters then
      local slot_count = 0
      pcall(function() slot_count = target.filter_slot_count or 0 end)
      local flist = (args.clear_filters == true) and {} or args.filters
      if type(flist) ~= "table" then
        return { ok = false, reason = "invalid_filters", hint = "filters must be an array of item names or {name, quality?, comparator?} objects" }
      end
      local parsed_filters = {}
      for _, raw_f in ipairs(flist) do
        local pf, ferr, fval = MCP.parse_item_filter(raw_f, args.default_quality, args.default_comparator)
        if not pf then
          return { ok = false, reason = ferr or "unknown_item_filter", item = fval }
        end
        parsed_filters[#parsed_filters + 1] = pf
      end
      for idx = 1, slot_count do
        pcall(function() target.set_filter(idx, nil) end)
      end
      if #parsed_filters == 0 then
        pcall(function() target.use_filters = false end)
        changes[#changes + 1] = "clear_filters"
      else
        if slot_count < #parsed_filters then
          return { ok = false, reason = "too_many_filters", max_slots = slot_count, requested = #parsed_filters }
        end
        pcall(function() target.use_filters = true end)
        for idx, pf in ipairs(parsed_filters) do
          target.set_filter(idx, pf)
        end
        changes[#changes + 1] = "filters(" .. tostring(#parsed_filters) .. ")"
      end
    end
    if has_filter_mode then
      local fm = string.lower(tostring(args.filter_mode))
      if fm ~= "whitelist" and fm ~= "blacklist" then
        return { ok = false, reason = "invalid_filter_mode", filter_mode = fm, expected = MCP.arr({ "whitelist", "blacklist" }) }
      end
      local ok_fm, err_fm = pcall(function() target.inserter_filter_mode = fm end)
      if not ok_fm then
        return { ok = false, reason = "filter_mode_failed", detail = tostring(err_fm) }
      end
      changes[#changes + 1] = "filter_mode=" .. fm
    end
    if has_stack then
      local oss = math.floor(tonumber(args.override_stack_size) or -1)
      if oss < 0 then
        return { ok = false, reason = "invalid_override_stack_size", override_stack_size = tostring(args.override_stack_size) }
      end
      local ok_os, err_os = pcall(function() target.inserter_stack_size_override = oss end)
      if not ok_os then
        return { ok = false, reason = "override_stack_size_failed", detail = tostring(err_os) }
      end
      changes[#changes + 1] = "stack=" .. tostring(oss)
    end
    -- Fair-play deadlock prevention: if updating filters/filter_mode leaves a mismatched item stuck in
    -- target.held_stack, transfer it directly into the AI Engineer's backpack (already verified within reach,
    -- 100% item conservation) unless caller explicitly sets clear_mismatched_held_stack=false.
    if has_filters or has_filter_mode then
      pcall(function()
        local hs = target.held_stack
        if hs and hs.valid_for_read and target.use_filters then
          local fmode = target.inserter_filter_mode or "whitelist"
          local hname = hs.name
          local hcount = hs.count or 1
          local hqual = (hs.quality and hs.quality.name) or "normal"
          local matched = false
          local n = target.filter_slot_count or 0
          for idx = 1, n do
            local f = target.get_filter(idx)
            if f and MCP.item_matches_filter(hname, hqual, f) then
              matched = true
              break
            end
          end
          local disallowed = (fmode == "blacklist") and matched or (fmode ~= "blacklist" and not matched)
          if disallowed then
            if args.clear_mismatched_held_stack ~= false then
              local ainv = c.get_main_inventory()
              local ins = (ainv and ainv.valid) and ainv.insert({ name = hname, count = hcount, quality = hqual }) or 0
              if ins > 0 then
                if ins >= hcount then
                  hs.clear()
                else
                  hs.count = hcount - ins
                end
                cleared_held_stack = { name = hname, count = ins }
                changes[#changes + 1] = "cleared_held_stack=" .. hname .. "x" .. tostring(ins)
              end
              if ins < hcount then
                mismatched_held_stack = { name = hname, count = hcount - ins, warning = "backpack_full" }
              end
            else
              mismatched_held_stack = { name = hname, count = hcount, warning = "held_stack_violates_filter" }
            end
          end
        end
      end)
    end
  end

  -- 4. Splitter input_priority / output_priority / splitter_filter
  if has_sp_in or has_sp_out or has_sp_filter then
    if target.type ~= "splitter" and target.type ~= "lane-splitter" then
      return {
        ok = false,
        reason = "not_a_splitter",
        entity = { name = target.name, type = target.type, unit_number = target.unit_number },
      }
    end
    local valid_prio = { left = true, right = true, none = true }
    if has_sp_in then
      local p = string.lower(tostring(args.input_priority))
      if not valid_prio[p] then
        return { ok = false, reason = "invalid_input_priority", input_priority = p, expected = MCP.arr({ "left", "right", "none" }) }
      end
      target.splitter_input_priority = p
      changes[#changes + 1] = "in=" .. p
    end
    if has_sp_out then
      local p = string.lower(tostring(args.output_priority))
      if not valid_prio[p] then
        return { ok = false, reason = "invalid_output_priority", output_priority = p, expected = MCP.arr({ "left", "right", "none" }) }
      end
      target.splitter_output_priority = p
      changes[#changes + 1] = "out=" .. p
    end
    if has_sp_filter then
      local raw_sf = args.splitter_filter
      if raw_sf == nil then raw_sf = args.filter end
      local clear_sf = (raw_sf == false) or (type(raw_sf) == "string" and (raw_sf == "" or string.lower(raw_sf) == "none"))
      if clear_sf then
        target.splitter_filter = nil
        changes[#changes + 1] = "clear_splitter_filter"
      else
        local pf, ferr, fval = MCP.parse_item_filter(raw_sf, args.default_quality, args.default_comparator)
        if not pf then
          return { ok = false, reason = (ferr == "unknown_item_filter" and "unknown_splitter_filter") or ferr or "unknown_splitter_filter", item = fval }
        end
        target.splitter_filter = pf
        changes[#changes + 1] = "filter=" .. pf.name .. (pf.quality and ("@" .. (pf.comparator or "=") .. pf.quality) or "")
      end
    end
  end

  local function norm_signal(sig)
    if type(sig) == "string" and sig ~= "" then
      if prototypes.fluid[sig] then return { type = "fluid", name = sig }
      elseif prototypes.item[sig] then return { type = "item", name = sig }
      else return { type = "virtual", name = sig } end
    elseif type(sig) == "table" and type(sig.name) == "string" and sig.name ~= "" then
      local st = sig.type
      if not st or st == "" then
        if prototypes.fluid[sig.name] then st = "fluid"
        elseif prototypes.item[sig.name] then st = "item"
        else st = "virtual" end
      end
      local out = { type = st, name = sig.name }
      if sig.quality and sig.quality ~= "normal" then out.quality = sig.quality end
      return out
    end
    return nil
  end

  local function norm_circuit_cond(cc)
    if type(cc) ~= "table" then return nil end
    local fs = norm_signal(cc.first_signal or cc.signal)
    if not fs then return nil end
    local comp = tostring(cc.comparator or "<")
    local cond = { first_signal = fs, comparator = comp }
    if cc.second_signal ~= nil then
      cond.second_signal = norm_signal(cc.second_signal)
    else
      cond.constant = math.floor(tonumber(cc.constant) or 0)
    end
    return cond
  end

  -- 5. Circuit network control behavior (enable/disable condition, pump/inserter thresholds, read contents, train-stop signals)
  if has_circuit then
    local ok_cb, cb = pcall(function() return target.get_or_create_control_behavior() end)
    if not ok_cb or not cb then
      return {
        ok = false,
        reason = "no_circuit_control_behavior",
        entity = { name = target.name, type = target.type, unit_number = target.unit_number },
      }
    end
    if has_circuit_en then
      local ok_e, err_e = pcall(function() cb.circuit_enable_disable = (args.circuit_enable_disable == true) end)
      if not ok_e then
        return { ok = false, reason = "circuit_enable_disable_failed", detail = tostring(err_e) }
      end
      changes[#changes + 1] = "circuit_enable=" .. tostring(args.circuit_enable_disable == true)
    end
    if has_circuit_cond then
      local cond = norm_circuit_cond(args.circuit_condition)
      if not cond then
        return { ok = false, reason = "invalid_circuit_signal", hint = "circuit_condition requires first_signal (e.g. {type:'fluid', name:'heavy-oil'} or 'heavy-oil')" }
      end
      local ok_c, err_c = pcall(function()
        if not has_circuit_en then pcall(function() cb.circuit_enable_disable = true end) end
        cb.circuit_condition = cond
      end)
      if not ok_c then
        return { ok = false, reason = "circuit_condition_failed", detail = tostring(err_c) }
      end
      changes[#changes + 1] = string.format("circuit(%s %s %s)", cond.first_signal.name, cond.comparator, tostring(cond.constant or (cond.second_signal and cond.second_signal.name) or ""))
    end
    if has_logi_en then
      local ok_le, err_le = pcall(function() cb.connect_to_logistic_network = (args.connect_to_logistic_network == true) end)
      if not ok_le then
        return { ok = false, reason = "connect_to_logistic_network_failed", detail = tostring(err_le) }
      end
      changes[#changes + 1] = "logistic_connect=" .. tostring(args.connect_to_logistic_network == true)
    end
    if has_logi_cond then
      local lcond = norm_circuit_cond(args.logistic_condition)
      if not lcond then
        return { ok = false, reason = "invalid_logistic_signal", hint = "logistic_condition requires first_signal (e.g. {type:'item', name:'iron-gear-wheel'} or 'iron-gear-wheel')" }
      end
      local ok_lc, err_lc = pcall(function()
        if not has_logi_en then pcall(function() cb.connect_to_logistic_network = true end) end
        cb.logistic_condition = lcond
      end)
      if not ok_lc then
        return { ok = false, reason = "logistic_condition_failed", detail = tostring(err_lc) }
      end
      changes[#changes + 1] = string.format("logistic(%s %s %s)", lcond.first_signal.name, lcond.comparator, tostring(lcond.constant or (lcond.second_signal and lcond.second_signal.name) or ""))
    end
    if has_read_contents then
      if args.read_hand_contents ~= nil then
        pcall(function() cb.circuit_read_hand_contents = (args.read_hand_contents == true) end)
        changes[#changes + 1] = "read_hand=" .. tostring(args.read_hand_contents == true)
      end
      if args.read_contents ~= nil then
        local rc = (args.read_contents == true)
        pcall(function() cb.read_contents = rc end)
        pcall(function() cb.circuit_read_contents = rc end)
        pcall(function() cb.circuit_read_hand_contents = rc end)
        changes[#changes + 1] = "read_contents=" .. tostring(rc)
      end
      if args.read_mode ~= nil then
        local rm = string.lower(tostring(args.read_mode))
        pcall(function()
          if target.type == "inserter" and defines.control_behavior.inserter_hand_read_mode then
            local m = defines.control_behavior.inserter_hand_read_mode[rm]
            if m then cb.circuit_hand_read_mode = m end
          elseif defines.control_behavior.transport_belt_content_read_mode then
            local m = defines.control_behavior.transport_belt_content_read_mode[rm]
            if m then cb.read_contents_mode = m end
          end
        end)
        changes[#changes + 1] = "read_mode=" .. rm
      end
    end
    if has_asm_cb then
      if target.type ~= "assembling-machine" then
        return { ok = false, reason = "not_an_assembling_machine", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
      end
      local bool_pairs = {
        { "circuit_set_recipe", args.circuit_set_recipe ~= nil and args.circuit_set_recipe or args.set_recipe },
        { "circuit_read_contents", args.circuit_read_contents },
        { "include_in_crafting", args.include_in_crafting },
        { "circuit_read_ingredients", args.circuit_read_ingredients ~= nil and args.circuit_read_ingredients or args.read_ingredients },
        { "circuit_read_recipe_finished", args.circuit_read_recipe_finished ~= nil and args.circuit_read_recipe_finished or args.read_recipe_finished },
        { "circuit_read_working", args.circuit_read_working ~= nil and args.circuit_read_working or args.read_working },
      }
      for _, pair in ipairs(bool_pairs) do
        local field, val = pair[1], pair[2]
        if val ~= nil then
          local ok_a, err_a = pcall(function() cb[field] = (val == true) end)
          if not ok_a then
            return { ok = false, reason = "assembler_circuit_failed", field = field, detail = tostring(err_a) }
          end
          changes[#changes + 1] = field .. "=" .. tostring(val == true)
        end
      end
      for _, sk in ipairs({ "circuit_recipe_finished_signal", "circuit_working_signal" }) do
        if args[sk] ~= nil then
          local raw_s = args[sk]
          if raw_s == false or raw_s == "" then
            local ok_s, err_s = pcall(function() cb[sk] = nil end)
            if not ok_s then return { ok = false, reason = "assembler_signal_failed", field = sk, detail = tostring(err_s) } end
            changes[#changes + 1] = sk .. "=nil"
          else
            local sig = norm_signal(raw_s)
            if not sig then return { ok = false, reason = "invalid_signal", field = sk } end
            local ok_s, err_s = pcall(function() cb[sk] = sig end)
            if not ok_s then return { ok = false, reason = "assembler_signal_failed", field = sk, detail = tostring(err_s) } end
            changes[#changes + 1] = sk .. "=" .. sig.name
          end
        end
      end
    end
    if has_const_cb then
      if target.type ~= "constant-combinator" then
        return { ok = false, reason = "not_a_constant_combinator", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
      end
      local en_val = args.combinator_enabled
      if en_val == nil then en_val = args.enabled end
      if en_val ~= nil then
        local ok_e, err_e = pcall(function() cb.enabled = (en_val == true) end)
        if not ok_e then return { ok = false, reason = "constant_combinator_enabled_failed", detail = tostring(err_e) } end
        changes[#changes + 1] = "enabled=" .. tostring(en_val == true)
      end
      local raw_sigs = args.constant_signals
      if raw_sigs == nil then raw_sigs = args.signals end
      if args.clear_signals == true or type(raw_sigs) == "table" then
        local sec_idx = math.max(1, math.floor(tonumber(args.section_index) or 1))
        local sec = nil
        local ok_sec, err_sec = pcall(function()
          while (cb.sections_count or 0) < sec_idx do
            cb.add_section()
          end
          sec = cb.get_section(sec_idx)
        end)
        if not ok_sec or not sec then
          return { ok = false, reason = "constant_combinator_section_failed", detail = tostring(err_sec) }
        end
        if args.section_group ~= nil then
          pcall(function() sec.group = tostring(args.section_group) end)
        end
        -- Clear existing slots in this section unless append=true
        if args.append_signals ~= true then
          pcall(function()
            local existing = sec.filters or {}
            local lim = math.max(sec.filters_count or 0, #existing)
            for i = 1, lim do pcall(function() sec.clear_slot(i) end) end
          end)
        end
        if type(raw_sigs) == "table" then
          local entries = {}
          if #raw_sigs > 0 then
            for i = 1, #raw_sigs do
              local item = raw_sigs[i]
              if type(item) == "table" then
                local sig = norm_signal(item.signal or item.value or item.name)
                local cnt = item.count
                if cnt == nil then cnt = item.min end
                local slot = tonumber(item.index or item.slot)
                if not sig then
                  return { ok = false, reason = "invalid_constant_signal", index = i }
                end
                entries[#entries + 1] = { sig = sig, count = math.floor(tonumber(cnt) or 0), slot = slot }
              end
            end
          else
            local keys = {}
            for k, _ in pairs(raw_sigs) do keys[#keys + 1] = tostring(k) end
            table.sort(keys)
            for _, k in ipairs(keys) do
              local sig = norm_signal(k)
              if sig then
                entries[#entries + 1] = { sig = sig, count = math.floor(tonumber(raw_sigs[k]) or 0), slot = nil }
              end
            end
          end
          local next_slot = 1
          if args.append_signals == true then
            pcall(function() next_slot = (sec.filters_count or 0) + 1 end)
          end
          for _, ent in ipairs(entries) do
            local slot_i = ent.slot and math.max(1, math.floor(ent.slot)) or next_slot
            next_slot = math.max(next_slot, slot_i) + 1
            local ok_s, err_s = pcall(function()
              sec.set_slot(slot_i, {
                value = { type = ent.sig.type, name = ent.sig.name, quality = ent.sig.quality or "normal" },
                min = ent.count,
              })
            end)
            if not ok_s then
              return { ok = false, reason = "constant_combinator_slot_failed", signal = ent.sig.name, detail = tostring(err_s) }
            end
          end
          changes[#changes + 1] = "signals=" .. tostring(#entries)
        elseif args.clear_signals == true then
          changes[#changes + 1] = "clear_signals"
        end
      end
    end
    if has_comb_params then
      local p_in = args.combinator_parameters or args.parameters or args
      if target.type == "arithmetic-combinator" then
        local ap = {
          operation = tostring(p_in.operation or "+"),
        }
        if p_in.first_signal ~= nil then
          ap.first_signal = norm_signal(p_in.first_signal)
        elseif p_in.first_constant ~= nil then
          ap.first_constant = math.floor(tonumber(p_in.first_constant) or 0)
        end
        if p_in.second_signal ~= nil then
          ap.second_signal = norm_signal(p_in.second_signal)
        elseif p_in.second_constant ~= nil then
          ap.second_constant = math.floor(tonumber(p_in.second_constant) or 0)
        end
        if p_in.output_signal ~= nil then
          ap.output_signal = norm_signal(p_in.output_signal)
        end
        if type(p_in.first_signal_networks) == "table" then ap.first_signal_networks = p_in.first_signal_networks end
        if type(p_in.second_signal_networks) == "table" then ap.second_signal_networks = p_in.second_signal_networks end
        local ok_ap, err_ap = pcall(function() cb.parameters = ap end)
        if not ok_ap then
          return { ok = false, reason = "arithmetic_combinator_failed", detail = tostring(err_ap) }
        end
        changes[#changes + 1] = "arithmetic(" .. ap.operation .. ")"
      elseif target.type == "decider-combinator" then
        local conds_out = {}
        local raw_conds = p_in.conditions
        if type(raw_conds) == "table" and #raw_conds > 0 then
          for i = 1, #raw_conds do
            local rc = raw_conds[i]
            if type(rc) == "table" then
              local c_row = {
                comparator = tostring(rc.comparator or "<"),
                compare_type = tostring(rc.compare_type or "and"),
              }
              if rc.first_signal ~= nil or rc.signal ~= nil then
                c_row.first_signal = norm_signal(rc.first_signal or rc.signal)
              end
              if rc.second_signal ~= nil then
                c_row.second_signal = norm_signal(rc.second_signal)
              else
                c_row.constant = math.floor(tonumber(rc.constant) or 0)
              end
              if type(rc.first_signal_networks) == "table" then c_row.first_signal_networks = rc.first_signal_networks end
              if type(rc.second_signal_networks) == "table" then c_row.second_signal_networks = rc.second_signal_networks end
              conds_out[#conds_out + 1] = c_row
            end
          end
        elseif p_in.first_signal ~= nil or p_in.signal ~= nil then
          local c_row = {
            first_signal = norm_signal(p_in.first_signal or p_in.signal),
            comparator = tostring(p_in.comparator or "<"),
          }
          if p_in.second_signal ~= nil then
            c_row.second_signal = norm_signal(p_in.second_signal)
          else
            c_row.constant = math.floor(tonumber(p_in.constant) or 0)
          end
          conds_out[1] = c_row
        end
        local outs_out = {}
        local raw_outs = p_in.outputs
        if type(raw_outs) == "table" and #raw_outs > 0 then
          for i = 1, #raw_outs do
            local ro = raw_outs[i]
            if type(ro) == "table" then
              local o_row = {
                signal = norm_signal(ro.signal or ro.output_signal),
                copy_count_from_input = (ro.copy_count_from_input ~= false),
              }
              if ro.constant ~= nil then o_row.constant = math.floor(tonumber(ro.constant) or 1) end
              if type(ro.networks) == "table" then o_row.networks = ro.networks end
              outs_out[#outs_out + 1] = o_row
            end
          end
        elseif p_in.output_signal ~= nil then
          local o_row = {
            signal = norm_signal(p_in.output_signal),
            copy_count_from_input = (p_in.copy_count_from_input ~= false),
          }
          if p_in.output_constant ~= nil then o_row.constant = math.floor(tonumber(p_in.output_constant) or 1) end
          outs_out[1] = o_row
        end
        local ok_dp, err_dp = pcall(function() cb.parameters = { conditions = conds_out, outputs = outs_out } end)
        if not ok_dp then
          return { ok = false, reason = "decider_combinator_failed", detail = tostring(err_dp) }
        end
        changes[#changes + 1] = string.format("decider(%d cond, %d out)", #conds_out, #outs_out)
      elseif target.type == "selector-combinator" then
        local sp = {
          operation = tostring(p_in.operation or "select"),
        }
        if p_in.select_max ~= nil then sp.select_max = (p_in.select_max == true) end
        if p_in.index_constant ~= nil then sp.index_constant = math.floor(tonumber(p_in.index_constant) or 0) end
        if p_in.index_signal ~= nil then sp.index_signal = norm_signal(p_in.index_signal) end
        if p_in.count_signal ~= nil then sp.count_signal = norm_signal(p_in.count_signal) end
        if p_in.random_update_interval ~= nil then sp.random_update_interval = math.max(1, math.floor(tonumber(p_in.random_update_interval) or 1)) end
        if p_in.quality_filter ~= nil then sp.quality_filter = p_in.quality_filter end
        if p_in.select_quality_from_signal ~= nil then sp.select_quality_from_signal = (p_in.select_quality_from_signal == true) end
        if p_in.quality_source_static ~= nil then sp.quality_source_static = p_in.quality_source_static end
        if p_in.quality_source_signal ~= nil then sp.quality_source_signal = norm_signal(p_in.quality_source_signal) end
        if p_in.quality_destination_signal ~= nil then sp.quality_destination_signal = norm_signal(p_in.quality_destination_signal) end
        local ok_sp, err_sp = pcall(function() cb.parameters = sp end)
        if not ok_sp then
          return { ok = false, reason = "selector_combinator_failed", detail = tostring(err_sp) }
        end
        changes[#changes + 1] = "selector(" .. sp.operation .. ")"
      else
        return {
          ok = false,
          reason = "not_a_combinator",
          entity = { name = target.name, type = target.type, unit_number = target.unit_number },
        }
      end
    end
    if has_stop_cb then
      if target.type ~= "train-stop" then
        return { ok = false, reason = "not_a_train_stop", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
      end
      for _, k in ipairs({ "send_to_train", "read_from_train", "read_stopped_train", "set_trains_limit", "read_trains_count", "set_priority" }) do
        if args[k] ~= nil then
          local ok_k, err_k = pcall(function() cb[k] = (args[k] == true) end)
          if not ok_k then
            return { ok = false, reason = "train_stop_circuit_failed", field = k, detail = tostring(err_k) }
          end
          changes[#changes + 1] = k .. "=" .. tostring(args[k] == true)
        end
      end
      for _, sk in ipairs({ "trains_limit_signal", "trains_count_signal", "stopped_train_signal", "priority_signal" }) do
        if args[sk] ~= nil then
          local sig = norm_signal(args[sk])
          if not sig then
            return { ok = false, reason = "invalid_signal", field = sk }
          end
          local ok_s, err_s = pcall(function() cb[sk] = sig end)
          if not ok_s then
            return { ok = false, reason = "train_stop_signal_failed", field = sk, detail = tostring(err_s) }
          end
          changes[#changes + 1] = sk .. "=" .. sig.name
        end
      end
    end
    if has_roboport_cb then
      if target.type ~= "roboport" then
        return { ok = false, reason = "not_a_roboport", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
      end
      if args.read_robot_stats ~= nil then
        local ok_k, err_k = pcall(function() cb.read_robot_stats = (args.read_robot_stats == true) end)
        if not ok_k then
          return { ok = false, reason = "roboport_circuit_failed", field = "read_robot_stats", detail = tostring(err_k) }
        end
        changes[#changes + 1] = "read_robot_stats=" .. tostring(args.read_robot_stats == true)
      end
      if args.read_logistics ~= nil then
        local rl = (args.read_logistics == true)
        local ok_k, err_k = pcall(function() cb.read_logistics = rl end)
        if not ok_k then
          -- Factorio 2.0/2.1 fallback via read_items_mode if read_logistics is unavailable
          local ok_m, err_m = pcall(function()
            local modes = defines.control_behavior.roboport_read_items_mode
            if modes then
              cb.read_items_mode = rl and (modes.logistics or 1) or (modes.none or 0)
            end
          end)
          if not ok_m then
            return { ok = false, reason = "roboport_circuit_failed", field = "read_logistics", detail = tostring(err_k) .. " / " .. tostring(err_m) }
          end
        end
        changes[#changes + 1] = "read_logistics=" .. tostring(rl)
      end
      if args.read_items_mode ~= nil then
        local raw_m = args.read_items_mode
        local ok_m, err_m = pcall(function()
          if type(raw_m) == "number" then
            cb.read_items_mode = math.floor(raw_m)
          else
            local modes = defines.control_behavior.roboport_read_items_mode
            local key = string.lower(tostring(raw_m))
            local val = modes and modes[key]
            if val == nil then error("unknown read_items_mode '" .. key .. "'") end
            cb.read_items_mode = val
          end
        end)
        if not ok_m then
          return { ok = false, reason = "roboport_circuit_failed", field = "read_items_mode", detail = tostring(err_m) }
        end
        changes[#changes + 1] = "read_items_mode=" .. tostring(raw_m)
      end
      for _, sk in ipairs({
        "available_logistic_output_signal",
        "total_logistic_output_signal",
        "available_construction_output_signal",
        "total_construction_output_signal",
        "roboport_count_output_signal",
      }) do
        if args[sk] ~= nil then
          local raw_s = args[sk]
          if raw_s == false or raw_s == "" then
            local ok_s, err_s = pcall(function() cb[sk] = nil end)
            if not ok_s then
              return { ok = false, reason = "roboport_signal_failed", field = sk, detail = tostring(err_s) }
            end
            changes[#changes + 1] = sk .. "=nil"
          else
            local sig = norm_signal(raw_s)
            if not sig then
              return { ok = false, reason = "invalid_signal", field = sk }
            end
            local ok_s, err_s = pcall(function() cb[sk] = sig end)
            if not ok_s then
              return { ok = false, reason = "roboport_signal_failed", field = sk, detail = tostring(err_s) }
            end
            changes[#changes + 1] = sk .. "=" .. sig.name
          end
        end
      end
    end
  end

  -- 6. Train-stop configuration (backer_name/station_name, trains_limit, priority, color)
  if has_station_name or has_trains_limit or has_priority then
    if target.type ~= "train-stop" then
      return { ok = false, reason = "not_a_train_stop", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
    end
    if has_station_name then
      local sname = tostring(args.station_name ~= nil and args.station_name or args.backer_name)
      local ok_sn, err_sn = pcall(function() target.backer_name = sname end)
      if not ok_sn then
        return { ok = false, reason = "station_name_failed", detail = tostring(err_sn) }
      end
      changes[#changes + 1] = "station=" .. sname
    end
    if has_trains_limit then
      local clear_lim = (args.clear_trains_limit == true)
        or (type(args.trains_limit) == "number" and args.trains_limit < 0)
        or (type(args.trains_limit) == "string" and (args.trains_limit == "" or string.lower(args.trains_limit) == "none"))
      if clear_lim then
        local ok_tl, err_tl = pcall(function() target.trains_limit = 4294967295 end)
        if not ok_tl then return { ok = false, reason = "trains_limit_failed", detail = tostring(err_tl) } end
        changes[#changes + 1] = "clear_trains_limit"
      else
        local tl = math.floor(tonumber(args.trains_limit) or -1)
        if tl < 0 then return { ok = false, reason = "invalid_trains_limit", trains_limit = tostring(args.trains_limit) } end
        local ok_tl, err_tl = pcall(function() target.trains_limit = tl end)
        if not ok_tl then return { ok = false, reason = "trains_limit_failed", detail = tostring(err_tl) } end
        changes[#changes + 1] = "trains_limit=" .. tostring(tl)
      end
    end
    if has_priority then
      local pr = math.floor(tonumber(args.priority ~= nil and args.priority or args.train_stop_priority) or -1)
      if pr < 0 or pr > 255 then
        return { ok = false, reason = "invalid_priority", priority = pr, hint = "train_stop_priority must be integer 0..255 (default 50)" }
      end
      local ok_pr, err_pr = pcall(function() target.train_stop_priority = pr end)
      if not ok_pr then return { ok = false, reason = "priority_failed", detail = tostring(err_pr) } end
      changes[#changes + 1] = "priority=" .. tostring(pr)
    end
  end

  -- 6b. Entity color (train-stop, locomotive, car, spider-vehicle, etc.)
  if has_color then
    local col = args.color
    local function norm_c(v, def)
      local n = tonumber(v)
      if n == nil then return def end
      if n > 1 then n = n / 255.0 end
      return math.max(0, math.min(1, n))
    end
    local ctbl = { r = norm_c(col.r or col[1], 1), g = norm_c(col.g or col[2], 1), b = norm_c(col.b or col[3], 1), a = norm_c(col.a or col[4], 1) }
    local ok_col, err_col = pcall(function() target.color = ctbl end)
    if not ok_col then
      return { ok = false, reason = "color_failed", detail = tostring(err_col) }
    end
    changes[#changes + 1] = "color"
  end

  -- 7. Cargo-wagon inventory slot filters (supports [{slot, item, quality?}] or {item: slot_count} or clear_slot_filters=true)
  if has_wagon_filters then
    if target.type ~= "cargo-wagon" then
      return { ok = false, reason = "not_a_cargo_wagon", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
    end
    local inv = target.get_inventory(defines.inventory.cargo_wagon)
    if not inv or not inv.valid or not inv.supports_filters() then
      return { ok = false, reason = "wagon_filters_not_supported" }
    end
    if args.clear_slot_filters == true then
      for i = 1, #inv do inv.set_filter(i, nil) end
      changes[#changes + 1] = "clear_slot_filters"
    end
    local raw_sf = args.slot_filters or args.wagon_filters
    if type(raw_sf) == "table" then
      if #raw_sf > 0 then
        for _, entry in ipairs(raw_sf) do
          if type(entry) == "table" then
            local sl = math.floor(tonumber(entry.slot or entry.index) or 0)
            if sl < 1 or sl > #inv then
              return { ok = false, reason = "invalid_wagon_slot", slot = sl, max_slots = #inv }
            end
            local iname = entry.item or entry.name
            if iname == nil or iname == "" or iname == false then
              inv.set_filter(sl, nil)
            else
              local pf, ferr, fval = MCP.parse_item_filter(entry, args.default_quality, args.default_comparator)
              if not pf then
                return { ok = false, reason = ferr or "unknown_item_filter", item = fval }
              end
              inv.set_filter(sl, pf)
            end
          end
        end
        changes[#changes + 1] = "slot_filters(" .. tostring(#raw_sf) .. ")"
      else
        -- Map form: { "iron-ore": 20, "coal": 5 } -> clear & pack contiguously from slot 1
        for i = 1, #inv do inv.set_filter(i, nil) end
        local cursor = 1
        local names = {}
        for k, _ in pairs(raw_sf) do names[#names + 1] = tostring(k) end
        table.sort(names)
        for _, iname in ipairs(names) do
          local pf, ferr, fval = MCP.parse_item_filter(iname, args.default_quality, args.default_comparator)
          if not pf then
            return { ok = false, reason = ferr or "unknown_item_filter", item = fval }
          end
          local cnt = math.floor(tonumber(raw_sf[iname]) or 0)
          for _ = 1, cnt do
            if cursor > #inv then break end
            inv.set_filter(cursor, pf)
            cursor = cursor + 1
          end
        end
        changes[#changes + 1] = "slot_filters_packed(" .. tostring(cursor - 1) .. ")"
      end
    end
  end

  -- 8. Locomotive / Train schedule, Factorio 2.0 train_group & interrupts, manual_mode, couple/uncouple
  if has_train_ctrl then
    local train = nil
    pcall(function() train = target.train end)
    if not train or not train.valid then
      return {
        ok = false,
        reason = "not_a_train_carriage",
        entity = { name = target.name, type = target.type, unit_number = target.unit_number },
        hint = "Target a locomotive, cargo-wagon, or fluid-wagon belonging to a train.",
      }
    end
    local function norm_wait_cond(wc)
      if type(wc) == "string" then
        return { type = wc, compare_type = "and" }
      elseif type(wc) ~= "table" then
        return nil
      end
      local wt = tostring(wc.type or "full")
      local out = {
        type = wt,
        compare_type = (wc.compare_type == "or") and "or" or "and",
      }
      if wc.ticks ~= nil then
        out.ticks = math.max(0, math.floor(tonumber(wc.ticks) or 0))
      elseif wc.seconds ~= nil then
        out.ticks = math.max(0, math.floor((tonumber(wc.seconds) or 0) * 60))
      end
      if type(wc.condition) == "table" then
        local cc = norm_circuit_cond(wc.condition)
        if cc then out.condition = cc end
      elseif wc.item ~= nil or wc.fluid ~= nil or wc.signal ~= nil then
        local sig = wc.item and { type = "item", name = tostring(wc.item) }
          or (wc.fluid and { type = "fluid", name = tostring(wc.fluid) })
          or norm_signal(wc.signal)
        if sig then
          out.condition = {
            first_signal = sig,
            comparator = tostring(wc.comparator or ">="),
            constant = math.floor(tonumber(wc.constant or wc.count) or 0),
          }
        end
      end
      if wc.station ~= nil then out.station = tostring(wc.station) end
      return out
    end

    local function norm_schedule_record(rec_in)
      if type(rec_in) == "string" then
        return { station = rec_in, wait_conditions = {} }
      elseif type(rec_in) ~= "table" then
        return nil
      end
      local out = {}
      if rec_in.station ~= nil and rec_in.station ~= "" then
        out.station = tostring(rec_in.station)
      elseif type(rec_in.rail_position) == "table" then
        local rx = tonumber(rec_in.rail_position.x or rec_in.rail_position[1])
        local ry = tonumber(rec_in.rail_position.y or rec_in.rail_position[2])
        if rx and ry then
          local rails = s.find_entities_filtered({
            force = force,
            type = { "straight-rail", "curved-rail-a", "curved-rail-b", "half-diagonal-rail", "elevated-straight-rail", "elevated-curved-rail-a", "elevated-curved-rail-b", "elevated-half-diagonal-rail" },
            position = { rx, ry },
            radius = 2.5,
          })
          if #rails > 0 then out.rail = rails[1] end
        end
      end
      if rec_in.temporary == true then out.temporary = true end
      if rec_in.allows_unloading ~= nil then out.allows_unloading = (rec_in.allows_unloading == true) end
      if type(rec_in.wait_conditions) == "table" then
        local wcs = {}
        for _, wc in ipairs(rec_in.wait_conditions) do
          local nw = norm_wait_cond(wc)
          if nw then wcs[#wcs + 1] = nw end
        end
        out.wait_conditions = wcs
      end
      return out
    end

    local sch = nil
    pcall(function() sch = train.get_schedule() end)
    if has_train_group then
      if not sch then return { ok = false, reason = "no_train_schedule" } end
      local grp = tostring(args.train_group or "")
      local ok_g, err_g = pcall(function() sch.group = grp end)
      if not ok_g then return { ok = false, reason = "train_group_failed", detail = tostring(err_g) } end
      changes[#changes + 1] = (grp == "") and "clear_train_group" or ("train_group=" .. grp)
    end
    if has_schedule then
      if not sch then return { ok = false, reason = "no_train_schedule" } end
      local ok_cl, err_cl = pcall(function() sch.clear_records() end)
      if not ok_cl then return { ok = false, reason = "clear_schedule_failed", detail = tostring(err_cl) } end
      if args.clear_schedule == true then
        changes[#changes + 1] = "clear_schedule"
      else
        local added = 0
        for idx, r_in in ipairs(args.schedule) do
          local nr = norm_schedule_record(r_in)
          if not nr or (not nr.station and not nr.rail) then
            return { ok = false, reason = "invalid_schedule_record", index = idx, hint = "Each schedule record needs `station` (string) or `rail_position` ({x, y})." }
          end
          local ok_add, err_add = pcall(function() sch.add_record(nr) end)
          if not ok_add then
            return { ok = false, reason = "add_schedule_record_failed", index = idx, detail = tostring(err_add) }
          end
          added = added + 1
        end
        changes[#changes + 1] = "schedule(" .. tostring(added) .. ")"
      end
    end
    if has_interrupts then
      if not sch then return { ok = false, reason = "no_train_schedule" } end
      if args.clear_interrupts == true then
        local ok_ci, err_ci = pcall(function() sch.set_interrupts({}) end)
        if not ok_ci then return { ok = false, reason = "clear_interrupts_failed", detail = tostring(err_ci) } end
        changes[#changes + 1] = "clear_interrupts"
      else
        local intrs = {}
        for idx, intr in ipairs(args.interrupts) do
          if type(intr) ~= "table" or type(intr.name) ~= "string" or intr.name == "" then
            return { ok = false, reason = "invalid_interrupt", index = idx, hint = "Each interrupt requires `name`, `conditions`, and `targets`." }
          end
          local conds = {}
          for _, c_in in ipairs(intr.conditions or {}) do
            local nc = norm_wait_cond(c_in)
            if nc then conds[#conds + 1] = nc end
          end
          local tgts = {}
          for _, t_in in ipairs(intr.targets or {}) do
            local nt = norm_schedule_record(t_in)
            if nt and (nt.station or nt.rail) then tgts[#tgts + 1] = nt end
          end
          intrs[#intrs + 1] = {
            name = intr.name,
            conditions = conds,
            targets = tgts,
            inside_interrupt = (intr.inside_interrupt == true),
          }
        end
        local ok_si, err_si = pcall(function() sch.set_interrupts(intrs) end)
        if not ok_si then return { ok = false, reason = "set_interrupts_failed", detail = tostring(err_si) } end
        changes[#changes + 1] = "interrupts(" .. tostring(#intrs) .. ")"
      end
    end
    if has_couple then
      if args.couple ~= nil then
        local rd_dir = (string.lower(tostring(args.couple)) == "back") and defines.rail_direction.back or defines.rail_direction.front
        local ok_cp, connected = pcall(function() return target.connect_rolling_stock(rd_dir) end)
        if not ok_cp then return { ok = false, reason = "couple_failed", detail = tostring(connected) } end
        changes[#changes + 1] = "couple_" .. tostring(args.couple) .. "=" .. tostring(connected)
      end
      if args.uncouple ~= nil then
        local rd_dir = (string.lower(tostring(args.uncouple)) == "back") and defines.rail_direction.back or defines.rail_direction.front
        local ok_uc, disc = pcall(function() return target.disconnect_rolling_stock(rd_dir) end)
        if not ok_uc then return { ok = false, reason = "uncouple_failed", detail = tostring(disc) } end
        changes[#changes + 1] = "uncouple_" .. tostring(args.uncouple) .. "=" .. tostring(disc)
      end
    end
    if has_manual_mode then
      local mm = (args.manual_mode == true)
      local ok_mm, err_mm = pcall(function() target.train.manual_mode = mm end)
      if not ok_mm then return { ok = false, reason = "manual_mode_failed", detail = tostring(err_mm) } end
      changes[#changes + 1] = "manual_mode=" .. tostring(mm)
    end
  end

  -- 8. Fair-play Rocket Silo auto-launch, Space Age orbital requests, Space Platform starter creation & launch!
  local launch_result = nil
  if has_rocket_silo then
    if target.type ~= "rocket-silo" then
      return { ok = false, reason = "not_a_rocket_silo", entity = { name = target.name, type = target.type, unit_number = target.unit_number } }
    end
    if args.send_to_orbit_automatically ~= nil then
      local v = (args.send_to_orbit_automatically == true)
      local ok_a, err_a = pcall(function() target.send_to_orbit_automatically = v end)
      if not ok_a then return { ok = false, reason = "send_to_orbit_automatically_failed", detail = tostring(err_a) } end
      changes[#changes + 1] = "send_to_orbit_automatically=" .. tostring(v)
    end
    if args.use_transitional_requests ~= nil then
      local v = (args.use_transitional_requests == true)
      local ok_u, err_u = pcall(function() target.use_transitional_requests = v end)
      if not ok_u then return { ok = false, reason = "use_transitional_requests_failed", detail = tostring(err_u) } end
      changes[#changes + 1] = "use_transitional_requests=" .. tostring(v)
    end
    if args.create_space_platform ~= nil then
      local sp_spec = type(args.create_space_platform) == "table" and args.create_space_platform or {}
      local sp_name = tostring(sp_spec.name or ("Space Platform " .. tostring(game.tick)))
      local sp_planet = tostring(sp_spec.planet or target.surface.name or "nauvis")
      local starter = tostring(sp_spec.starter_pack or "space-platform-starter-pack")
      -- Strictly zero-cheat: must consume/use a REAL starter pack already in silo cargo or AI Engineer backpack!
      local rinv = nil
      pcall(function() rinv = target.get_inventory(defines.inventory.rocket_silo_rocket) end)
      local in_silo = (rinv and rinv.valid) and (rinv.get_item_count(starter) or 0) or 0
      if in_silo == 0 then
        local ainv = c.get_main_inventory()
        if ainv and ainv.valid and (ainv.get_item_count(starter) or 0) > 0 and rinv and rinv.valid then
          local loaded = rinv.insert({ name = starter, count = 1 })
          if loaded > 0 then
            ainv.remove({ name = starter, count = loaded })
            in_silo = loaded
            changes[#changes + 1] = "loaded_cargo=" .. starter
          end
        end
      end
      if in_silo == 0 then
        return {
          ok = false,
          reason = "missing_starter_pack",
          item = starter,
          hint = "Craft or fetch a real '" .. starter .. "' first, then load it into the rocket-silo via ai_transfer(put={'" .. starter .. "': 1}) or keep it in your backpack within reach.",
        }
      end
      local ok_sp, plat = pcall(function()
        return force.create_space_platform({ name = sp_name, planet = sp_planet, starter_pack = starter })
      end)
      if ok_sp and plat then
        changes[#changes + 1] = "create_space_platform=" .. sp_name
        pcall(function()
          if rinv and rinv.valid and rinv.get_item_count(starter) > 0 then
            local launched = target.launch_rocket({ type = defines.cargo_destination.space_platform, platform = plat })
            if launched then changes[#changes + 1] = "launch_rocket=true" end
          end
        end)
      else
        -- Fallback: launch rocket directly with loaded starter pack (standard Factorio 2.x launch flow)
        local ok_l, launched = pcall(function() return target.launch_rocket() end)
        if not (ok_l and launched) then
          return {
            ok = false,
            reason = "create_space_platform_not_ready",
            detail = tostring(plat),
            rocket_parts = target.rocket_parts or 0,
            hint = "Wait until rocket_parts reaches 100% (rocket ready in silo) with '" .. starter .. "' loaded, then call ai_configure(unit_number=..., launch_rocket=true).",
          }
        end
        changes[#changes + 1] = "launch_rocket=true"
      end
    elseif args.launch_rocket == true then
      local ok_l, launched = pcall(function() return target.launch_rocket() end)
      launch_result = (ok_l and launched == true)
      if not launch_result then
        local r_cargo = {}
        pcall(function()
          local rinv = target.get_inventory(defines.inventory.rocket_silo_rocket)
          if rinv and rinv.valid then r_cargo = MCP.contents(rinv) end
        end)
        local st_rev = MCP.rev(defines.rocket_silo_status or {})
        local req_parts = 50
        pcall(function()
          local sp = prototypes.entity["rocket-silo"]
          if sp and sp.rocket_parts_required then req_parts = sp.rocket_parts_required end
        end)
        return {
          ok = false,
          reason = "rocket_not_ready_to_launch",
          rocket_parts = target.rocket_parts or 0,
          parts_required = req_parts,
          rocket_silo_status = st_rev[target.rocket_silo_status] or tostring(target.rocket_silo_status),
          rocket_cargo = r_cargo,
          detail = (not ok_l) and tostring(launched) or nil,
          hint = "Rocket must reach parts_required (100% built) and have a valid payload (space-platform-starter-pack / satellite) loaded into rocket_silo_rocket inventory before launching.",
        }
      end
      changes[#changes + 1] = "launch_rocket=true"
    end
  end

  -- Read back final configured state cleanly
  local ent_out = {
    name = target.name,
    type = target.type,
    unit_number = target.unit_number,
    position = MCP.P(target.position),
  }
  pcall(function()
    local t = target.type
    local inv = nil
    if t == "container" or t == "logistic-container" then
      inv = target.get_inventory(defines.inventory.chest)
    elseif t == "cargo-wagon" then
      inv = target.get_inventory(defines.inventory.cargo_wagon)
    elseif t == "car" or t == "spider-vehicle" then
      inv = target.get_inventory(defines.inventory.car_trunk)
    end
    if inv and inv.valid and inv.supports_bar() then
      local sz = #inv
      local b = inv.get_bar()
      local limited = (b <= sz)
      local usable = limited and (b - 1) or sz
      local occ_total, occ_unbarred, beyond_items = 0, 0, 0
      for si = 1, sz do
        local st = inv[si]
        if st and st.valid_for_read then
          occ_total = occ_total + 1
          if si <= usable then
            occ_unbarred = occ_unbarred + 1
          else
            beyond_items = beyond_items + (st.count or 0)
          end
        end
      end
      ent_out.inventory_size = sz
      ent_out.bar_limited = limited
      ent_out.usable_slots = usable
      ent_out.occupied_slots = occ_total
      ent_out.free_unbarred_slots = math.max(0, usable - occ_unbarred)
      ent_out.bar = limited and (b - 1) or nil
      if bar_changed then
        ent_out.previous_bar = previous_bar
        ent_out.applied_bar = limited and (b - 1) or nil
      end
      if limited and beyond_items > 0 then
        ent_out.items_beyond_bar = beyond_items
        ent_out.bar_note = string.format(
          "bar=%d IS active (inserters stop once slots 1..%d are full), but %d existing item(s) still occupy barred slots beyond slot %d until consumed or removed.",
          b - 1, b - 1, beyond_items, b - 1
        )
      elseif limited and target.name == "storage-chest" then
        ent_out.bar_note = string.format(
          "bar=%d IS active for inserters, but note that Factorio construction/logistic robots ignore inventory bar when depositing deconstructed/trash items into storage-chests.",
          b - 1
        )
      end
    end
  end)
  pcall(function()
    local r = target.get_recipe()
    if r then
      ent_out.recipe = r.name
      if r.ingredients and #r.ingredients > 0 then
        local ings, miss = {}, {}
        local inp = nil
        local inp_idx = defines.inventory.crafter_input or defines.inventory.assembling_machine_input
        pcall(function() if inp_idx then inp = target.get_inventory(inp_idx) end end)
        local fluid_have = {}
        pcall(function()
          for i = 1, (target.fluids_count or 0) do
            local fl = target.get_fluid(i)
            if fl and fl.name then fluid_have[fl.name] = (fluid_have[fl.name] or 0) + (fl.amount or 0) end
          end
        end)
        for _, ing in ipairs(r.ingredients) do
          ings[#ings + 1] = { name = ing.name, type = ing.type or "item", amount = ing.amount }
          local have = (ing.type == "fluid") and (fluid_have[ing.name] or 0) or ((inp and inp.valid) and (inp.get_item_count(ing.name) or 0) or 0)
          if have < (ing.amount or 1) then
            miss[#miss + 1] = { name = ing.name, type = ing.type or "item", required = ing.amount, have = MCP.round(have, 2), missing = MCP.round((ing.amount or 1) - have, 2) }
          end
        end
        ent_out.recipe_ingredients = MCP.arr(ings)
        if #miss > 0 then ent_out.missing_ingredients = MCP.arr(miss) end
      end
      if r.products and #r.products > 0 then
        local prods = {}
        for _, pr in ipairs(r.products) do
          prods[#prods + 1] = { name = pr.name, type = pr.type or "item", amount = pr.amount or pr.amount_min }
        end
        ent_out.recipe_products = MCP.arr(prods)
      end
    end
  end)
  if target.type == "rocket-silo" then
    local rs_info = {}
    pcall(function()
      rs_info.rocket_parts = target.rocket_parts or 0
      local sp = prototypes.entity["rocket-silo"]
      if sp and sp.rocket_parts_required then rs_info.parts_required = sp.rocket_parts_required end
      local st_rev = MCP.rev(defines.rocket_silo_status or {})
      rs_info.rocket_silo_status = st_rev[target.rocket_silo_status] or tostring(target.rocket_silo_status)
      rs_info.send_to_orbit_automatically = target.send_to_orbit_automatically
      rs_info.use_transitional_requests = target.use_transitional_requests
      local rinv = target.get_inventory(defines.inventory.rocket_silo_rocket)
      if rinv and rinv.valid then rs_info.rocket_cargo = MCP.contents(rinv) end
      if launch_result ~= nil then rs_info.launched = launch_result end
    end)
    ent_out.rocket_silo = rs_info
  end
  if target.type == "inserter" then
    pcall(function()
      ent_out.use_filters = target.use_filters
      ent_out.filter_mode = target.inserter_filter_mode
      ent_out.override_stack_size = target.inserter_stack_size_override
      local flt = {}
      local flt_det = {}
      local n = target.filter_slot_count or 0
      for idx = 1, n do
        local sf = MCP.serialize_item_filter(target.get_filter(idx), idx)
        if sf and sf.name then
          flt[#flt + 1] = sf.name
          flt_det[#flt_det + 1] = sf
        end
      end
      ent_out.filters = MCP.arr(flt)
      ent_out.filter_details = MCP.arr(flt_det)
      local hs = target.held_stack
      if hs and hs.valid_for_read then
        ent_out.held_stack = { name = hs.name, count = hs.count or 1, quality = hs.quality and hs.quality.name or nil }
      end
    end)
  elseif target.type == "splitter" or target.type == "lane-splitter" then
    pcall(function()
      ent_out.input_priority = target.splitter_input_priority
      ent_out.output_priority = target.splitter_output_priority
      local sf = MCP.serialize_item_filter(target.splitter_filter)
      if sf and sf.name then
        ent_out.splitter_filter = sf.name
        ent_out.splitter_filter_detail = sf
      end
    end)
  elseif target.type == "train-stop" then
    pcall(function()
      ent_out.backer_name = target.backer_name
      ent_out.trains_limit = (target.trains_limit and target.trains_limit < 4294967295) and target.trains_limit or nil
      ent_out.priority = target.train_stop_priority
      if target.color then ent_out.color = target.color end
    end)
  elseif target.type == "cargo-wagon" then
    pcall(function()
      local inv = target.get_inventory(defines.inventory.cargo_wagon)
      if inv and inv.valid and inv.supports_filters() then
        local sf = {}
        for i = 1, #inv do
          local f = MCP.serialize_item_filter(inv.get_filter(i))
          if f and f.name then
            sf[#sf + 1] = { slot = i, name = f.name, quality = f.quality, comparator = f.comparator }
          end
        end
        if #sf > 0 then ent_out.slot_filters = MCP.arr(sf) end
      end
    end)
  end
  if has_train_ctrl then
    pcall(function()
      local tr = target.train
      if tr and tr.valid then
        local states = MCP.rev(defines.train_state)
        local tinfo = {
          train_id = tr.id,
          state = states[tr.state],
          manual_mode = tr.manual_mode,
          carriages = #tr.carriages,
        }
        local sch = tr.get_schedule()
        if sch then
          tinfo.train_group = sch.group
          local recs = {}
          for _, r in pairs(sch.get_records() or {}) do
            recs[#recs + 1] = { station = r.station, temporary = r.temporary or nil, wait_conditions = r.wait_conditions and MCP.arr(r.wait_conditions) or nil }
          end
          tinfo.schedule = MCP.arr(recs)
          local ints = sch.get_interrupts()
          if ints and #ints > 0 then
            local il = {}
            for _, intr in pairs(ints) do il[#il + 1] = { name = intr.name, targets = intr.targets and #intr.targets or 0, conditions = intr.conditions and #intr.conditions or 0 } end
            tinfo.interrupts = MCP.arr(il)
          end
        end
        ent_out.train = tinfo
      end
    end)
  end
  if has_circuit then
    pcall(function()
      local cb = target.get_control_behavior()
      if cb then
        local cinfo = {}
        pcall(function() cinfo.circuit_enable_disable = cb.circuit_enable_disable end)
        pcall(function()
          local cc = cb.circuit_condition
          if cc and cc.first_signal then cinfo.circuit_condition = MCP.S(cc, 4) end
        end)
        pcall(function() cinfo.connect_to_logistic_network = cb.connect_to_logistic_network end)
        pcall(function()
          local lc = cb.logistic_condition
          if lc and lc.first_signal then cinfo.logistic_condition = MCP.S(lc, 4) end
        end)
        pcall(function() cinfo.read_contents = cb.read_contents end)
        pcall(function() cinfo.circuit_read_hand_contents = cb.circuit_read_hand_contents end)
        if target.type == "assembling-machine" then
          for _, k in ipairs({ "circuit_set_recipe", "circuit_read_contents", "include_in_crafting", "circuit_read_ingredients", "circuit_read_recipe_finished", "circuit_read_working" }) do
            pcall(function() cinfo[k] = cb[k] end)
          end
          for _, sk in ipairs({ "circuit_recipe_finished_signal", "circuit_working_signal" }) do
            pcall(function() local sv = cb[sk]; if sv then cinfo[sk] = MCP.S(sv, 3) end end)
          end
        elseif target.type == "constant-combinator" then
          pcall(function() cinfo.enabled = cb.enabled end)
          pcall(function()
            local secs = {}
            for i = 1, (cb.sections_count or 0) do
              local s = cb.get_section(i)
              if s then
                local fl = {}
                for _, f in ipairs(s.filters or {}) do
                  if f and f.value then
                    fl[#fl + 1] = { value = MCP.S(f.value, 3), min = f.min }
                  end
                end
                secs[#secs + 1] = { index = i, group = s.group, active = s.active, filters = MCP.arr(fl) }
              end
            end
            cinfo.sections = MCP.arr(secs)
          end)
        elseif target.type == "arithmetic-combinator" or target.type == "decider-combinator" or target.type == "selector-combinator" then
          pcall(function() cinfo.parameters = MCP.S(cb.parameters, 5) end)
        elseif target.type == "train-stop" then
          for _, k in ipairs({ "send_to_train", "read_from_train", "read_stopped_train", "set_trains_limit", "read_trains_count", "set_priority" }) do
            pcall(function() cinfo[k] = cb[k] end)
          end
        elseif target.type == "roboport" then
          pcall(function() cinfo.read_robot_stats = cb.read_robot_stats end)
          pcall(function() cinfo.read_logistics = cb.read_logistics end)
          pcall(function() cinfo.read_items_mode = cb.read_items_mode end)
          for _, sk in ipairs({
            "available_logistic_output_signal",
            "total_logistic_output_signal",
            "available_construction_output_signal",
            "total_construction_output_signal",
            "roboport_count_output_signal",
          }) do
            pcall(function()
              local sv = cb[sk]
              if sv then cinfo[sk] = MCP.S(sv, 3) end
            end)
          end
        end
        if next(cinfo) then ent_out.circuit = cinfo end
      end
    end)
  end

  ensure_tick_pilot()
  local cn = MCP.cn_name(target.name)
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = "配置 " .. cn,
    icon = "item/" .. target.name,
    hold_secs = 2.0,
  })
  if args._stream_fx then
    MCP.fx_entity(s, force, target, "[AI] 配置: " .. cn, { r = 0.35, g = 0.92, b = 1.0, a = 0.95 }, 210)
  end

  return {
    ok = true,
    changes = MCP.arr(changes),
    entity = ent_out,
    cleared_held_stack = cleared_held_stack,
    mismatched_held_stack = mismatched_held_stack,
    refunded_items = next(refunded) and refunded or nil,
    spilled_overflow = next(spilled_overflow) and spilled_overflow or nil,
    agent_position = MCP.P(c.position),
  }
end

-- ==================== CIRCUIT / COPPER WIRE CONNECT & DISCONNECT (FAIR-PLAY ALT+R / ALT+G) ====================
if action == "wire" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local wire_kind = string.lower(tostring(args.wire or "red"))
  if wire_kind ~= "red" and wire_kind ~= "green" and wire_kind ~= "copper" then
    return { ok = false, reason = "invalid_wire_type", wire = wire_kind, expected = MCP.arr({ "red", "green", "copper" }) }
  end
  local op = string.lower(tostring(args.op or "connect"))
  if op ~= "connect" and op ~= "disconnect" then
    return { ok = false, reason = "invalid_wire_op", op = op, expected = MCP.arr({ "connect", "disconnect" }) }
  end

  local function resolve_end(un, pos, x_, y_, name_)
    local tx, ty = tonumber(x_), tonumber(y_)
    if (tx == nil or ty == nil) and type(pos) == "table" then
      tx = tonumber(pos.x or pos[1])
      ty = tonumber(pos.y or pos[2])
    end
    return find_friendly_entity(s, force, c.position, un, tx, ty, name_)
  end

  local e1 = resolve_end(args.from_unit or args.from_unit_number or args.source_unit, args.from_position or args.from, args.from_x, args.from_y, args.from_name)
  local e2 = resolve_end(args.to_unit or args.to_unit_number or args.target_unit, args.to_position or args.to, args.to_x, args.to_y, args.to_name)
  if not e1 or not e1.valid then return { ok = false, reason = "from_entity_not_found" } end
  if not e2 or not e2.valid then return { ok = false, reason = "to_entity_not_found" } end
  if e1.force ~= force or e2.force ~= force then return { ok = false, reason = "not_own_force" } end
  if not MCP.can_see(s, force, e1) or not MCP.can_see(s, force, e2) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end

  -- Enforce real character reach (with fair-play two-leg walk support for long-span electric poles
  -- such as big-electric-pole up to 32 tiles apart, where no single point is within 10 tiles of both ends!)
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local span = math.sqrt((e1.position.x - e2.position.x)^2 + (e1.position.y - e2.position.y)^2)
  if wire_kind == "copper" and op == "connect" then
    local mwd1, mwd2 = nil, nil
    pcall(function() mwd1 = e1.prototype.get_max_wire_distance(e1.quality) end)
    pcall(function() mwd2 = e2.prototype.get_max_wire_distance(e2.quality) end)
    if mwd1 and mwd2 then
      local max_span = math.min(mwd1, mwd2)
      if span > max_span + 0.25 then
        local mx = MCP.round((e1.position.x + e2.position.x) * 0.5, 1)
        local my = MCP.round((e1.position.y + e2.position.y) * 0.5, 1)
        return {
          ok = false,
          reason = "exceeds_max_wire_distance",
          wire = wire_kind,
          distance_between_entities = MCP.round(span, 2),
          max_wire_distance = MCP.round(max_span, 2),
          midpoint = { x = mx, y = my },
          hint = string.format(
            "Poles are %.1f tiles apart (max copper reach %.1f). Place an intermediate pole near (%.1f, %.1f) or use plan_pole_route.",
            span, max_span, mx, my
          ),
        }
      end
    end
  end

  local d1 = math.sqrt((e1.position.x - c.position.x)^2 + (e1.position.y - c.position.y)^2)
  local d2 = math.sqrt((e2.position.x - c.position.x)^2 + (e2.position.y - c.position.y)^2)
  local far_ent = (d1 >= d2) and e1 or e2
  local far_d = math.max(d1, d2)
  local near_d = math.min(d1, d2)
  if span <= rd * 1.8 then
    if far_d > rd + 1.5 then
      local mid_x = (e1.position.x + e2.position.x) * 0.5
      local mid_y = (e1.position.y + e2.position.y) * 0.5
      local target_p = (span <= rd * 1.6)
        and { x = MCP.round(mid_x, 2), y = MCP.round(mid_y, 2) }
        or MCP.P(far_ent.position)
      return {
        ok = false,
        reason = "out_of_reach",
        target_position = target_p,
        agent_position = MCP.P(c.position),
        distance = MCP.round(far_d, 2),
        reach_distance = MCP.round(rd, 2),
      }
    end
  else
    -- Long-span wire (e.g. big-electric-pole 20..32 tiles apart): fair-play requires touching pole 1
    -- within reach_distance, then walking to pole 2 within reach_distance (just like a human player!).
    if args.touched_first_end == true then
      if near_d > rd + 1.5 then
        return {
          ok = false,
          reason = "out_of_reach",
          target_position = MCP.P((d1 <= d2) and e1.position or e2.position),
          agent_position = MCP.P(c.position),
          distance = MCP.round(near_d, 2),
          reach_distance = MCP.round(rd, 2),
        }
      end
    else
      local first_e = (d1 <= d2) and e1 or e2
      local second_e = (d1 <= d2) and e2 or e1
      return {
        ok = false,
        reason = "out_of_reach_two_leg",
        first_position = MCP.P(first_e.position),
        second_position = MCP.P(second_e.position),
        target_position = MCP.P(first_e.position),
        agent_position = MCP.P(c.position),
        distance = MCP.round(math.max(d1, d2), 2),
        span_tiles = MCP.round(span, 2),
        reach_distance = MCP.round(rd, 2),
      }
    end
  end

  local function get_connector(ent, side_hint)
    local wid = nil
    local side = side_hint and string.lower(tostring(side_hint)) or nil
    if wire_kind == "copper" then
      wid = defines.wire_connector_id.pole_copper
    elseif ent.type == "arithmetic-combinator" or ent.type == "decider-combinator" or ent.type == "selector-combinator" then
      if side == "output" then
        wid = (wire_kind == "red") and defines.wire_connector_id.combinator_output_red or defines.wire_connector_id.combinator_output_green
      else
        wid = (wire_kind == "red") and defines.wire_connector_id.combinator_input_red or defines.wire_connector_id.combinator_input_green
      end
    else
      wid = (wire_kind == "red") and defines.wire_connector_id.circuit_red or defines.wire_connector_id.circuit_green
    end
    local ok_g, conn = pcall(function() return ent.get_wire_connector(wid, op == "connect") end)
    if ok_g and conn and conn.valid then return conn end
    return nil
  end

  local c1 = get_connector(e1, args.from_connector)
  local c2 = get_connector(e2, args.to_connector)
  if not c1 or not c2 then
    return {
      ok = false,
      reason = "wire_connector_unsupported",
      wire = wire_kind,
      from = { name = e1.name, unit_number = e1.unit_number },
      to = { name = e2.name, unit_number = e2.unit_number },
    }
  end

  local already_connected = false
  if op == "connect" then
    pcall(function()
      for _, conn in pairs(c1.connections or {}) do
        if conn and conn.target == c2 then
          already_connected = true
          break
        end
      end
    end)
  end

  local ok_op, res_op
  if already_connected then
    ok_op, res_op = true, true
  elseif op == "connect" then
    -- Respects Factorio's native max wire distance (origin = defines.wire_origin.player)
    ok_op, res_op = pcall(function() return c1.connect_to(c2, false) end)
  else
    ok_op, res_op = pcall(function() return c1.disconnect_from(c2) end)
  end

  if not ok_op or res_op == false then
    local span = math.sqrt((e1.position.x - e2.position.x)^2 + (e1.position.y - e2.position.y)^2)
    return {
      ok = false,
      reason = (op == "connect") and "wire_connect_failed" or "wire_disconnect_failed",
      wire = wire_kind,
      distance_between_entities = MCP.round(span, 2),
      hint = (op == "connect") and "Entities may exceed max wire reach (place an intermediate electric pole to bridge circuit wires)." or nil,
    }
  end
  if already_connected then
    return {
      ok = true,
      op = op,
      wire = wire_kind,
      already_connected = true,
      from = { name = e1.name, unit_number = e1.unit_number, position = MCP.P(e1.position) },
      to = { name = e2.name, unit_number = e2.unit_number, position = MCP.P(e2.position) },
    }
  end

  ensure_tick_pilot()
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = (op == "connect" and "连接" or "断开") .. (wire_kind == "red" and "红线" or (wire_kind == "green" and "绿线" or "铜线")),
    icon = (wire_kind == "red" and "item/red-wire") or (wire_kind == "green" and "item/green-wire") or "item/copper-wire",
    hold_secs = 2.0,
  })
  if args._stream_fx then
    pcall(function()
      local col = (wire_kind == "red" and { r = 1.0, g = 0.25, b = 0.25, a = 0.92 })
        or (wire_kind == "green" and { r = 0.25, g = 1.0, b = 0.45, a = 0.92 })
        or { r = 1.0, g = 0.72, b = 0.30, a = 0.92 }
      rendering.draw_line({
        color = col, width = 2.4,
        from = e1, to = e2,
        surface = s, forces = { force }, time_to_live = 180,
      })
    end)
  end

  return {
    ok = true,
    op = op,
    wire = wire_kind,
    from = { name = e1.name, unit_number = e1.unit_number, position = MCP.P(e1.position) },
    to = { name = e2.name, unit_number = e2.unit_number, position = MCP.P(e2.position) },
    agent_position = MCP.P(c.position),
  }
end

local BELT_ENTITY_TYPES = {
  ["transport-belt"] = true,
  ["underground-belt"] = true,
  ["splitter"] = true,
  ["lane-splitter"] = true,
  ["linked-belt"] = true,
  ["loader"] = true,
  ["loader-1x1"] = true,
}

local function is_belt_entity(e)
  return e ~= nil and BELT_ENTITY_TYPES[e.type] == true
end

local function belt_line_matches_lane(line_idx, want_lane)
  if want_lane == 1 then return (line_idx % 2) == 1 end
  if want_lane == 2 then return (line_idx % 2) == 0 end
  return true
end

local function do_single_transfer(c, ainv, target, spec)
  local put_done, take_done = {}, {}
  local put_shortfalls = {}
  local put_requested_total, put_inserted_total = 0, 0
  local backpack_full = false

  if type(spec.put) == "table" then
    for iname, req_cnt in pairs(spec.put) do
      local n = math.floor(tonumber(req_cnt) or 0)
      if n > 0 then
        put_requested_total = put_requested_total + n
        local have = ainv.get_item_count(iname)
        local try_n = math.min(have, n)
        local ins = 0
        if try_n > 0 then
          ins = target.insert({ name = iname, count = try_n })
          -- Fair-play rocket-silo cargo slot fallback: `target.insert` may target crafter_input only,
          -- so when loading a rocket payload (space-platform-starter-pack / satellite / orbital cargo),
          -- allow inserting real backpack items into `rocket_silo_rocket` inventory within reach!
          if ins == 0 and target.type == "rocket-silo" and defines.inventory.rocket_silo_rocket then
            pcall(function()
              local rinv = target.get_inventory(defines.inventory.rocket_silo_rocket)
              if rinv and rinv.valid then
                ins = rinv.insert({ name = iname, count = try_n }) or 0
              end
            end)
          end
          if ins > 0 then
            ainv.remove({ name = iname, count = ins })
            put_done[iname] = (put_done[iname] or 0) + ins
            put_inserted_total = put_inserted_total + ins
          end
        end
        if ins < n then
          local reason = "target_rejected_or_full"
          if have <= 0 then
            reason = "not_in_backpack"
          elseif ins < try_n then
            local bar_limited = false
            pcall(function()
              local t = target.type
              local tinv = nil
              if t == "container" or t == "logistic-container" then
                tinv = target.get_inventory(defines.inventory.chest)
              elseif t == "cargo-wagon" then
                tinv = target.get_inventory(defines.inventory.cargo_wagon)
              elseif t == "car" or t == "spider-vehicle" then
                tinv = target.get_inventory(defines.inventory.car_trunk)
              end
              if tinv and tinv.valid and tinv.supports_bar() and tinv.get_bar() <= #tinv then
                bar_limited = true
              end
            end)
            if bar_limited then
              reason = "target_full_or_bar_limited"
            elseif target.type == "container" or target.type == "logistic-container" or target.type == "cargo-wagon" then
              reason = "target_inventory_full"
            elseif target.type == "assembling-machine" or target.type == "furnace" then
              local has_rec = false
              pcall(function() has_rec = target.get_recipe() ~= nil end)
              reason = has_rec and "target_input_full_or_not_ingredient" or "target_no_recipe_or_full"
            end
          elseif have < n then
            reason = "insufficient_in_backpack"
          end
          put_shortfalls[#put_shortfalls + 1] = {
            item = iname,
            requested = n,
            have_in_backpack = have,
            inserted = ins,
            remaining_requested = n - ins,
            reason = reason,
          }
        end
      end
    end
  end

  -- Optional refuel directive: top up burner fuel up to target level using real coal/fuel in AI backpack
  if type(spec.refuel) == "table" and target.burner then
    local fname = spec.refuel.item or "coal"
    local min_f = math.max(1, math.floor(tonumber(spec.refuel.min_fuel) or 5))
    local put_each = math.max(1, math.floor(tonumber(spec.refuel.put_each) or 10))
    local cur_f = 0
    pcall(function()
      local finv = target.get_fuel_inventory()
      if finv and finv.valid then
        for _, it in pairs(finv.get_contents()) do cur_f = cur_f + (it.count or 0) end
      end
    end)
    if cur_f < min_f then
      local have = ainv.get_item_count(fname)
      local try_n = math.min(have, put_each)
      if try_n > 0 then
        local ins = target.insert({ name = fname, count = try_n })
        if ins > 0 then
          ainv.remove({ name = fname, count = ins })
          put_done[fname] = (put_done[fname] or 0) + ins
        end
      end
    end
  end

  -- Optional restock directive: top up lab science packs / furnace ore / assembler inputs by entity name or type!
  -- e.g. restock = { lab = { ["automation-science-pack"] = 10 }, ["stone-furnace"] = { ["iron-ore"] = 20 } }
  if type(spec.restock) == "table" then
    local rules = spec.restock[target.name] or spec.restock[target.type]
    if type(rules) == "table" then
      local in_inv = nil
      pcall(function()
        if target.type == "lab" and defines.inventory.lab_input then
          in_inv = target.get_inventory(defines.inventory.lab_input)
        elseif defines.inventory.crafter_input then
          in_inv = target.get_inventory(defines.inventory.crafter_input)
        elseif defines.inventory.furnace_source then
          in_inv = target.get_inventory(defines.inventory.furnace_source)
        end
      end)
      for iname, target_amt in pairs(rules) do
        local want = math.max(1, math.floor(tonumber(target_amt) or 0))
        local cur = 0
        if in_inv and in_inv.valid then
          pcall(function() cur = in_inv.get_item_count(iname) end)
        end
        local need = want - cur
        if need > 0 then
          local have = ainv.get_item_count(iname)
          local try_n = math.min(have, need)
          if try_n > 0 then
            local ins = target.insert({ name = iname, count = try_n })
            if ins > 0 then
              ainv.remove({ name = iname, count = ins })
              put_done[iname] = (put_done[iname] or 0) + ins
            end
          end
        end
      end
    end
  end

  local out_invs = safe_output_invs(target)
  local item_filter = nil
  if type(spec.items) == "table" and #spec.items > 0 then
    item_filter = {}
    for _, nm in ipairs(spec.items) do item_filter[tostring(nm)] = true end
  end

  if spec.take_all == true or item_filter then
    for _, tinv in ipairs(out_invs) do
      for _, it in pairs(tinv.get_contents()) do
        if not item_filter or item_filter[it.name] then
          local q = it.quality or "normal"
          local ins = ainv.insert({ name = it.name, count = it.count, quality = q })
          if ins > 0 then
            tinv.remove({ name = it.name, count = ins, quality = q })
            take_done[it.name] = (take_done[it.name] or 0) + ins
          end
          if ins < it.count then backpack_full = true end
        end
      end
    end
  elseif type(spec.take) == "table" then
    for iname, req_cnt in pairs(spec.take) do
      local rem = math.floor(tonumber(req_cnt) or 0)
      for _, tinv in ipairs(out_invs) do
        if rem <= 0 then break end
        for _, it in pairs(tinv.get_contents()) do
          if rem <= 0 then break end
          if it.name == iname then
            local q = it.quality or "normal"
            local take_n = math.min(it.count, rem)
            local ins = ainv.insert({ name = iname, count = take_n, quality = q })
            if ins > 0 then
              tinv.remove({ name = iname, count = ins, quality = q })
              take_done[iname] = (take_done[iname] or 0) + ins
              rem = rem - ins
            end
            if ins < take_n then backpack_full = true end
          end
        end
      end
    end
  end

  -- Fair-play inserter hand clearing: take held_stack directly into AI backpack within reach (100% item conservation)
  if target.type == "inserter" and (spec.take_all == true or item_filter or type(spec.take) == "table") then
    pcall(function()
      local hs = target.held_stack
      if hs and hs.valid_for_read then
        local hname = hs.name
        local hcount = hs.count or 1
        local hqual = (hs.quality and hs.quality.name) or "normal"
        local want_n = 0
        if spec.take_all == true or (item_filter and item_filter[hname]) then
          want_n = hcount
        elseif type(spec.take) == "table" and spec.take[hname] ~= nil then
          want_n = math.min(hcount, math.max(0, math.floor(tonumber(spec.take[hname]) or 0)))
        end
        if want_n > 0 then
          local ins = ainv.insert({ name = hname, count = want_n, quality = hqual })
          if ins > 0 then
            if ins >= hcount then
              hs.clear()
            else
              hs.count = hcount - ins
            end
            take_done[hname] = (take_done[hname] or 0) + ins
          end
          if ins < want_n then backpack_full = true end
        end
      end
    end)
  end

  -- Fair-play belt item pickup (equivalent to holding F selectively along a belt within reach, 100% conservation)
  if is_belt_entity(target) and (spec.take_all == true or item_filter or type(spec.take) == "table") then
    pcall(function()
      local want_lane = tonumber(spec.lane)
      if want_lane ~= 1 and want_lane ~= 2 then want_lane = nil end
      local take_rem = nil
      if type(spec.take) == "table" then
        take_rem = {}
        for iname, req_cnt in pairs(spec.take) do
          local n = math.floor(tonumber(req_cnt) or 0)
          if n > 0 then take_rem[tostring(iname)] = n end
        end
      end
      local max_lines = target.get_max_transport_line_index() or 0
      for idx = 1, max_lines do
        if belt_line_matches_lane(idx, want_lane) then
          local tl = target.get_transport_line(idx)
          if tl and tl.valid then
            for k, v in pairs(tl.get_contents() or {}) do
              local iname, icount, iqual
              if type(v) == "table" and v.name then
                iname = v.name
                icount = v.count or 0
                iqual = v.quality or "normal"
              elseif type(k) == "string" and type(v) == "number" then
                iname = k
                icount = v
                iqual = "normal"
              end
              if iname and icount > 0 then
                local want_n = 0
                if spec.take_all == true or (item_filter and item_filter[iname]) then
                  want_n = icount
                elseif take_rem and (take_rem[iname] or 0) > 0 then
                  want_n = math.min(icount, take_rem[iname])
                end
                if want_n > 0 then
                  local ins = ainv.insert({ name = iname, count = want_n, quality = iqual })
                  if ins > 0 then
                    local removed = tl.remove_item({ name = iname, count = ins, quality = iqual }) or 0
                    if removed < ins then
                      ainv.remove({ name = iname, count = ins - removed, quality = iqual })
                    end
                    if removed > 0 then
                      take_done[iname] = (take_done[iname] or 0) + removed
                      if take_rem and take_rem[iname] then
                        take_rem[iname] = take_rem[iname] - removed
                      end
                    end
                  end
                  if ins < want_n then backpack_full = true end
                end
              end
            end
          end
        end
      end
    end)
  end

  local remaining = {}
  for _, tinv in ipairs(out_invs) do
    for _, it in pairs(tinv.get_contents()) do
      remaining[it.name] = (remaining[it.name] or 0) + it.count
    end
  end
  if target.type == "rocket-silo" then
    local rs_info = {}
    pcall(function()
      rs_info.rocket_parts = target.rocket_parts or 0
      local sp = prototypes.entity["rocket-silo"]
      if sp and sp.rocket_parts_required then rs_info.parts_required = sp.rocket_parts_required end
      local st_rev = MCP.rev(defines.rocket_silo_status or {})
      rs_info.rocket_silo_status = st_rev[target.rocket_silo_status] or tostring(target.rocket_silo_status)
      rs_info.send_to_orbit_automatically = target.send_to_orbit_automatically
      rs_info.use_transitional_requests = target.use_transitional_requests
      local rinv = target.get_inventory(defines.inventory.rocket_silo_rocket)
      if rinv and rinv.valid then rs_info.rocket_cargo = MCP.contents(rinv) end
      if launch_result ~= nil then rs_info.launched = launch_result end
    end)
    ent_out.rocket_silo = rs_info
  end
  if target.type == "inserter" then
    pcall(function()
      local hs = target.held_stack
      if hs and hs.valid_for_read then
        remaining[hs.name] = (remaining[hs.name] or 0) + (hs.count or 1)
      end
    end)
  elseif is_belt_entity(target) then
    pcall(function()
      local max_lines = target.get_max_transport_line_index() or 0
      for idx = 1, max_lines do
        local tl = target.get_transport_line(idx)
        if tl and tl.valid then
          for k, v in pairs(tl.get_contents() or {}) do
            if type(v) == "table" and v.name then
              remaining[v.name] = (remaining[v.name] or 0) + (v.count or 0)
            elseif type(k) == "string" and type(v) == "number" then
              remaining[k] = (remaining[k] or 0) + v
            end
          end
        end
      end
    end)
  end
  return put_done, take_done, remaining, backpack_full, put_shortfalls, put_requested_total, put_inserted_total
end

-- ==================== TRANSFER (SINGLE / BATCH SWEEP / AUTO-REFUEL) ====================
if action == "transfer_plan" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local radius = math.max(4, math.min(128, tonumber(args.radius) or 24))
  local cx, cy = c.position.x, c.position.y
  if args.position then
    cx = tonumber(args.position.x or args.position[1]) or cx
    cy = tonumber(args.position.y or args.position[2]) or cy
  elseif args.x ~= nil and args.y ~= nil then
    cx = tonumber(args.x) or cx
    cy = tonumber(args.y) or cy
  end

  local want_types = args.types
  if type(want_types) ~= "table" or #want_types == 0 then
    want_types = { "furnace", "assembling-machine", "container", "logistic-container", "mining-drill", "boiler", "lab", "locomotive", "rocket-silo" }
  end
  local item_filter = nil
  if type(args.items) == "table" and #args.items > 0 then
    item_filter = {}
    for _, nm in ipairs(args.items) do item_filter[tostring(nm)] = true end
  end
  local do_take = (args.take_all == true) or (item_filter ~= nil) or (type(args.take) == "table")
  local refuel = type(args.refuel) == "table" and args.refuel or nil
  local restock = type(args.restock) == "table" and args.restock or nil
  local min_fuel = refuel and math.max(1, math.floor(tonumber(refuel.min_fuel) or 5)) or 0
  local max_targets = math.max(1, math.min(64, math.floor(tonumber(args.limit) or 24)))
  local want_lane = tonumber(args.lane)
  if want_lane ~= 1 and want_lane ~= 2 then want_lane = nil end
  local take_map = (type(args.take) == "table") and args.take or nil

  local ents = s.find_entities_filtered({
    force = force,
    type = want_types,
    area = { { cx - radius, cy - radius }, { cx + radius, cy + radius } },
  })
  local cands = {}
  for _, e in ipairs(ents) do
    if e.valid and e.unit_number and MCP.is_charted(s, force, e.position.x, e.position.y) then
      local has_out = false
      if do_take then
        for _, inv in ipairs(safe_output_invs(e)) do
          for _, it in pairs(inv.get_contents()) do
            if not item_filter or item_filter[it.name] then
              has_out = true break
            end
          end
          if has_out then break end
        end
        if not has_out and is_belt_entity(e) then
          pcall(function()
            local max_lines = e.get_max_transport_line_index() or 0
            for idx = 1, max_lines do
              if belt_line_matches_lane(idx, want_lane) then
                local tl = e.get_transport_line(idx)
                if tl and tl.valid then
                  for k, v in pairs(tl.get_contents() or {}) do
                    local iname = (type(v) == "table" and v.name) or (type(k) == "string" and k) or nil
                    local icount = (type(v) == "table" and (v.count or 0)) or (type(v) == "number" and v) or 0
                    if iname and icount > 0 then
                      if args.take_all == true or (item_filter and item_filter[iname]) or (take_map and (tonumber(take_map[iname]) or 0) > 0) then
                        has_out = true
                        break
                      end
                    end
                  end
                end
              end
              if has_out then break end
            end
          end)
        end
      end
      local needs_fuel = false
      if refuel and e.burner then
        local cur_f = 0
        pcall(function()
          local finv = e.get_fuel_inventory()
          if finv and finv.valid then
            for _, it in pairs(finv.get_contents()) do cur_f = cur_f + (it.count or 0) end
          end
        end)
        if cur_f < min_fuel then needs_fuel = true end
      end
      local needs_restock = false
      if restock then
        local rules = restock[e.name] or restock[e.type]
        if type(rules) == "table" then
          local in_inv = nil
          pcall(function()
            if e.type == "lab" and defines.inventory.lab_input then
              in_inv = e.get_inventory(defines.inventory.lab_input)
            elseif defines.inventory.crafter_input then
              in_inv = e.get_inventory(defines.inventory.crafter_input)
            elseif defines.inventory.furnace_source then
              in_inv = e.get_inventory(defines.inventory.furnace_source)
            end
          end)
          for iname, target_amt in pairs(rules) do
            local want = math.max(1, math.floor(tonumber(target_amt) or 0))
            local cur = 0
            if in_inv and in_inv.valid then pcall(function() cur = in_inv.get_item_count(iname) end) end
            if cur < want then needs_restock = true break end
          end
        end
      end
      if has_out or needs_fuel or needs_restock then
        cands[#cands + 1] = {
          unit_number = e.unit_number,
          name = e.name,
          x = MCP.round(e.position.x, 2),
          y = MCP.round(e.position.y, 2),
          has_output = has_out,
          needs_fuel = needs_fuel,
          needs_restock = needs_restock,
        }
      end
    end
  end

  -- Nearest-neighbor TSP route from AI Engineer's current position to minimize walking!
  local ordered = {}
  local cur_x, cur_y = c.position.x, c.position.y
  local used = {}
  while #ordered < math.min(#cands, max_targets) do
    local best_i, best_d2 = nil, math.huge
    for i = 1, #cands do
      if not used[i] then
        local d2 = (cands[i].x - cur_x)^2 + (cands[i].y - cur_y)^2
        if d2 < best_d2 then best_d2 = d2; best_i = i end
      end
    end
    if not best_i then break end
    used[best_i] = true
    ordered[#ordered + 1] = cands[best_i]
    cur_x, cur_y = cands[best_i].x, cands[best_i].y
  end
  return { ok = true, count = #ordered, targets = MCP.arr(ordered), agent_position = MCP.P(c.position) }
end

local function preflight_put_only_shortage(s, c, ainv, specs)
  if type(specs) ~= "table" or #specs == 0 or not ainv or not ainv.valid then return nil end
  local req_items = {}
  local has_put_req = false
  for _, spec in ipairs(specs) do
    if type(spec) == "table" then
      if spec.take_all == true or type(spec.take) == "table" or (type(spec.items) == "table" and #spec.items > 0) then
        return nil
      end
      if type(spec.put) == "table" then
        for iname, cnt in pairs(spec.put) do
          local n = math.floor(tonumber(cnt) or 0)
          if type(iname) == "string" and iname ~= "" and n > 0 then
            has_put_req = true
            req_items[iname] = (req_items[iname] or 0) + n
          end
        end
      end
      if type(spec.refuel) == "table" then
        local iname = spec.refuel.item or "coal"
        local n = math.max(1, math.floor(tonumber(spec.refuel.put_each) or 10))
        if type(iname) == "string" and iname ~= "" then
          has_put_req = true
          req_items[iname] = (req_items[iname] or 0) + n
        end
      end
      if type(spec.restock) == "table" then
        for _, rules in pairs(spec.restock) do
          if type(rules) == "table" then
            for iname, amt in pairs(rules) do
              local n = math.max(1, math.floor(tonumber(amt) or 0))
              if type(iname) == "string" and iname ~= "" then
                has_put_req = true
                req_items[iname] = (req_items[iname] or 0) + n
              end
            end
          end
        end
      end
    end
  end
  if not has_put_req then return nil end

  local any_in_backpack = false
  local missing = {}
  for iname, need in pairs(req_items) do
    local have = 0
    pcall(function() have = ainv.get_item_count(iname) end)
    if have > 0 then
      any_in_backpack = true
    else
      missing[iname] = need
    end
  end
  if any_in_backpack then return nil end

  local sources = {}
  local scnt = 0
  for iname, _ in pairs(missing) do
    if scnt < 4 and MCP.find_nearest_item_source then
      local ok_src, src = pcall(function() return MCP.find_nearest_item_source(s, c.force, c.position, iname, 160) end)
      if ok_src and src then
        sources[iname] = src
        scnt = scnt + 1
      end
    end
  end
  local parts = {}
  local shortfalls = {}
  for iname, need in pairs(missing) do
    parts[#parts + 1] = string.format("%s×%d", iname, need)
    shortfalls[#shortfalls + 1] = {
      item = iname,
      requested = need,
      available = 0,
      inserted = 0,
      reason = "not_in_backpack",
    }
  end
  table.sort(parts)
  return {
    ok = false,
    reason = "not_in_backpack",
    missing_items = missing,
    put_shortfalls = MCP.arr(shortfalls),
    nearest_sources = (scnt > 0) and sources or nil,
    agent_position = MCP.P(c.position),
    inventory = inv_snapshot(c),
    hint = "AI Engineer backpack has 0 of requested transfer item(s) (" .. table.concat(parts, ", ") .. "). Fetch them via ai_fetch_items or craft first before walking to target machines!",
  }
end

if action == "transfer_batch" then
  local rec, c = require_agent()
  local s = c.surface
  local ainv = c.get_main_inventory()
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local list = args.targets
  if type(list) ~= "table" or #list == 0 then MCP.err("transfer_batch requires targets array") end

  local pre_err = preflight_put_only_shortage(s, c, ainv, list)
  if pre_err then return pre_err end

  local total_put, total_taken = {}, {}
  local done_list, out_of_reach_list, missing_list, fx_targets = {}, {}, {}, {}
  local any_full = false

  for _, spec in ipairs(list) do
    local target = find_friendly_entity(s, c.force, c.position, spec.unit_number, spec.x, spec.y)
    if not target then
      missing_list[#missing_list + 1] = { unit_number = spec.unit_number, x = spec.x, y = spec.y }
    else
      local ent_r = 0.5
      pcall(function()
        local bb = target.bounding_box
        if bb then
          local ew = bb.right_bottom.x - bb.left_top.x
          local eh = bb.right_bottom.y - bb.left_top.y
          ent_r = math.sqrt(ew * ew + eh * eh) * 0.5
        end
      end)
      local dist = math.sqrt((target.position.x - c.position.x)^2 + (target.position.y - c.position.y)^2)
      if dist > rd + ent_r + 1.0 then
        out_of_reach_list[#out_of_reach_list + 1] = {
          unit_number = target.unit_number,
          name = target.name,
          x = MCP.round(target.position.x, 2),
          y = MCP.round(target.position.y, 2),
          distance = MCP.round(dist, 2),
          spec = spec,
        }
      else
        local p_d, t_d, rem, full, p_sf = do_single_transfer(c, ainv, target, spec)
        if full then any_full = true end
        for k, v in pairs(p_d) do total_put[k] = (total_put[k] or 0) + v end
        for k, v in pairs(t_d) do total_taken[k] = (total_taken[k] or 0) + v end
        done_list[#done_list + 1] = {
          unit_number = target.unit_number,
          name = target.name,
          put = p_d,
          taken = t_d,
          remaining_in_target = rem,
          put_shortfalls = (type(p_sf) == "table" and #p_sf > 0) and MCP.arr(p_sf) or nil,
        }
        if args._stream_fx and (next(p_d) or next(t_d)) then
          fx_targets[#fx_targets + 1] = target
        end
      end
    end
  end

  if args._stream_fx and #fx_targets > 0 then
    local col = { r = 0.35, g = 0.9, b = 1.0, a = 0.92 }
    if #fx_targets == 1 then
      MCP.fx_entity(s, c.force, fx_targets[1], "[AI] 装卸物料", col, 120)
    else
      local minx, miny, maxx, maxy = nil, nil, nil, nil
      for i = 1, #fx_targets do
        local t = fx_targets[i]
        if t and t.valid then
          if i <= 12 then
            MCP.fx_entity(s, c.force, t, "", { r = 0.35, g = 0.9, b = 1.0, a = 0.80 }, 180)
          end
          local p = t.position
          if not minx or p.x < minx then minx = p.x end
          if not miny or p.y < miny then miny = p.y end
          if not maxx or p.x > maxx then maxx = p.x end
          if not maxy or p.y > maxy then maxy = p.y end
        end
      end
      if minx then
        MCP.fx_area(s, c.force, { { minx - 1.2, miny - 1.2 }, { maxx + 1.2, maxy + 1.2 } }, string.format("[AI] 批量装卸 ×%d", #fx_targets), col, 240)
      end
    end
  end

  ensure_tick_pilot()
  if #done_list > 0 then
    set_hud(rec, {
      state = "working",
      text = args.hud,
      auto_text = string.format("扫排装卸 %d 台设备", #done_list),
      icon = "item/iron-gear-wheel",
      hold_secs = 2.0,
    })
  end
  local free_slots = nil
  pcall(function() free_slots = ainv.count_empty_stacks() end)
  return {
    ok = true,
    processed = #done_list,
    put = total_put,
    taken = total_taken,
    backpack_full = any_full,
    player_free_slots = free_slots,
    results = MCP.arr(done_list),
    out_of_reach = MCP.arr(out_of_reach_list),
    not_found = (#missing_list > 0) and MCP.arr(missing_list) or nil,
    agent_position = MCP.P(c.position),
    active_jobs = active_jobs_snapshot(agent_id, c),
    inventory = inv_snapshot(c),
  }
end

if action == "pickup_step" then
  -- Real fair-play 'F' key equivalent: character.picking_state = true picks items from belts & ground within pickup range
  local rec, c = require_agent()
  ensure_tick_pilot()
  local before = inv_snapshot(c)
  c.picking_state = args.enable ~= false
  if args.enable ~= false then
    set_hud(rec, {
      state = "working",
      text = args.hud,
      auto_text = "拾取传送带/地面物资",
      icon = "item/transport-belt",
      hold_secs = 2.0,
    })
  else
    set_hud(rec, { state = "thinking", clear_icon = true })
  end
  return {
    ok = true,
    picking = c.picking_state == true,
    position = MCP.P(c.position),
    inventory = before,
  }
end

if action == "transfer" then
  local rec, c = require_agent()
  local s = c.surface
  local tx, ty = args.x, args.y
  if (tx == nil or ty == nil) and type(args.position) == "table" then
    tx = args.position.x or args.position[1]
    ty = args.position.y or args.position[2]
  end
  local target = find_friendly_entity(s, c.force, c.position, args.unit_number, tx, ty)
  if not target or not target.valid then
    return { ok = false, reason = "target_entity_not_found" }
  end
  if target.force ~= c.force then
    return { ok = false, reason = "not_own_force" }
  end
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local ent_r = 0.5
  pcall(function()
    local bb = target.bounding_box
    if bb then
      local ew = bb.right_bottom.x - bb.left_top.x
      local eh = bb.right_bottom.y - bb.left_top.y
      ent_r = math.sqrt(ew * ew + eh * eh) * 0.5
    end
  end)
  local ainv = c.get_main_inventory()
  local pre_err = preflight_put_only_shortage(s, c, ainv, { args })
  if pre_err then
    pre_err.target_position = MCP.P(target.position)
    return pre_err
  end

  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > rd + ent_r + 1.0 then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end

  local put_done, take_done, remaining, backpack_full, put_shortfalls, put_req_total, put_ins_total = do_single_transfer(c, ainv, target, args)
  local free_slots = nil
  pcall(function() free_slots = ainv.count_empty_stacks() end)
  local has_other_op = (args.take_all == true)
    or (type(args.items) == "table" and #args.items > 0)
    or (type(args.take) == "table")
    or (type(args.refuel) == "table")
    or (type(args.restock) == "table")
  local put_zero_failed = (put_req_total or 0) > 0 and (put_ins_total or 0) == 0 and not has_other_op
  local sf_out = (type(put_shortfalls) == "table" and #put_shortfalls > 0) and MCP.arr(put_shortfalls) or nil
  local primary_reason = (put_zero_failed and type(put_shortfalls) == "table" and put_shortfalls[1] and put_shortfalls[1].reason) or nil
  local warning = nil
  if not put_zero_failed and sf_out then
    warning = ((put_ins_total or 0) > 0) and "partial_put_transfer" or "put_had_shortfalls"
  end

  -- Fair-play local power check: when loading materials into a machine/chest, flag if the target itself
  -- or any adjacent electric inserter serving it is disconnected from an electric network (`⚡` icon).
  local power_warnings = nil
  local power_hint = nil
  if (put_ins_total or 0) > 0 and target and target.valid then
    local pw = {}
    pcall(function()
      local function is_unpowered_electric(e)
        if not (e and e.valid) then return false end
        local ok_ep, ep = pcall(function() return e.prototype.electric_energy_source_prototype end)
        if not (ok_ep and ep ~= nil) then return false end
        local ok_nid, nid = pcall(function() return e.electric_network_id end)
        return ok_nid and nid == nil
      end
      if is_unpowered_electric(target) then
        pw[#pw + 1] = {
          name = target.name,
          unit_number = target.unit_number,
          position = MCP.P(target.position),
          role = "target",
          reason = "no_electric_network",
        }
      end
      local adj = s.find_entities_filtered({
        position = target.position,
        radius = 3.5,
        force = c.force,
        type = "inserter",
      })
      for _, ins in ipairs(adj) do
        if is_unpowered_electric(ins) then
          local serves = false
          pcall(function()
            if (ins.pickup_target and ins.pickup_target == target) or (ins.drop_target and ins.drop_target == target) then
              serves = true
            end
          end)
          if serves then
            pw[#pw + 1] = {
              name = ins.name,
              unit_number = ins.unit_number,
              position = MCP.P(ins.position),
              role = "adjacent_inserter",
              reason = "no_electric_network",
            }
          end
        end
      end
    end)
    if #pw > 0 then
      power_warnings = MCP.arr(pw)
      power_hint = string.format(
        "POWER WARNING: %d loaded machine/adjacent inserter(s) have NO electric power (⚡) — place an electric pole nearby before assuming this line is running!",
        #pw
      )
    end
  end

  ensure_tick_pilot()
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = "装卸 " .. MCP.cn_name(target.name),
    icon = "item/iron-gear-wheel",
    hold_secs = 2.0,
  })
  if args._stream_fx and not put_zero_failed then
    MCP.fx_entity(s, c.force, target, "[AI] 装卸物料", { r = 0.35, g = 0.9, b = 1.0, a = 0.95 }, 120)
  end
  return {
    ok = not put_zero_failed,
    reason = primary_reason,
    warning = warning,
    power_warnings = power_warnings,
    hint = power_hint,
    target = { name = target.name, unit_number = target.unit_number, position = MCP.P(target.position) },
    put = put_done,
    taken = take_done,
    put_shortfalls = sf_out,
    remaining_in_target = remaining,
    backpack_full = backpack_full,
    player_free_slots = free_slots,
    agent_position = MCP.P(c.position),
    active_jobs = active_jobs_snapshot(agent_id, c),
    inventory = inv_snapshot(c),
  }
end

-- ==================== RESEARCH (FAIR-PLAY TECH QUEUE ONLY) ====================
if action == "research" then
  local force = MCP.force(args)
  local op = args.op or "start"
  if op == "clear" then
    force.research_queue = {}
    return { ok = true, action = "clear", queue = MCP.arr({}) }
  end
  if op ~= "start" and op ~= "queue" and op ~= "insert_next" then
    MCP.err("invalid op '" .. tostring(op) .. "' (expected 'start', 'queue', 'insert_next', or 'clear')")
  end
  local auto_prereqs = args.auto_prereqs == true
  local MAX_Q = 7

  local req_list = {}
  local req_seen = {}
  local function push_req(name)
    if type(name) == "string" and name ~= "" and not req_seen[name] then
      req_seen[name] = true
      req_list[#req_list + 1] = name
    end
  end
  if type(args.technology) == "string" and args.technology ~= "" then
    push_req(args.technology)
  end
  if type(args.technologies) == "table" then
    for i = 1, #args.technologies do push_req(args.technologies[i]) end
  end
  if #req_list == 0 then
    MCP.err("technology (or technologies array) is required")
  end

  local pending_targets = {}
  local already_done = {}
  for i = 1, #req_list do
    local tname = req_list[i]
    local tech = force.technologies[tname]
    if not tech then
      local suggestions, unlockers = MCP.suggest_technology(force, tname)
      local hint = "Call research_status() without arguments to list available technologies."
      if #unlockers > 0 then
        hint = string.format("'%s' is a recipe unlocked by technology: %s.", tname, table.concat(unlockers, ", "))
      elseif #suggestions > 0 then
        hint = string.format("Unknown technology '%s' (Factorio 2.x did you mean: %s?).", tname, table.concat(suggestions, ", "))
      end
      return {
        ok = false,
        reason = "unknown_technology",
        technology = tname,
        suggestions = (#suggestions > 0) and MCP.arr(suggestions) or nil,
        unlocked_by = (#unlockers > 0) and MCP.arr(unlockers) or nil,
        hint = hint,
      }
    end
    if tech.researched then
      already_done[#already_done + 1] = tname
    else
      pending_targets[#pending_targets + 1] = tname
    end
  end
  if #pending_targets == 0 then
    return {
      ok = false,
      reason = "already_researched",
      technology = req_list[1],
      already_researched = (#already_done > 1) and MCP.arr(already_done) or nil,
    }
  end

  local cur_q = {}
  local cur_q_set = {}
  for _, q in ipairs(force.research_queue or {}) do
    cur_q[#cur_q + 1] = q.name
    cur_q_set[q.name] = true
  end

  local base_satisfied = {}
  if op == "queue" then
    for k, v in pairs(cur_q_set) do base_satisfied[k] = v end
  elseif op == "insert_next" and #cur_q >= 1 then
    base_satisfied[cur_q[1]] = true
  end

  -- Collect deterministic topological order of transitive unresearched prerequisites + targets
  local function build_topo(targets, satisfied, include_targets)
    local out = {}
    local visited = {}
    local target_set = {}
    for i = 1, #targets do target_set[targets[i]] = true end
    local function dfs(tname, depth)
      if depth > 40 or visited[tname] then return end
      local t = force.technologies[tname]
      if not t or t.researched or satisfied[tname] then return end
      visited[tname] = true
      local pnames = {}
      for pname, pre in pairs(t.prerequisites or {}) do
        if not pre.researched and not satisfied[pname] then
          pnames[#pnames + 1] = pname
        end
      end
      table.sort(pnames)
      for pi = 1, #pnames do dfs(pnames[pi], depth + 1) end
      if include_targets or not target_set[tname] then
        out[#out + 1] = tname
      end
    end
    for i = 1, #targets do dfs(targets[i], 0) end
    return out
  end

  if not auto_prereqs then
    local sim_sat = {}
    for k, v in pairs(base_satisfied) do sim_sat[k] = v end
    for i = 1, #pending_targets do
      local tname = pending_targets[i]
      local tech = force.technologies[tname]
      local missing_prereqs = {}
      for pname, pre in pairs(tech.prerequisites or {}) do
        if not pre.researched and not sim_sat[pname] then
          missing_prereqs[#missing_prereqs + 1] = pname
        end
      end
      if #missing_prereqs > 0 then
        table.sort(missing_prereqs)
        local prereq_chain = build_topo({ tname }, sim_sat, false)
        return {
          ok = false,
          reason = "prerequisites_not_met",
          technology = tname,
          missing_prerequisites = MCP.arr(missing_prereqs),
          prerequisite_chain = (#prereq_chain > 0) and MCP.arr(prereq_chain) or nil,
          hint = "Pass auto_prereqs=true to automatically enqueue the transitive prerequisite chain in valid order (up to Factorio's 7-slot research queue).",
        }
      end
      sim_sat[tname] = true
    end
  end

  local raw_ordered = auto_prereqs and build_topo(pending_targets, base_satisfied, true) or pending_targets
  -- Fair-play science pack availability precheck (prevents blindly queueing techs requiring unproduced packs!)
  local pack_info = nil
  pcall(function()
    local surf = MCP.surface(args)
    if surf then pack_info = MCP.available_science_packs(surf, force) end
  end)
  local require_available_packs = args.require_available_packs == true
  local skipped_missing_packs = {}
  local function tech_missing_packs(t)
    if not pack_info or not t or #pack_info.names == 0 then return nil end
    local miss = {}
    pcall(function()
      for _, ing in pairs(t.research_unit_ingredients or {}) do
        if ing and ing.name and not pack_info.present[ing.name] then
          miss[#miss + 1] = ing.name
        end
      end
    end)
    if #miss > 0 then
      table.sort(miss)
      return miss
    end
    return nil
  end
  -- Factorio 2.x / Space Age resilience: filter out trigger-unlocked or disabled technologies from lab queue
  -- (and any tech transitively depending on them) while still queueing every valid lab-researchable prerequisite!
  local ordered = {}
  local skipped_blocked = {}
  local trigger_prereqs = {}
  local blocked_reason_by_name = {}
  for i = 1, #raw_ordered do
    local tn = raw_ordered[i]
    local t = force.technologies[tn]
    local trig = nil
    pcall(function()
      if t and t.prototype and t.prototype.research_trigger then
        trig = MCP.S(t.prototype.research_trigger)
      end
    end)
    if not t then
      blocked_reason_by_name[tn] = "unknown"
      skipped_blocked[#skipped_blocked + 1] = { name = tn, reason = "unknown" }
    elseif not t.enabled then
      blocked_reason_by_name[tn] = "disabled"
      skipped_blocked[#skipped_blocked + 1] = { name = tn, reason = "disabled" }
    elseif trig ~= nil then
      blocked_reason_by_name[tn] = "research_trigger"
      skipped_blocked[#skipped_blocked + 1] = { name = tn, reason = "research_trigger", research_trigger = trig }
      trigger_prereqs[#trigger_prereqs + 1] = { name = tn, research_trigger = trig }
    else
      local dep_blocker = nil
      local dep_kind = nil
      for pname, pre in pairs(t.prerequisites or {}) do
        if not pre.researched and not base_satisfied[pname] and blocked_reason_by_name[pname] then
          dep_blocker = pname
          dep_kind = blocked_reason_by_name[pname]
          break
        end
      end
      if dep_blocker then
        blocked_reason_by_name[tn] = dep_kind
        skipped_blocked[#skipped_blocked + 1] = {
          name = tn,
          reason = "blocked_by_" .. tostring(dep_kind),
          blocked_by = dep_blocker,
        }
      else
        local miss_p = require_available_packs and tech_missing_packs(t) or nil
        if miss_p then
          blocked_reason_by_name[tn] = "missing_packs"
          skipped_missing_packs[#skipped_missing_packs + 1] = {
            name = tn,
            missing_packs = MCP.arr(miss_p),
          }
        else
          ordered[#ordered + 1] = tn
        end
      end
    end
  end
  if #ordered == 0 then
    if #skipped_missing_packs > 0 then
      local alts = MCP.researchable_with_packs(force, pack_info.present, nil, 6)
      local alt_names = {}
      for i = 1, math.min(#alts, 3) do alt_names[#alt_names + 1] = "'" .. tostring(alts[i].name) .. "'" end
      local hint = (#alt_names > 0)
        and string.format("Skipped all requested tech(s) because required science pack(s) are not in labs or produced (>0/m). Available packs: %s -> call ai_research(op='start', technologies=[%s]).", table.concat(pack_info.names, ", "), table.concat(alt_names, ", "))
        or string.format("Skipped all requested tech(s) because required science pack(s) are not in labs or produced (>0/m). Available packs: %s.", table.concat(pack_info.names, ", "))
      return {
        ok = false,
        reason = "missing_science_packs",
        technology = pending_targets[1],
        skipped_missing_packs = MCP.arr(skipped_missing_packs),
        available_packs = MCP.arr(pack_info.names),
        researchable_alternatives = (#alts > 0) and MCP.arr(alts) or nil,
        hint = hint,
      }
    end
    local reason = (#trigger_prereqs > 0) and "trigger_prerequisite_required" or "technology_disabled"
    local hint = (#trigger_prereqs > 0)
      and string.format("Cannot queue in labs yet: '%s' requires physical research_trigger (%s) — complete the trigger action in-game first, or inspect via research_status(technology='%s').", tostring(trigger_prereqs[1].name), tostring(trigger_prereqs[1].research_trigger and trigger_prereqs[1].research_trigger.type or "trigger"), tostring(pending_targets[1]))
      or string.format("Technology '%s' (or a required prerequisite) is currently disabled in this save/scenario.", tostring(pending_targets[1]))
    return {
      ok = false,
      reason = reason,
      technology = pending_targets[1],
      trigger_prerequisites = (#trigger_prereqs > 0) and MCP.arr(trigger_prereqs) or nil,
      skipped_blocked = (#skipped_blocked > 0) and MCP.arr(skipped_blocked) or nil,
      prerequisite_chain = (#raw_ordered > 1) and MCP.arr(raw_ordered) or nil,
      hint = hint,
    }
  end

  local queued_added = {}
  local remaining_chain = {}
  local rejected_by_engine = {}

  -- Helper: restore previous research queue if Factorio 2.x silently wiped the queue on assignment
  local function restore_prev_queue(prev)
    if not prev or #prev == 0 then return {} end
    pcall(function() force.research_queue = prev end)
    local cur_after = force.research_queue or {}
    if #cur_after == 0 then
      for i = 1, #prev do
        pcall(function() force.add_research(prev[i]) end)
      end
      cur_after = force.research_queue or {}
    end
    local rnames = {}
    for _, q in ipairs(cur_after) do rnames[#rnames + 1] = q.name end
    return rnames
  end

  -- Helper: safely apply a replacement research_queue (op='start' / 'insert_next') with read-back
  -- verification and automatic rollback so Factorio 2.x can NEVER silently wipe active research to nil!
  local function apply_queue_safely(new_q, err_reason)
    local ok_set, set_err = pcall(function() force.research_queue = new_q end)
    if not ok_set then
      local restored = restore_prev_queue(cur_q)
      return {
        ok = false,
        reason = err_reason,
        error = tostring(set_err),
        attempted = MCP.arr(new_q),
        restored_queue = (#restored > 0) and MCP.arr(restored) or nil,
        current_research = force.current_research and force.current_research.name or nil,
        queue = MCP.arr(restored),
      }
    end
    local actual_q = force.research_queue or {}
    if #actual_q == 0 and #new_q > 0 then
      -- Factorio 2.x silently cleared the queue and dropped new_q without raising a Lua error.
      -- Retry element-by-element via force.add_research so valid entries still take effect!
      for i = 1, #new_q do
        local added = false
        pcall(function() added = force.add_research(new_q[i]) == true end)
        if not added then
          rejected_by_engine[#rejected_by_engine + 1] = new_q[i]
        end
      end
      actual_q = force.research_queue or {}
    end
    if #actual_q == 0 or force.current_research == nil then
      local restored = restore_prev_queue(cur_q)
      return {
        ok = false,
        reason = "engine_rejected_research_queue",
        technology = pending_targets[1],
        attempted = MCP.arr(new_q),
        rejected_by_engine = (#rejected_by_engine > 0) and MCP.arr(rejected_by_engine) or MCP.arr(new_q),
        restored_queue = (#restored > 0) and MCP.arr(restored) or nil,
        current_research = force.current_research and force.current_research.name or nil,
        queue = MCP.arr(restored),
        hint = "Factorio rejected the requested research queue; previous active research was restored automatically so labs do not stall. Inspect prerequisites/triggers with research_status(technology='" .. tostring(pending_targets[1]) .. "').",
      }
    end
    local actual_set = {}
    for _, q in ipairs(actual_q) do actual_set[q.name] = true end
    local kept_added = {}
    local rej_seen = {}
    for i = 1, #rejected_by_engine do rej_seen[rejected_by_engine[i]] = true end
    for i = 1, #queued_added do
      local tn = queued_added[i]
      if actual_set[tn] then
        kept_added[#kept_added + 1] = tn
      elseif not rej_seen[tn] then
        rej_seen[tn] = true
        rejected_by_engine[#rejected_by_engine + 1] = tn
      end
    end
    queued_added = kept_added
    return nil
  end

  if op == "start" then
    local new_q = {}
    for i = 1, #ordered do
      if #new_q < MAX_Q then
        new_q[#new_q + 1] = ordered[i]
        queued_added[#queued_added + 1] = ordered[i]
      else
        remaining_chain[#remaining_chain + 1] = ordered[i]
      end
    end
    local fail_res = apply_queue_safely(new_q, "cannot_start_research")
    if fail_res then return fail_res end
  elseif op == "queue" then
    local to_add = {}
    for i = 1, #ordered do
      if not cur_q_set[ordered[i]] then to_add[#to_add + 1] = ordered[i] end
    end
    if #to_add == 0 then
      return {
        ok = false,
        reason = "already_queued",
        technology = pending_targets[1],
        queue = MCP.arr(cur_q),
      }
    end
    local free_slots = MAX_Q - #cur_q
    if free_slots <= 0 then
      return {
        ok = false,
        reason = "queue_full",
        technology = pending_targets[1],
        queue_len = #cur_q,
        max_queue_len = MAX_Q,
        queue = MCP.arr(cur_q),
        prerequisite_chain = (#to_add > 1) and MCP.arr(to_add) or nil,
        hint = "Factorio's native research queue holds at most 7 technologies; wait for a slot to open or use op='insert_next' / op='clear'.",
      }
    end
    for i = 1, #to_add do
      if #queued_added < free_slots then
        local added = force.add_research(to_add[i])
        if added then
          queued_added[#queued_added + 1] = to_add[i]
        else
          remaining_chain[#remaining_chain + 1] = to_add[i]
        end
      else
        remaining_chain[#remaining_chain + 1] = to_add[i]
      end
    end
    if #queued_added == 0 then
      return {
        ok = false,
        reason = "cannot_queue_research",
        technology = pending_targets[1],
        attempted = MCP.arr(to_add),
        skipped_blocked = (#skipped_blocked > 0) and MCP.arr(skipped_blocked) or nil,
        queue = MCP.arr(cur_q),
        hint = "Inspect exact prerequisites and research triggers with research_status(technology='" .. tostring(pending_targets[1]) .. "').",
      }
    end
  else -- op == "insert_next": keep active slot 1 & its progress, insert new chain immediately after slot 1
    local new_q = {}
    local in_new = {}
    if #cur_q >= 1 then
      new_q[1] = cur_q[1]
      in_new[cur_q[1]] = true
    end
    for i = 1, #ordered do
      local tn = ordered[i]
      if not in_new[tn] then
        if #new_q < MAX_Q then
          new_q[#new_q + 1] = tn
          in_new[tn] = true
          queued_added[#queued_added + 1] = tn
        else
          remaining_chain[#remaining_chain + 1] = tn
        end
      end
    end
    -- Preserve existing queued items behind the inserted chain whenever their prerequisites remain satisfied
    for i = 2, #cur_q do
      local old_t = cur_q[i]
      if not in_new[old_t] and #new_q < MAX_Q then
        local t = force.technologies[old_t]
        local prereqs_ok = true
        if t then
          for pname, pre in pairs(t.prerequisites or {}) do
            if not pre.researched and not in_new[pname] then
              prereqs_ok = false
              break
            end
          end
        end
        if prereqs_ok then
          new_q[#new_q + 1] = old_t
          in_new[old_t] = true
        end
      end
    end
    local fail_res = apply_queue_safely(new_q, "cannot_insert_research")
    if fail_res then return fail_res end
  end

  local qnames = {}
  for _, q in ipairs(force.research_queue or {}) do qnames[#qnames + 1] = q.name end
  local lead_tech = queued_added[1] or pending_targets[1]
  local lead_obj = force.technologies[lead_tech]
  local rec = get_record()
  if rec then
    ensure_tick_pilot()
    set_hud(rec, {
      state = "working",
      text = args.hud,
      auto_text = "研发 " .. MCP.cn_name(lead_tech),
      icon = "item/lab",
      hold_secs = 2.5,
    })
  end
  if args._stream_fx then
    local btxt = "[AI] 排队研发科技: " .. MCP.cn_name(lead_tech)
    pcall(function()
      if lead_obj and lead_obj.localised_name then btxt = { "", "[AI] 排队研发科技: ", lead_obj.localised_name } end
    end)
    MCP.fx_banner(force, btxt, { r = 0.35, g = 0.88, b = 1.0, a = 0.96 }, 420)
  end
  local missing_pack_warning = nil
  if pack_info and #pack_info.names > 0 and #queued_added > 0 then
    local warn_tech, warn_miss = nil, nil
    for i = 1, #queued_added do
      local tn = queued_added[i]
      local mp = tech_missing_packs(force.technologies[tn])
      if mp then
        warn_tech, warn_miss = tn, mp
        break
      end
    end
    if warn_tech and warn_miss then
      local alts = MCP.researchable_with_packs(force, pack_info.present, warn_tech, 6)
      local alt_names = {}
      for i = 1, math.min(#alts, 3) do alt_names[#alt_names + 1] = "'" .. tostring(alts[i].name) .. "'" end
      local alt_hint = (#alt_names > 0)
        and string.format(" Switch immediately via ai_research(op='start', technologies=[%s]) or pass require_available_packs=true.", table.concat(alt_names, ", "))
        or " Automate those science packs before labs stall at 0%."
      missing_pack_warning = {
        technology = warn_tech,
        missing_packs = MCP.arr(warn_miss),
        available_packs = MCP.arr(pack_info.names),
        researchable_alternatives = (#alts > 0) and MCP.arr(alts) or nil,
        hint = string.format(
          "WARNING: Queued '%s' requires science pack(s) [%s] which have 0 in labs and 0/min production (available: %s).%s",
          warn_tech, table.concat(warn_miss, ", "), table.concat(pack_info.names, ", "), alt_hint
        ),
      }
    end
  end
  local cur_res = force.current_research
  local res_prog = nil
  local hud_pct = nil
  if cur_res ~= nil then
    pcall(function()
      local p = force.research_progress
      if type(p) == "number" then
        res_prog = MCP.round(p, 4)
        hud_pct = math.floor(p * 100 + 1e-6)
      end
    end)
  end
  return {
    ok = true,
    op = op,
    technology = pending_targets[1],
    queued_added = MCP.arr(queued_added),
    rejected_by_engine = (#rejected_by_engine > 0) and MCP.arr(rejected_by_engine) or nil,
    remaining_chain = (#remaining_chain > 0) and MCP.arr(remaining_chain) or nil,
    skipped_blocked = (#skipped_blocked > 0) and MCP.arr(skipped_blocked) or nil,
    skipped_missing_packs = (#skipped_missing_packs > 0) and MCP.arr(skipped_missing_packs) or nil,
    missing_pack_warning = missing_pack_warning,
    trigger_prerequisites = (#trigger_prereqs > 0) and MCP.arr(trigger_prereqs) or nil,
    already_researched = (#already_done > 0) and MCP.arr(already_done) or nil,
    current_research = cur_res and cur_res.name or nil,
    research_progress = res_prog,
    hud_progress_percent = hud_pct,
    queue = MCP.arr(qnames),
  }
end

-- ==================== PLACE GHOSTS (FAIR-PLAY CTRL+V PLANNING ONLY) ====================
if action == "place_ghosts" then
  local surface = MCP.surface(args)
  local force = MCP.force(args)
  local bp_str = args.blueprint_string
  if args.upload_key then bp_str = MCP.take_upload(args.upload_key) end
  if type(bp_str) ~= "string" or bp_str == "" then MCP.err("blueprint_string is required") end
  local pos = args.position
  if not pos and args.x ~= nil and args.y ~= nil then pos = { x = tonumber(args.x), y = tonumber(args.y) } end
  if not pos or pos.x == nil or pos.y == nil then MCP.err("position {x, y} is required") end
  if not MCP.is_charted(surface, force, pos.x, pos.y) then
    return { ok = false, reason = "unexplored_fog_of_war", position = MCP.P(pos) }
  end
  local dir = defines.direction.north
  if args.direction ~= nil then
    if type(args.direction) == "number" then dir = math.floor(args.direction) % 16
    elseif type(args.direction) == "string" then
      local d = defines.direction[string.lower(args.direction)]
      if d ~= nil then dir = d end
    end
  end
  local inv = game.create_inventory(1)
  local decon_span_count = 0
  local decon_belts_ordered = 0
  local wires_connected_delta = 0
  local do_clear_span = (args.clear_span ~= false)
  local do_replace_belt = (args.replace_belt ~= false)
  local ok_imp, res_or_err = pcall(function()
    local st = inv[1]
    local rc = st.import_stack(bp_str)
    if rc ~= 0 and rc ~= -1 then error("import_stack failed with code " .. tostring(rc)) end
    if not st.is_blueprint then error("string must be a single blueprint (not a book)") end
    -- Measure existing wire connections inside blueprint bounds before/after build_blueprint so
    -- pure-wiring blueprints stamped over already-built entities report real wires_connected!
    local wire_area = nil
    local function count_wires_in_area(a)
      local total = 0
      pcall(function()
        local ents = surface.find_entities_filtered({ area = a, force = force })
        for i = 1, #ents do
          local e = ents[i]
          if e.valid then
            local ccs = e.get_wire_connectors(false)
            if ccs then
              for _, conn in pairs(ccs) do
                if conn and conn.valid then
                  total = total + (conn.connection_count or 0)
                end
              end
            end
          end
        end
      end)
      return total
    end
    local wires_before = 0
    local bents = nil
    pcall(function()
      bents = st.get_blueprint_entities()
      if bents and #bents > 0 then
        local max_span = 0
        for i = 1, #bents do
          local p = bents[i].position
          if p then
            local d = math.max(math.abs(p.x), math.abs(p.y))
            if d > max_span then max_span = d end
          end
        end
        local pad = math.min(64, max_span + 6)
        wire_area = { { pos.x - pad, pos.y - pad }, { pos.x + pad, pos.y + pad } }
        wires_before = count_wires_in_area(wire_area)
      end
    end)
    -- Strictly ghosts only (build_mode.normal by default, or Shift+Click build_mode.forced when clear_obstacles/force_build=true; NEVER instant/revive!)
    local bmode = (args.clear_obstacles == true or args.force_build == true)
      and defines.build_mode.forced
      or defines.build_mode.normal
    local ghosts = st.build_blueprint({
      surface = surface,
      force = force,
      position = pos,
      direction = dir,
      build_mode = bmode,
    })
    local placed_total = ghosts and #ghosts or 0

    -- Fair-play splitter/underground-belt ghost replacement over existing plain own-force `transport-belt`s:
    -- Vanilla `normal`/`forced` build_blueprint refuses to place a 2x1 splitter ghost on top of existing
    -- straight belts. When `replace_belt ~= false`, verify that a target splitter/underground-belt footprint
    -- overlaps ONLY plain own-force `transport-belt`s (NEVER machines/inserters/chests/poles/splitters),
    -- then issue native Factorio 2.x Ctrl+Shift+Click (`defines.build_mode.superforced`) on ONLY that single
    -- verified entity so construction bots fairly deconstruct the old belts and build the new splitter/underground.
    if do_replace_belt then
      pcall(function()
        local candidates = {}
        if type(args.belt_modifier_targets) == "table" and #args.belt_modifier_targets > 0 then
          for _, t in ipairs(args.belt_modifier_targets) do
            if type(t) == "table" and t.name and t.x ~= nil and t.y ~= nil then
              candidates[#candidates + 1] = t
            end
          end
        elseif bents and #bents > 0 then
          -- Fallback for direct `ai_place_ghosts` calls: compute centered world coords for splitter/underground entries
          local minx, miny, maxx, maxy = math.huge, math.huge, -math.huge, -math.huge
          for _, be in ipairs(bents) do
            if be.position then
              if be.position.x < minx then minx = be.position.x end
              if be.position.y < miny then miny = be.position.y end
              if be.position.x > maxx then maxx = be.position.x end
              if be.position.y > maxy then maxy = be.position.y end
            end
          end
          local bcx, bcy = (minx + maxx) * 0.5, (miny + maxy) * 0.5
          local rsteps = math.floor(dir / 4) % 4
          for _, be in ipairs(bents) do
            local p = be.name and prototypes.entity[be.name]
            if p and (p.type == "splitter" or p.type == "underground-belt") and be.position then
              local rx, ry = be.position.x - bcx, be.position.y - bcy
              if rsteps == 1 then rx, ry = -ry, rx
              elseif rsteps == 2 then rx, ry = -rx, -ry
              elseif rsteps == 3 then rx, ry = ry, -rx end
              local bdir = ((be.direction or 0) + rsteps * 4) % 16
              candidates[#candidates + 1] = {
                name = be.name,
                x = pos.x + rx,
                y = pos.y + ry,
                direction = bdir,
                type = be.type,
                input_priority = be.input_priority,
                output_priority = be.output_priority,
                filter = be.filter,
                quality = be.quality,
              }
            end
          end
        end
        local skip_bg = {
          resource = true, corpse = true, ["character-corpse"] = true, ["item-entity"] = true,
          ["particle-source"] = true, ["smoke-with-trigger"] = true, ["highlight-box"] = true,
          ["flying-text"] = true, ["speech-bubble"] = true, ["deconstructible-tile-proxy"] = true,
          ["item-request-proxy"] = true, ["tile-ghost"] = true, ["optimized-particle"] = true,
          ["construction-robot"] = true, ["logistic-robot"] = true, ["combat-robot"] = true,
          character = true, fire = true, sticker = true, projectile = true, stream = true, beam = true,
        }
        for _, cand in ipairs(candidates) do
          local proto = cand.name and prototypes.entity[cand.name]
          if proto and (proto.type == "splitter" or proto.type == "underground-belt") then
            local cdir = defines.direction.north
            if type(cand.direction) == "number" then cdir = math.floor(cand.direction) % 16
            elseif type(cand.direction) == "string" then
              local dd = defines.direction[string.lower(cand.direction)]
              if dd ~= nil then cdir = dd end
            end
            local cx, cy = tonumber(cand.x), tonumber(cand.y)
            if cx and cy then
              local bb = proto.collision_box
              local ltx, lty = bb and bb.left_top.x or -0.45, bb and bb.left_top.y or -0.45
              local rbx, rby = bb and bb.right_bottom.x or 0.45, bb and bb.right_bottom.y or 0.45
              if cdir == defines.direction.east then
                ltx, lty, rbx, rby = -rby, ltx, -lty, rbx
              elseif cdir == defines.direction.south then
                ltx, lty, rbx, rby = -rbx, -rby, -ltx, -lty
              elseif cdir == defines.direction.west then
                ltx, lty, rbx, rby = lty, -rbx, rby, -ltx
              end
              local tw = proto.tile_width or math.max(1, math.ceil(rbx - ltx))
              local th = proto.tile_height or math.max(1, math.ceil(rby - lty))
              if cdir == defines.direction.east or cdir == defines.direction.west then tw, th = th, tw end
              local sx = (tw % 2 == 1) and (math.floor(cx) + 0.5) or math.floor(cx + 0.5)
              local sy = (th % 2 == 1) and (math.floor(cy) + 0.5) or math.floor(cy + 0.5)
              -- Skip if target entity or its ghost is already present
              local already = false
              local plain_belts = {}
              local has_foreign = false
              local hits = surface.find_entities_filtered({
                area = { { sx + ltx + 0.05, sy + lty + 0.05 }, { sx + rbx - 0.05, sy + rby - 0.05 } },
              })
              for _, h in ipairs(hits) do
                if h.valid and not skip_bg[h.type] then
                  if h.force == force and (h.name == cand.name or (h.type == "entity-ghost" and h.ghost_name == cand.name))
                    and math.abs(h.position.x - sx) < 0.35 and math.abs(h.position.y - sy) < 0.35
                  then
                    already = true
                    break
                  elseif h.force == force and h.type == "transport-belt" then
                    plain_belts[#plain_belts + 1] = h
                  elseif h.force == force and h.type == "entity-ghost" and h.ghost_type == "transport-belt" then
                    plain_belts[#plain_belts + 1] = h
                  else
                    has_foreign = true
                    break
                  end
                end
              end
              if not already and not has_foreign and #plain_belts > 0 then
                -- Strictly single-entity fair-play superforced blueprint over verified plain transport-belts only!
                local sinv = game.create_inventory(1)
                local ok_s, s_res = pcall(function()
                  local sbp = sinv[1]
                  sbp.set_stack("blueprint")
                  local b_ent = {
                    entity_number = 1,
                    name = cand.name,
                    position = { x = 0, y = 0 },
                    direction = cdir,
                  }
                  if proto.type == "underground-belt" then
                    local bt = cand.type or cand.belt_to_ground_type
                    if bt == "input" or bt == "output" then b_ent.type = bt end
                  elseif proto.type == "splitter" then
                    if cand.input_priority then b_ent.input_priority = cand.input_priority end
                    if cand.output_priority then b_ent.output_priority = cand.output_priority end
                    if cand.filter then b_ent.filter = cand.filter end
                  end
                  if cand.quality then b_ent.quality = cand.quality end
                  sbp.set_blueprint_entities({ b_ent })
                  local sgh = sbp.build_blueprint({
                    surface = surface,
                    force = force,
                    position = { x = sx, y = sy },
                    direction = defines.direction.north,
                    build_mode = defines.build_mode.superforced,
                  })
                  return sgh and #sgh or 0
                end)
                sinv.destroy()
                if ok_s and type(s_res) == "number" and s_res > 0 then
                  placed_total = placed_total + s_res
                  for _, pb in ipairs(plain_belts) do
                    if pb.valid and pb.to_be_deconstructed() then
                      decon_belts_ordered = decon_belts_ordered + 1
                    end
                  end
                end
              end
            end
          end
        end
      end)
    end
    if wire_area then
      local wires_after = count_wires_in_area(wire_area)
      if wires_after > wires_before then
        wires_connected_delta = math.floor((wires_after - wires_before + 1) / 2)
      end
    end
    -- Fair-play underground span cleanup in ghost mode: issue order_deconstruction on redundant straight interior
    -- surface pipes/belts between newly placed paired underground hoods (skipping any perpendicular branch).
    if do_clear_span and ghosts and #ghosts >= 2 then
      pcall(function()
        local p2g, ub = {}, {}
        for _, g in ipairs(ghosts) do
          if g and g.valid and g.type == "entity-ghost" then
            if g.ghost_type == "pipe-to-ground" then p2g[#p2g + 1] = g
            elseif g.ghost_type == "underground-belt" then ub[#ub + 1] = g end
          end
        end
        local function clear_ghost_span(a, b, target_type, axis_dir)
          local p1, p2 = a.position, b.position
          local dx, dy = p2.x - p1.x, p2.y - p1.y
          local steps = math.floor(math.max(math.abs(dx), math.abs(dy)) + 0.5)
          if (math.abs(dx) >= 0.1 and math.abs(dy) >= 0.1) or steps < 2 or steps > 10 then return end
          local sx = dx > 0.1 and 1 or (dx < -0.1 and -1 or 0)
          local sy = dy > 0.1 and 1 or (dy < -0.1 and -1 or 0)
          local px_off, py_off = -sy, sx
          for k = 1, steps - 1 do
            local tx, ty = p1.x + sx * k, p1.y + sy * k
            local mids = surface.find_entities_filtered({ force = force, type = target_type, position = { x = tx, y = ty }, radius = 0.45 })
            local mid = mids[1]
            if mid and mid.valid and (axis_dir == nil or mid.direction == axis_dir) then
              local has_branch = false
              for _, sgn in ipairs({ -1, 1 }) do
                local nx, ny = tx + px_off * sgn, ty + py_off * sgn
                local side = surface.find_entities_filtered({ force = force, position = { x = nx, y = ny }, radius = 0.45 })
                for _, se in ipairs(side) do
                  if se.valid and se ~= mid then
                    if target_type == "pipe" then
                      local fc = 0
                      pcall(function() fc = se.fluids_count or 0 end)
                      if fc > 0 then has_branch = true break end
                    else
                      if se.type == "transport-belt" or se.type == "underground-belt" or se.type == "splitter" then
                        local dv = MCP.dir_vec(se.direction)
                        if dv and math.abs((se.position.x + dv.x) - tx) < 0.6 and math.abs((se.position.y + dv.y) - ty) < 0.6 then
                          has_branch = true break
                        end
                      end
                    end
                  end
                end
                if has_branch then break end
              end
              if not has_branch and mid.order_deconstruction(force) then
                decon_span_count = decon_span_count + 1
              end
            end
          end
        end
        for i = 1, #p2g do
          for j = i + 1, #p2g do
            local a, b = p2g[i], p2g[j]
            local da = MCP.dir_vec(a.direction)
            local db = MCP.dir_vec(b.direction)
            -- Above-ground ports face OPPOSITE each other; underground tunnel goes -da from a to b
            if da and db and da.x == -db.x and da.y == -db.y then
              local dx, dy = b.position.x - a.position.x, b.position.y - a.position.y
              if (dx * (-da.x) + dy * (-da.y)) > 1.5 and (math.abs(dx) < 0.1 or math.abs(dy) < 0.1) then
                clear_ghost_span(a, b, "pipe", nil)
              end
            end
          end
        end
        for i = 1, #ub do
          for j = i + 1, #ub do
            local a, b = ub[i], ub[j]
            if a.direction == b.direction and a.belt_to_ground_type ~= b.belt_to_ground_type then
              local inp = (a.belt_to_ground_type == "input") and a or b
              local outp = (inp == a) and b or a
              local dv = MCP.dir_vec(inp.direction)
              if dv then
                local dx, dy = outp.position.x - inp.position.x, outp.position.y - inp.position.y
                if (dx * dv.x + dy * dv.y) > 1.5 and (math.abs(dx) < 0.1 or math.abs(dy) < 0.1) then
                  clear_ghost_span(inp, outp, "transport-belt", inp.direction)
                end
              end
            end
          end
        end
      end)
    end
    return placed_total
  end)
  inv.destroy()
  if not ok_imp then
    return { ok = false, reason = "ghost_placement_failed", detail = tostring(res_or_err) }
  end
  if res_or_err > 0 then
    local rec = get_record()
    if rec then
      ensure_tick_pilot()
      set_hud(rec, {
        state = "working",
        text = args.hud,
        auto_text = string.format("规划蓝图虚影 (%d)", res_or_err),
        icon = "item/blueprint",
        hold_secs = 2.5,
      })
    end
    if args._stream_fx then
      MCP.fx_area(
        surface,
        force,
        { { pos.x - 4, pos.y - 4 }, { pos.x + 4, pos.y + 4 } },
        string.format("[AI] 规划蓝图虚影 (%d)", res_or_err),
        { r = 0.35, g = 0.85, b = 1.0, a = 0.95 },
        600
      )
    end
  end
  -- O(1) own-force construction robot coverage check so placing ghosts into a 0-bot network warns immediately
  local gh_covered, gh_bots, gh_rports = false, 0, 0
  pcall(function()
    local ln = surface.find_logistic_network_by_position(pos, force)
    if ln and ln.valid then
      gh_covered = true
      gh_bots = ln.all_construction_robots or 0
      gh_rports = #(ln.cells or {})
    end
    if (not gh_covered) or gh_bots == 0 then
      for _, net in pairs(force.logistic_networks[surface.name] or {}) do
        if net and net.valid then
          local nbots = net.all_construction_robots or 0
          local ncells = #(net.cells or {})
          if (not gh_covered) or nbots > gh_bots then
            for _, cell in ipairs(net.cells or {}) do
              if cell and cell.valid and cell.is_in_construction_range(pos) then
                gh_covered = true
                if nbots > gh_bots or (nbots == gh_bots and ncells > gh_rports) then
                  gh_bots = nbots
                  gh_rports = ncells
                end
                break
              end
            end
          end
        end
      end
    end
  end)
  local zero_bots_warn = (res_or_err > 0) and gh_covered and (gh_bots == 0)
  local gh_nudge = zero_bots_warn and string.format(
    "WARNING: Placed %d ghost(s) inside a %d-roboport network with 0 construction-robots! Ghosts will sit unbuilt until you insert construction-robot(s) into a roboport via ai_transfer (or build physically with ai_place / ai_build_blueprint(mode='hand')).",
    res_or_err, gh_rports
  ) or nil
  return {
    ok = true,
    ghosts_placed = res_or_err,
    wires_connected = wires_connected_delta > 0 and wires_connected_delta or nil,
    deconstruct_span_count = decon_span_count > 0 and decon_span_count or nil,
    deconstruct_belts_ordered = decon_belts_ordered > 0 and decon_belts_ordered or nil,
    construction_coverage = {
      covered = gh_covered,
      construction_robots = gh_bots,
      roboport_cells = gh_rports,
    },
    empty_roboport_warning = zero_bots_warn or nil,
    action_nudge = gh_nudge,
    surface = surface.name,
    position = MCP.P(pos),
    note = zero_bots_warn
      and string.format("Ghosts placed, BUT roboport network (%d roboports) has 0 construction-robots — insert construction-robots into a roboport or build manually with ai_place!", gh_rports)
      or "Ghosts only (zero free items). Construction bots or ai_place must supply real items to build them.",
  }
end

-- ==================== REPAIR (FAIR-PLAY REPAIR-PACK CONSUMPTION) ====================
local function is_repairable_entity(e, force)
  if not e or not e.valid then return false end
  if e.force ~= force then return false end
  if e.type == "character" then return false end
  local mh = e.max_health
  if not mh or mh <= 0 or not e.health or e.health >= (mh - 0.01) then return false end
  local not_rep = false
  pcall(function()
    if e.prototype and e.prototype.has_flag and e.prototype.has_flag("not-repairable") then
      not_rep = true
    end
  end)
  return not not_rep
end

local function count_repair_tools(ainv)
  local packs, total_dur = 0, 0
  if not ainv or not ainv.valid then return 0, 0 end
  pcall(function()
    for i = 1, #ainv do
      local st = ainv[i]
      if st and st.valid_for_read then
        local ip = prototypes.item[st.name]
        if ip and ip.type == "repair-tool" then
          local cnt = st.count or 1
          packs = packs + cnt
          local max_d = 300
          pcall(function() max_d = ip.get_durability(st.quality) or 300 end)
          local cur_d = st.durability or max_d
          total_dur = total_dur + cur_d + math.max(0, cnt - 1) * max_d
        end
      end
    end
  end)
  return packs, MCP.round(total_dur, 1)
end

local function drain_repair_tools(ainv, need_hp)
  local rem = need_hp
  local total_drained = 0
  if not ainv or not ainv.valid or rem <= 0 then return 0 end
  for i = 1, #ainv do
    if rem <= 0.001 then break end
    local st = ainv[i]
    if st and st.valid_for_read then
      local ip = prototypes.item[st.name]
      if ip and ip.type == "repair-tool" then
        local ok_d, drained = pcall(function() return st.drain_durability(rem) end)
        if ok_d and type(drained) == "number" and drained > 0 then
          total_drained = total_drained + drained
          rem = rem - drained
        end
      end
    end
  end
  return total_drained
end

local function find_repair_target(s, force, cpos, un, x, y, req_name)
  if un then
    local near = s.find_entities_filtered({ force = force, position = cpos, radius = 64 })
    for _, e in pairs(near) do
      if e.valid and e.unit_number == un then return e end
    end
    for _, e in pairs(s.find_entities_filtered({ force = force })) do
      if e.valid and e.unit_number == un then return e end
    end
    return nil
  end
  if x == nil or y == nil then return nil end
  local tx, ty = tonumber(x), tonumber(y)
  if tx == nil or ty == nil then return nil end
  local hits = s.find_entities_filtered({ force = force, position = { tx, ty }, radius = 2.0 })
  local best_dmg, best_dmg_d2 = nil, math.huge
  local best_any, best_any_d2 = nil, math.huge
  for _, e in pairs(hits) do
    if e.valid and e.type ~= "character" and (not req_name or req_name == "" or e.name == req_name) then
      local d2 = (e.position.x - tx)^2 + (e.position.y - ty)^2
      if is_repairable_entity(e, force) then
        if d2 < best_dmg_d2 then best_dmg = e; best_dmg_d2 = d2 end
      else
        if d2 < best_any_d2 then best_any = e; best_any_d2 = d2 end
      end
    end
  end
  return best_dmg or best_any
end

local function missing_repair_pack_info(c)
  local cq = find_crafting_queue_match(c, "repair-pack")
  local rp = c.force and c.force.recipes and c.force.recipes["repair-pack"]
  local recipe_locked = (rp ~= nil and rp.enabled == false)
  local ul = recipe_locked and find_unlock_tech(c.force, "repair-pack") or nil
  local hint
  if cq then
    hint = string.format("repair-pack is queued for hand-crafting (slot #%d); wait with ai_wait(until=['craft']) before repairing.", cq.index)
  elseif recipe_locked then
    local tname = (ul and ul.tech) or "repair-pack"
    hint = string.format("No repair-pack in backpack AND recipe 'repair-pack' is still locked in Factorio 2.x; research technology '%s' first (ai_research(technology='%s')) before crafting repair packs.", tname, tname)
  else
    hint = "No repair-pack in AI Engineer backpack; craft repair-pack (2 electronic-circuit + 2 iron-gear-wheel) or obtain one first."
  end
  return {
    recipe_locked = recipe_locked or nil,
    required_tech = ul and ul.tech or nil,
    prerequisites_met = ul and ul.prerequisites_met or nil,
    missing_prerequisites = ul and ul.missing_prerequisites or nil,
    in_crafting_queue = cq ~= nil or nil,
    crafting_queue_index = cq and cq.index or nil,
    hint = hint,
  }
end

if action == "repair_plan" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local radius = math.max(1, math.min(64, tonumber(args.radius) or 10))
  local cx, cy = c.position.x, c.position.y
  if args.position then
    cx = tonumber(args.position.x or args.position[1]) or cx
    cy = tonumber(args.position.y or args.position[2]) or cy
  elseif args.x ~= nil and args.y ~= nil then
    cx = tonumber(args.x) or cx
    cy = tonumber(args.y) or cy
  end
  local max_targets = math.max(1, math.min(32, math.floor(tonumber(args.limit) or 24)))
  local req_name = args.name
  local ents = s.find_entities_filtered({
    force = force,
    area = { { cx - radius, cy - radius }, { cx + radius, cy + radius } },
  })
  local cands = {}
  for _, e in ipairs(ents) do
    if is_repairable_entity(e, force)
      and (not req_name or req_name == "" or e.name == req_name)
      and MCP.is_charted(s, force, e.position.x, e.position.y)
    then
      local d2 = (e.position.x - cx)^2 + (e.position.y - cy)^2
      if d2 <= (radius + 0.5)^2 then
        cands[#cands + 1] = {
          unit_number = e.unit_number,
          name = e.name,
          x = MCP.round(e.position.x, 2),
          y = MCP.round(e.position.y, 2),
          health = MCP.round(e.health, 1),
          max_health = e.max_health,
        }
      end
    end
  end
  local ordered = {}
  local cur_x, cur_y = c.position.x, c.position.y
  local used = {}
  while #ordered < math.min(#cands, max_targets) do
    local best_i, best_d2 = nil, math.huge
    for i = 1, #cands do
      if not used[i] then
        local d2 = (cands[i].x - cur_x)^2 + (cands[i].y - cur_y)^2
        if d2 < best_d2 then best_d2 = d2; best_i = i end
      end
    end
    if not best_i then break end
    used[best_i] = true
    ordered[#ordered + 1] = cands[best_i]
    cur_x, cur_y = cands[best_i].x, cands[best_i].y
  end
  local packs, dur = count_repair_tools(c.get_main_inventory())
  local pack_diag = (packs <= 0 or dur <= 0) and missing_repair_pack_info(c) or nil
  return {
    ok = true,
    count = #ordered,
    targets = MCP.arr(ordered),
    repair_packs = packs,
    repair_durability = dur,
    recipe_locked = pack_diag and pack_diag.recipe_locked or nil,
    required_tech = pack_diag and pack_diag.required_tech or nil,
    prerequisites_met = pack_diag and pack_diag.prerequisites_met or nil,
    missing_prerequisites = pack_diag and pack_diag.missing_prerequisites or nil,
    in_crafting_queue = pack_diag and pack_diag.in_crafting_queue or nil,
    crafting_queue_index = pack_diag and pack_diag.crafting_queue_index or nil,
    hint = pack_diag and pack_diag.hint or nil,
    agent_position = MCP.P(c.position),
    inventory = (packs <= 0 or dur <= 0) and inv_snapshot(c) or nil,
  }
end

if action == "repair" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local tx, ty = args.x, args.y
  if (tx == nil or ty == nil) and type(args.position) == "table" then
    tx = args.position.x or args.position[1]
    ty = args.position.y or args.position[2]
  end
  local target = find_repair_target(s, force, c.position, tonumber(args.unit_number), tx, ty, args.name)
  if not target or not target.valid then
    return { ok = false, reason = "target_entity_not_found" }
  end
  if target.force ~= force then
    return { ok = false, reason = "not_own_force" }
  end
  if target.type == "character" then
    return { ok = false, reason = "cannot_repair_character" }
  end
  if not target.max_health or target.max_health <= 0 then
    return { ok = false, reason = "not_repairable", name = target.name }
  end
  if target.health >= target.max_health - 0.01 then
    return {
      ok = true,
      already_full_health = true,
      repaired = false,
      entity = { name = target.name, unit_number = target.unit_number, position = MCP.P(target.position) },
      health = MCP.round(target.health, 1),
      max_health = target.max_health,
    }
  end
  if not is_repairable_entity(target, force) then
    return { ok = false, reason = "not_repairable", name = target.name }
  end

  local ainv = c.get_main_inventory()
  local packs_before, dur_before = count_repair_tools(ainv)
  if packs_before <= 0 or dur_before <= 0 then
    local info = missing_repair_pack_info(c)
    return {
      ok = false,
      reason = "missing_repair_pack",
      recipe_locked = info.recipe_locked,
      required_tech = info.required_tech,
      prerequisites_met = info.prerequisites_met,
      missing_prerequisites = info.missing_prerequisites,
      in_crafting_queue = info.in_crafting_queue,
      crafting_queue_index = info.crafting_queue_index,
      hint = info.hint,
    }
  end

  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local ent_rad = 0.5
  pcall(function()
    local bb = target.bounding_box
    if bb then
      local ew = bb.right_bottom.x - bb.left_top.x
      local eh = bb.right_bottom.y - bb.left_top.y
      ent_rad = math.sqrt(ew * ew + eh * eh) * 0.5
    end
  end)
  local dist = math.sqrt((target.position.x - c.position.x)^2 + (target.position.y - c.position.y)^2)
  if dist > rd + ent_rad + 0.5 then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end

  local hp_before = target.health
  local need_hp = target.max_health - hp_before
  local drained = drain_repair_tools(ainv, need_hp)
  if drained <= 0 then
    return { ok = false, reason = "repair_drain_failed" }
  end
  local new_hp = math.min(target.max_health, hp_before + drained)
  target.health = new_hp
  local hp_repaired = MCP.round(new_hp - hp_before, 1)
  local partial = (new_hp < target.max_health - 0.01)
  local packs_after, dur_after = count_repair_tools(ainv)

  ensure_tick_pilot()
  local cn = MCP.cn_name(target.name)
  set_hud(rec, {
    state = "working",
    text = args.hud,
    auto_text = "维修 " .. cn,
    icon = "item/repair-pack",
    hold_secs = 2.0,
  })
  if args._stream_fx then
    MCP.fx_entity(s, force, target, "[AI] 维修: " .. cn, { r = 0.28, g = 0.96, b = 0.52, a = 0.96 }, 210)
  end

  return {
    ok = true,
    repaired = true,
    partial = partial or nil,
    entity = { name = target.name, unit_number = target.unit_number, position = MCP.P(target.position) },
    hp_before = MCP.round(hp_before, 1),
    hp_after = MCP.round(new_hp, 1),
    max_health = target.max_health,
    hp_repaired = hp_repaired,
    durability_used = MCP.round(drained, 1),
    repair_packs_remaining = packs_after,
    repair_durability_remaining = dur_after,
    agent_position = MCP.P(c.position),
    inventory = inv_snapshot(c),
  }
end

if action == "repair_batch" then
  local rec, c = require_agent()
  local s = c.surface
  local force = c.force
  local ainv = c.get_main_inventory()
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local list = args.targets
  if type(list) ~= "table" or #list == 0 then MCP.err("repair_batch requires targets array") end

  local packs_before, dur_before = count_repair_tools(ainv)
  if packs_before <= 0 or dur_before <= 0 then
    local info = missing_repair_pack_info(c)
    return {
      ok = false,
      reason = "missing_repair_pack",
      recipe_locked = info.recipe_locked,
      required_tech = info.required_tech,
      prerequisites_met = info.prerequisites_met,
      missing_prerequisites = info.missing_prerequisites,
      in_crafting_queue = info.in_crafting_queue,
      crafting_queue_index = info.crafting_queue_index,
      hint = info.hint,
      repaired_count = 0,
      total_hp_repaired = 0,
      durability_used = 0,
      out_of_repair_packs = true,
      repair_packs_remaining = 0,
      repair_durability_remaining = 0,
      results = MCP.arr({}),
      out_of_reach = MCP.arr({}),
      agent_position = MCP.P(c.position),
      inventory = inv_snapshot(c),
    }
  end

  local done_list, out_of_reach_list, missing_list, fx_targets = {}, {}, {}, {}
  local total_hp = 0
  local total_dur = 0
  local out_of_packs = false

  for _, spec in ipairs(list) do
    local target = find_repair_target(s, force, c.position, tonumber(spec.unit_number), spec.x, spec.y, spec.name)
    if not target or not target.valid then
      missing_list[#missing_list + 1] = { unit_number = spec.unit_number, x = spec.x, y = spec.y }
    elseif not is_repairable_entity(target, force) then
      -- Already full health or non-repairable; skip silently
    else
      local ent_rad = 0.5
      pcall(function()
        local bb = target.bounding_box
        if bb then
          local ew = bb.right_bottom.x - bb.left_top.x
          local eh = bb.right_bottom.y - bb.left_top.y
          ent_rad = math.sqrt(ew * ew + eh * eh) * 0.5
        end
      end)
      local dist = math.sqrt((target.position.x - c.position.x)^2 + (target.position.y - c.position.y)^2)
      if dist > rd + ent_rad + 0.5 then
        out_of_reach_list[#out_of_reach_list + 1] = {
          unit_number = target.unit_number,
          name = target.name,
          x = MCP.round(target.position.x, 2),
          y = MCP.round(target.position.y, 2),
          distance = MCP.round(dist, 2),
          spec = spec,
        }
      else
        local hp_before = target.health
        local need_hp = target.max_health - hp_before
        local drained = drain_repair_tools(ainv, need_hp)
        if drained <= 0 then
          out_of_packs = true
          break
        end
        local new_hp = math.min(target.max_health, hp_before + drained)
        target.health = new_hp
        local healed = new_hp - hp_before
        total_hp = total_hp + healed
        total_dur = total_dur + drained
        done_list[#done_list + 1] = {
          unit_number = target.unit_number,
          name = target.name,
          position = MCP.P(target.position),
          hp_before = MCP.round(hp_before, 1),
          hp_after = MCP.round(new_hp, 1),
          max_health = target.max_health,
          hp_repaired = MCP.round(healed, 1),
          partial = (new_hp < target.max_health - 0.01) or nil,
        }
        if args._stream_fx then fx_targets[#fx_targets + 1] = target end
        if new_hp < target.max_health - 0.01 then
          out_of_packs = true
          break
        end
      end
    end
  end

  if args._stream_fx and #fx_targets > 0 then
    local col = { r = 0.28, g = 0.96, b = 0.52, a = 0.94 }
    if #fx_targets == 1 then
      MCP.fx_entity(s, force, fx_targets[1], "[AI] 维修: " .. MCP.cn_name(fx_targets[1].name), col, 180)
    else
      local minx, miny, maxx, maxy = nil, nil, nil, nil
      for i = 1, #fx_targets do
        local t = fx_targets[i]
        if t and t.valid then
          if i <= 12 then MCP.fx_entity(s, force, t, "", col, 180) end
          local p = t.position
          if not minx or p.x < minx then minx = p.x end
          if not miny or p.y < miny then miny = p.y end
          if not maxx or p.x > maxx then maxx = p.x end
          if not maxy or p.y > maxy then maxy = p.y end
        end
      end
      if minx then
        MCP.fx_area(s, force, { { minx - 1.2, miny - 1.2 }, { maxx + 1.2, maxy + 1.2 } }, string.format("[AI] 批量维修 ×%d", #fx_targets), col, 240)
      end
    end
  end

  ensure_tick_pilot()
  if #done_list > 0 then
    set_hud(rec, {
      state = "working",
      text = args.hud,
      auto_text = string.format("维修 %d 台受损设施", #done_list),
      icon = "item/repair-pack",
      hold_secs = 2.0,
    })
  end
  local packs_after, dur_after = count_repair_tools(ainv)
  return {
    ok = not (out_of_packs and #done_list == 0),
    reason = (out_of_packs and #done_list == 0) and "missing_repair_pack" or nil,
    repaired_count = #done_list,
    total_hp_repaired = MCP.round(total_hp, 1),
    durability_used = MCP.round(total_dur, 1),
    out_of_repair_packs = out_of_packs or nil,
    repair_packs_remaining = packs_after,
    repair_durability_remaining = dur_after,
    results = MCP.arr(done_list),
    out_of_reach = MCP.arr(out_of_reach_list),
    not_found = (#missing_list > 0) and MCP.arr(missing_list) or nil,
    agent_position = MCP.P(c.position),
    inventory = inv_snapshot(c),
  }
end

MCP.err("unknown ai_agent action: " .. tostring(action))
