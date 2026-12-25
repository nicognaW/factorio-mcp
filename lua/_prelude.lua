-- factorio-mcp prelude: helper locals shared by every snippet.
-- Everything here is `local`, so nothing leaks into the game's global state
-- (important for multiplayer determinism / desync safety).
local MCP = {}

local EMPTY_ARRAY = "__MCP_EMPTY_ARRAY__"

-- Mark an empty Lua table so runtime.py restores it to JSON [] instead of {}.
function MCP.arr(t)
  if t == nil or next(t) == nil then return EMPTY_ARRAY end
  return t
end

local function round(n, p)
  if type(n) ~= "number" then return n end
  if n ~= n or n == math.huge or n == -math.huge then return tostring(n) end
  local r = tonumber(string.format("%." .. (p or 2) .. "f", n))
  if r == 0 then return 0 end
  return r
end
MCP.round = round

local function P(pos)
  if not pos then return nil end
  return { x = round(pos.x or pos[1], 2), y = round(pos.y or pos[2], 2) }
end
MCP.P = P

local function B(bb)
  if not bb then return nil end
  local lt, rb = bb.left_top or bb[1], bb.right_bottom or bb[2]
  return { left_top = P(lt), right_bottom = P(rb) }
end
MCP.B = B

-- reverse lookups for defines tables (e.g. entity_status number -> name)
local function rev(t)
  local r = {}
  for k, v in pairs(t or {}) do r[v] = k end
  return r
end
MCP.rev = rev

local _dir_names = rev(defines.direction)
function MCP.dir(d) if d == nil then return nil end return _dir_names[d] or d end

-- Convert arbitrary Lua values (incl. LuaObjects) to JSON-safe data.
local function S(v, depth, seen, max_entries)
  depth = depth or 6
  local tv = type(v)
  if tv == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return tostring(v) end
    if v == 0 then return 0 end
    return v
  elseif tv == "string" or tv == "boolean" or tv == "nil" then return v
  elseif tv == "function" then return "<function>"
  elseif tv == "userdata" then
    local ok, on = pcall(function() return v.object_name end)
    local r = { object_name = ok and on or "userdata" }
    pcall(function() r.valid = v.valid end)
    if r.valid ~= false then
      pcall(function() r.name = v.name end)
      pcall(function() r.type = v.type end)
      pcall(function() r.unit_number = v.unit_number end)
      pcall(function() if v.position then r.position = P(v.position) end end)
      pcall(function() if on == "LuaSurface" or on == "LuaForce" or on == "LuaPlayer" then r.index = v.index end end)
    end
    return r
  elseif tv == "table" then
    seen = seen or {}
    if seen[v] then return "<cycle>" end
    if depth <= 0 then return "<table>" end
    seen[v] = true
    local n, maxk, is_array = 0, 0, true
    for k, _ in pairs(v) do
      n = n + 1
      if type(k) ~= "number" or k < 1 or k % 1 ~= 0 then is_array = false
      elseif k > maxk then maxk = k end
    end
    local r = {}
    if n == 0 then seen[v] = nil return {} end
    local cap = max_entries or 20000
    if is_array and maxk <= n * 2 then
      local lim = math.min(maxk, cap)
      for i = 1, lim do
        local x = S(v[i], depth - 1, seen, max_entries)
        if x == nil then x = "<nil>" end
        r[i] = x
      end
      if maxk > lim then r[lim + 1] = string.format("<... %d more items>", maxk - lim) end
    else
      local written = 0
      for k, x in pairs(v) do
        written = written + 1
        if written > cap then
          r["__truncated__"] = string.format("%d more keys omitted", n - cap)
          break
        end
        r[tostring(k)] = S(x, depth - 1, seen, max_entries)
      end
    end
    seen[v] = nil
    return r
  end
  return tostring(v)
end
MCP.S = S

local function err(msg) error({ mcp_error = msg }, 0) end
MCP.err = err

function MCP.surface(args)
  local s = args.surface
  if s ~= nil then
    local surf = game.get_surface(s)
    if not surf and tonumber(s) then surf = game.get_surface(tonumber(s)) end
    if not surf then
      -- allow space platform names and planet names
      for _, cand in pairs(game.surfaces) do
        pcall(function()
          if (cand.platform and cand.platform.name == s) or (cand.planet and cand.planet.name == s) then surf = cand end
        end)
        if surf then break end
      end
    end
    if not surf then
      local names = {}
      for _, cand in pairs(game.surfaces) do names[#names + 1] = cand.name end
      err("unknown surface: " .. tostring(s) .. " (surfaces: " .. table.concat(names, ", ") .. ")")
    end
    return surf
  end
  local pl = MCP.player(args, true)
  if pl and pl.surface then return pl.surface end
  local first = game.get_surface("nauvis")
  if first then return first end
  local _, any_surf = next(game.surfaces)
  if not any_surf then err("no surfaces in the game") end
  return any_surf
end

function MCP.player(args, optional)
  local p = args.player
  if p ~= nil then
    local pl = game.get_player(p)
    if not pl and tonumber(p) then pl = game.get_player(tonumber(p)) end
    if not pl and not optional then err("unknown player: " .. tostring(p)) end
    return pl
  end
  for _, pl in pairs(game.connected_players) do return pl end
  for _, pl in pairs(game.players) do return pl end
  if not optional then err("no player in the game") end
  return nil
end

function MCP.force(args)
  if args._fair_play then
    local pl = MCP.player(args, true)
    if pl then return pl.force end
    local pf = game.forces["player"]
    if pf then return pf end
    local _, any_f = next(game.forces)
    if not any_f then err("no forces in the game") end
    return any_f
  end
  local f = args.force
  if f == nil then
    local pl = MCP.player(args, true)
    if pl then return pl.force end
    local pf = game.forces["player"]
    if pf then return pf end
    local _, any_f = next(game.forces)
    if not any_f then err("no forces in the game") end
    return any_f
  end
  local force = game.forces[f]
  if not force then err("unknown force: " .. tostring(f)) end
  return force
end

-- area from {area={{x1,y1},{x2,y2}}} | {left_top=..., right_bottom=...} | {position=, radius=}
function MCP.area(args, default_radius)
  local a = args.area
  if a then
    local lt = a.left_top or a[1]
    local rb = a.right_bottom or a[2]
    local x1, y1 = lt.x or lt[1], lt.y or lt[2]
    local x2, y2 = rb.x or rb[1], rb.y or rb[2]
    if x1 == nil or y1 == nil or x2 == nil or y2 == nil then err("invalid area coordinates") end
    if x1 > x2 then x1, x2 = x2, x1 end
    if y1 > y2 then y1, y2 = y2, y1 end
    return { { x1, y1 }, { x2, y2 } }
  end
  local c = args.position
  if not c and args.x ~= nil and args.y ~= nil then c = { x = args.x, y = args.y } end
  if not c then
    local pl = MCP.player(args, true)
    if pl and pl.surface then
      if args.surface == nil or pl.surface.index == MCP.surface(args).index then
        c = pl.position
      end
    end
  end
  if not c then c = { x = 0, y = 0 } end
  local r = args.radius or default_radius
  if not r then return nil end
  local cx, cy = c.x or c[1], c.y or c[2]
  if cx == nil or cy == nil then err("position must contain numeric x and y") end
  return { { cx - r, cy - r }, { cx + r, cy + r } }
end

function MCP.contents(inv)
  if not inv then return nil end
  local out = {}
  local ok = pcall(function()
    for _, it in pairs(inv.get_contents()) do
      local key = it.name
      if it.quality and it.quality ~= "normal" then key = key .. "@" .. it.quality end
      out[key] = (out[key] or 0) + it.count
    end
  end)
  if not ok then return nil end
  return out
end

-- uploaded payloads (for blueprint strings larger than one RCON packet)
function MCP.take_upload(key)
  local st = storage.__factorio_mcp_upload
  if not st or not st[key] then err("upload not found: " .. tostring(key)) end
  local s = table.concat(st[key])
  st[key] = nil
  if next(st) == nil then storage.__factorio_mcp_upload = nil end
  return s
end

function MCP.status_name(entity)
  local ok, st = pcall(function() return entity.status end)
  if not ok or st == nil then return nil end
  MCP._status = MCP._status or rev(defines.entity_status)
  return MCP._status[st] or st
end

-- Fast per-call memoized fog-of-war / charting checks for fair-play mode.
local _chart_cache = {}
local _vis_cache = {}
local _mobile_types = {
  unit = true, ["spider-unit"] = true, ["segmented-unit"] = true,
  character = true, car = true, ["spider-vehicle"] = true,
  locomotive = true, ["cargo-wagon"] = true, ["fluid-wagon"] = true, ["artillery-wagon"] = true,
}

local function _in_agent_sight(surface, force, x, y, rad)
  local agents = storage and storage.__factorio_mcp_agents
  if not agents then return false end
  local r2 = rad * rad
  for _, rec in pairs(agents) do
    local c = rec and rec.entity
    if c and c.valid and c.surface.index == surface.index and c.force == force then
      local dx, dy = x - c.position.x, y - c.position.y
      if dx * dx + dy * dy <= r2 then return true end
    end
  end
  return false
end

function MCP.is_charted(surface, force, x, y)
  local cx, cy = math.floor(x / 32), math.floor(y / 32)
  local key = (surface.index * 1000003 + cx) * 1000003 + cy
  local v = _chart_cache[key]
  if v == nil then
    v = force.is_chunk_charted(surface, { cx, cy }) and true or false
    _chart_cache[key] = v
  end
  if v then return true end
  return _in_agent_sight(surface, force, x, y, 48)
end

function MCP.is_visible(surface, force, x, y)
  local cx, cy = math.floor(x / 32), math.floor(y / 32)
  local key = (surface.index * 1000003 + cx) * 1000003 + cy
  local v = _vis_cache[key]
  if v == nil then
    v = force.is_chunk_visible(surface, { cx, cy }) and true or false
    _vis_cache[key] = v
  end
  if v then return true end
  return _in_agent_sight(surface, force, x, y, 48)
end

function MCP.can_see(surface, force, e)
  if e.force and e.force == force then return true end
  local pos = e.position
  if not e.force or e.force.name == "neutral" then
    return MCP.is_charted(surface, force, pos.x, pos.y)
  end
  if _mobile_types[e.type] then
    return MCP.is_visible(surface, force, pos.x, pos.y)
  end
  return MCP.is_charted(surface, force, pos.x, pos.y)
end

-- Pure-cosmetic in-game livestream visual FX (LuaRendering overlays with auto-fade TTL).
-- Strictly visual: zero gameplay impact, zero items, zero world modification.
-- Uses high-contrast hollow tactical frames + dark backing stroke (NEVER filled tint rects).
local function _premul(c0, dr, dg, db, da)
  local a = (c0 and c0.a) or da or 0.95
  return {
    r = ((c0 and c0.r) or dr) * a,
    g = ((c0 and c0.g) or dg) * a,
    b = ((c0 and c0.b) or db) * a,
    a = a,
  }
end

local function _fx_destroy_list(objs)
  if not objs then return end
  for i = 1, #objs do
    local o = objs[i]
    if o then pcall(function() if o.valid then o.destroy() end end) end
  end
end

local function _fx_label(surface, forces, players, target, label, col, scale, life, align, valign, out_objs)
  if not label or label == "" then return end
  local shadow = { r = 0, g = 0, b = 0, a = 0.85 }
  local s_target
  if type(target) == "table" and target.entity then
    local off = target.offset or { 0, 0 }
    s_target = { entity = target.entity, offset = { off[1] + 0.08, off[2] + 0.08 } }
  else
    s_target = { target[1] + 0.08, target[2] + 0.08 }
  end
  local o1 = rendering.draw_text({
    text = label,
    surface = surface,
    target = s_target,
    color = shadow,
    scale = scale,
    alignment = align or "center",
    vertical_alignment = valign or "center",
    forces = forces,
    players = players,
    time_to_live = life,
  })
  local o2 = rendering.draw_text({
    text = label,
    surface = surface,
    target = target,
    color = col,
    scale = scale,
    alignment = align or "center",
    vertical_alignment = valign or "center",
    forces = forces,
    players = players,
    time_to_live = life,
  })
  if out_objs then
    out_objs[#out_objs + 1] = o1
    out_objs[#out_objs + 1] = o2
  end
end

local _CN_NAMES = {
  -- Resources & zones
  ["iron-ore"] = "铁矿", ["copper-ore"] = "铜矿", ["coal"] = "煤矿", ["stone"] = "石矿",
  ["uranium-ore"] = "铀矿", ["crude-oil"] = "原油", ["water"] = "水", ["steam"] = "蒸汽",
  ["wood"] = "木材", ["copper"] = "铜矿", ["iron"] = "铁矿",
  -- Plates & intermediates
  ["iron-plate"] = "铁板", ["copper-plate"] = "铜板", ["steel-plate"] = "钢板", ["stone-brick"] = "石砖",
  ["iron-gear-wheel"] = "铁齿轮", ["copper-cable"] = "铜线", ["electronic-circuit"] = "绿电路",
  ["advanced-circuit"] = "红电路", ["processing-unit"] = "蓝电路", ["engine-unit"] = "内燃机",
  ["pipe"] = "管道", ["pipe-to-ground"] = "地下管道", ["plastic-bar"] = "塑料", ["sulfur"] = "硫磺",
  -- Logistics
  ["transport-belt"] = "传送带", ["fast-transport-belt"] = "高速传送带", ["express-transport-belt"] = "极速传送带",
  ["underground-belt"] = "地下传送带", ["fast-underground-belt"] = "高速地下带", ["express-underground-belt"] = "极速地下带",
  ["splitter"] = "分流器", ["fast-splitter"] = "高速分流器", ["express-splitter"] = "极速分流器",
  ["burner-inserter"] = "热能机械臂", ["inserter"] = "电力机械臂", ["long-handed-inserter"] = "加长机械臂",
  ["fast-inserter"] = "高速机械臂", ["bulk-inserter"] = "集装机械臂",
  ["wooden-chest"] = "木箱", ["iron-chest"] = "铁箱", ["steel-chest"] = "钢箱",
  ["passive-provider-chest"] = "被动供应箱", ["active-provider-chest"] = "主动供应箱",
  ["storage-chest"] = "储物箱", ["requester-chest"] = "按需箱", ["buffer-chest"] = "缓冲箱",
  ["roboport"] = "机器人指令平台", ["construction-robot"] = "建造机器人", ["logistic-robot"] = "物流机器人",
  ["constant-combinator"] = "常量运算器", ["arithmetic-combinator"] = "算术运算器",
  ["decider-combinator"] = "判断运算器", ["selector-combinator"] = "选择运算器",
  ["small-electric-pole"] = "小型电线杆", ["medium-electric-pole"] = "中型电线杆",
  ["big-electric-pole"] = "大型电线杆", ["substation"] = "广域配电站",
  ["dead-grey-trunk"] = "枯木", ["dead-dry-hairy-tree"] = "枯树", ["dead-tree-desert"] = "枯树",
  ["dry-tree"] = "枯树", ["dry-hairy-tree"] = "枯树",
  ["battery-equipment"] = "电池组模块", ["battery-mk2-equipment"] = "电池组模块 MK2",
  ["worker-robots-speed-1"] = "作业机器人速度 1", ["worker-robots-speed-2"] = "作业机器人速度 2",
  ["worker-robots-speed-3"] = "作业机器人速度 3", ["worker-robots-speed-4"] = "作业机器人速度 4",
  -- Production & power
  ["stone-furnace"] = "石炉", ["steel-furnace"] = "钢炉", ["electric-furnace"] = "电炉",
  ["burner-mining-drill"] = "热能采矿机", ["electric-mining-drill"] = "电力采矿机",
  ["assembling-machine-1"] = "组装机1型", ["assembling-machine-2"] = "组装机2型", ["assembling-machine-3"] = "组装机3型",
  ["offshore-pump"] = "海岸水泵", ["boiler"] = "锅炉", ["steam-engine"] = "蒸汽机",
  ["solar-panel"] = "太阳能板", ["accumulator"] = "蓄电器", ["lab"] = "研究中心",
  ["oil-refinery"] = "炼油厂", ["chemical-plant"] = "化工厂", ["pumpjack"] = "抽油机", ["storage-tank"] = "储液罐",
  -- Military & science
  ["gun-turret"] = "机枪炮塔", ["laser-turret"] = "激光炮塔", ["stone-wall"] = "石墙", ["gate"] = "闸门",
  ["radar"] = "雷达", ["firearm-magazine"] = "常规弹匣", ["piercing-rounds-magazine"] = "穿甲弹匣",
  ["repair-pack"] = "维修包", ["concrete"] = "混凝土", ["refined-concrete"] = "钢筋混凝土",
  ["automation-science-pack"] = "红瓶", ["logistic-science-pack"] = "绿瓶",
  ["military-science-pack"] = "灰瓶", ["chemical-science-pack"] = "蓝瓶",
  ["production-science-pack"] = "紫瓶", ["utility-science-pack"] = "黄瓶", ["space-science-pack"] = "白瓶",
  -- Common technologies
  ["automation"] = "自动化", ["automation-2"] = "自动化2", ["automation-3"] = "自动化3",
  ["logistics"] = "物流学", ["logistics-2"] = "物流学2", ["logistics-3"] = "物流学3",
  ["steel-processing"] = "炼钢技术", ["military"] = "军工学", ["military-2"] = "军工学2",
  ["gun-turret-tech"] = "机枪炮塔", ["fast-inserter-tech"] = "高速机械臂",
  ["advanced-material-processing"] = "高等冶炼处理", ["advanced-material-processing-2"] = "高等冶炼处理2",
  ["engine"] = "内燃机", ["fluid-handling"] = "流体处理",
  ["oil-gathering"] = "原油采集", ["oil-processing"] = "原油处理", ["advanced-oil-processing"] = "高级原油处理",
  ["plastics"] = "塑料", ["sulfur-processing"] = "硫磺处理", ["flammables"] = "易燃物",
  ["electronics"] = "电子学", ["advanced-circuit"] = "高级电路", ["processing-unit"] = "处理器",
  ["steam-power"] = "蒸汽发电", ["solar-energy"] = "太阳能", ["electric-energy-accumulators"] = "蓄电技术",
  ["electric-energy-distribution-1"] = "输电技术1", ["electric-energy-distribution-2"] = "输电技术2",
  ["railway"] = "铁路", ["automated-rail-transportation"] = "自动化铁路运输",
  ["robotics"] = "机器人技术", ["construction-robotics"] = "建设机器人", ["logistic-robotics"] = "物流机器人",
  ["rocketry"] = "火箭技术", ["rocket-silo"] = "火箭发射井",
}

function MCP.dir_vec(d)
  if d == defines.direction.north or d == 0 then return { x = 0, y = -1 }
  elseif d == defines.direction.east or d == 4 then return { x = 1, y = 0 }
  elseif d == defines.direction.south or d == 8 then return { x = 0, y = 1 }
  elseif d == defines.direction.west or d == 12 then return { x = -1, y = 0 }
  end
  return nil
end

function MCP.cn_name(raw)
  if type(raw) ~= "string" or raw == "" then return tostring(raw or "") end
  local hit = _CN_NAMES[raw]
  if hit then return hit end
  local low = string.lower(raw)
  if _CN_NAMES[low] then return _CN_NAMES[low] end
  if low:find("^tree%-") or low == "tree" or low:find("^dead%-") or low:find("^dry%-") then return "树木" end
  if low:find("rock") then return low:find("huge") and "巨石" or "岩石" end
  if low:find("^cliff") then return "悬崖" end
  return raw
end

function MCP.localize_cn(text)
  if type(text) ~= "string" or text == "" then return "" end
  local out = text:gsub("([%a][%w_%-]*)", function(tok)
    local low = string.lower(tok)
    if _CN_NAMES[low] then return _CN_NAMES[low] end
    if low:find("^tree%-") then return "树木" end
    if low == "big-rock" or low == "huge-rock" or low == "big-sand-rock" then
      return low:find("huge") and "巨石" or "岩石"
    end
    return tok
  end)
  return out
end

function MCP.fx_area(surface, force, area, label, color, ttl)
  if not area or not surface or not rendering then return end
  pcall(function()
    local lt = area.left_top or area[1]
    local rb = area.right_bottom or area[2]
    local x1, y1 = lt.x or lt[1], lt.y or lt[2]
    local x2, y2 = rb.x or rb[1], rb.y or rb[2]
    local w, h = math.abs(x2 - x1), math.abs(y2 - y1)
    local col = _premul(color, 1.0, 0.72, 0.18, 0.92)
    local shadow = { r = 0, g = 0, b = 0, a = 0.70 }
    local life = ttl or 240 -- 4 seconds default so scan boxes never linger across frames
    local arm = math.max(1.0, math.min(5.0, math.min(w, h) * 0.22))
    local forces = force and { force } or nil
    local objs = {}

    if storage and label and label ~= "" then
      local slot = label:gsub(" ×%d+$", ""):gsub(" %(%d+%)$", "")
      storage.__factorio_mcp_fx_areas = storage.__factorio_mcp_fx_areas or {}
      _fx_destroy_list(storage.__factorio_mcp_fx_areas[slot])
      storage.__factorio_mcp_fx_areas[slot] = objs
    end

    local is_compact = (w <= 32 and h <= 32)
    -- Subtle ground-layer tint ONLY on compact localized boxes (<= 32x32 tiles)
    -- so scan frames sit underneath machines & HUD text and never slice through labels.
    if is_compact then
      local fa = 0.08
      local tint = {
        r = ((color and color.r) or 1.0) * fa,
        g = ((color and color.g) or 0.72) * fa,
        b = ((color and color.b) or 0.18) * fa,
        a = fa,
      }
      objs[#objs + 1] = rendering.draw_rectangle({
        color = tint,
        filled = true,
        draw_on_ground = true,
        left_top = { x1, y1 },
        right_bottom = { x2, y2 },
        surface = surface,
        forces = forces,
        time_to_live = life,
      })
      objs[#objs + 1] = rendering.draw_rectangle({
        color = shadow,
        width = 4.5,
        filled = false,
        draw_on_ground = true,
        left_top = { x1, y1 },
        right_bottom = { x2, y2 },
        surface = surface,
        forces = forces,
        time_to_live = life,
      })
      objs[#objs + 1] = rendering.draw_rectangle({
        color = col,
        width = 2.4,
        filled = false,
        draw_on_ground = true,
        left_top = { x1, y1 },
        right_bottom = { x2, y2 },
        surface = surface,
        forces = forces,
        time_to_live = life,
      })
    end

    -- Reinforced tactical corner brackets on ground layer (large boxes show corners only!)
    local function corner(ax, ay, bx, by)
      objs[#objs + 1] = rendering.draw_line({
        color = shadow, width = 6.5, draw_on_ground = true, from = { ax, ay }, to = { bx, by },
        surface = surface, forces = forces, time_to_live = life,
      })
      objs[#objs + 1] = rendering.draw_line({
        color = col, width = 3.8, draw_on_ground = true, from = { ax, ay }, to = { bx, by },
        surface = surface, forces = forces, time_to_live = life,
      })
    end
    corner(x1, y1, x1 + arm, y1)
    corner(x1, y1, x1, y1 + arm)
    corner(x2, y1, x2 - arm, y1)
    corner(x2, y1, x2, y1 + arm)
    corner(x1, y2, x1 + arm, y2)
    corner(x1, y2, x1, y2 - arm)
    corner(x2, y2, x2 - arm, y2)
    corner(x2, y2, x2, y2 - arm)

    if is_compact then
      _fx_label(surface, forces, nil, { (x1 + x2) * 0.5, y1 - 0.9 }, label, col, 1.35, life, "center", "bottom", objs)
    end
  end)
end

function MCP.fx_entity(surface, force, e, label, color, ttl, avoid_pts, group_key)
  if not e or not e.valid or not surface or not rendering then return end
  pcall(function()
    local col = _premul(color, 1.0, 0.72, 0.18, 0.96)
    local shadow = { r = 0, g = 0, b = 0, a = 0.82 }
    local life = ttl or 720 -- 12 seconds at 60 UPS
    local forces = force and { force } or nil
    local bb = e.bounding_box
    local rad = 1.3
    if bb then
      local w = (bb.right_bottom.x - bb.left_top.x)
      local h = (bb.right_bottom.y - bb.left_top.y)
      rad = math.max(0.95, math.max(w, h) * 0.68)
    end
    local objs = {}
    local unum = e.unit_number
    if storage and unum then
      local tbl = storage.__factorio_mcp_fx_entities
      if not tbl then
        tbl = {}
        storage.__factorio_mcp_fx_entities = tbl
      end
      _fx_destroy_list(tbl[unum])
      tbl[unum] = objs
      -- Periodic lightweight pruning of expired entity FX slots
      local nkeys = 0
      for _ in pairs(tbl) do nkeys = nkeys + 1 end
      if nkeys > 64 then
        for k, list in pairs(tbl) do
          if k ~= unum then
            local alive = false
            for i = 1, #(list or {}) do
              local o = list[i]
              if o and pcall(function() return o.valid end) and o.valid then alive = true break end
            end
            if not alive then tbl[k] = nil end
          end
        end
      end
    end

    -- High-contrast hollow reticle ring (dark halo + bright ring)
    objs[#objs + 1] = rendering.draw_circle({
      color = shadow,
      radius = rad,
      width = 5.5,
      filled = false,
      target = e,
      surface = surface,
      forces = forces,
      time_to_live = life,
    })
    objs[#objs + 1] = rendering.draw_circle({
      color = col,
      radius = rad,
      width = 3.0,
      filled = false,
      target = e,
      surface = surface,
      forces = forces,
      time_to_live = life,
    })
    -- 4 crisp outer crosshair ticks
    local tick_in, tick_out = rad + 0.12, rad + 0.45
    local dirs = { { 0, -1 }, { 0, 1 }, { -1, 0 }, { 1, 0 } }
    for i = 1, 4 do
      local dx, dy = dirs[i][1], dirs[i][2]
      objs[#objs + 1] = rendering.draw_line({
        color = shadow, width = 5.0,
        from = { entity = e, offset = { dx * tick_in, dy * tick_in } },
        to = { entity = e, offset = { dx * tick_out, dy * tick_out } },
        surface = surface, forces = forces, time_to_live = life,
      })
      objs[#objs + 1] = rendering.draw_line({
        color = col, width = 2.6,
        from = { entity = e, offset = { dx * tick_in, dy * tick_in } },
        to = { entity = e, offset = { dx * tick_out, dy * tick_out } },
        surface = surface, forces = forces, time_to_live = life,
      })
    end

    if label and label ~= "" then
      -- Avoid overlapping the AI Engineer's overhead nametag/micro-HUD or nearby placed labels
      local label_off_y = -(rad + 0.65)
      local label_valign = "bottom"
      local epos = e.position
      local top_label_y = epos.y + label_off_y
      local flip_bottom = false
      local agents = storage and storage.__factorio_mcp_agents
      if agents then
        for _, rec in pairs(agents) do
          local c = rec and rec.entity
          if c and c.valid and c.surface.index == surface.index then
            local cp = c.position
            if math.abs(epos.x - cp.x) < 5.2 and top_label_y >= (cp.y - 6.8) and top_label_y <= (cp.y - 1.1) then
              flip_bottom = true
              break
            end
          end
        end
      end
      if not flip_bottom and avoid_pts then
        for i = 1, #avoid_pts do
          local ap = avoid_pts[i]
          if math.abs(epos.x - ap[1]) < 5.0 and math.abs(top_label_y - ap[2]) < 1.25 then
            flip_bottom = true
            break
          end
        end
      end
      if flip_bottom then
        label_off_y = rad + 0.45
        label_valign = "top"
      end
      if avoid_pts then
        avoid_pts[#avoid_pts + 1] = { epos.x, epos.y + label_off_y }
      end
      _fx_label(surface, forces, nil, { entity = e, offset = { 0, label_off_y } }, label, col, 1.05, life, "center", label_valign, objs)
    end
    if storage and group_key then
      storage.__factorio_mcp_fx_groups = storage.__factorio_mcp_fx_groups or {}
      local g = storage.__factorio_mcp_fx_groups[group_key]
      if not g then g = {}; storage.__factorio_mcp_fx_groups[group_key] = g end
      for i = 1, #objs do g[#g + 1] = objs[i] end
    end
  end)
end

function MCP.fx_point_label(surface, force, group_key, pos, label, color, ttl, avoid_pts)
  if not pos or not label or label == "" or not rendering then return end
  pcall(function()
    local col = _premul(color, 1.0, 0.72, 0.18, 0.96)
    local life = ttl or 420
    local forces = force and { force } or nil
    local lx, ly = pos[1] or pos.x, pos[2] or pos.y
    local valign = "bottom"
    -- Avoid AI Engineer overhead nametag/micro-HUD
    local agents = storage and storage.__factorio_mcp_agents
    if agents then
      for _, rec in pairs(agents) do
        local c = rec and rec.entity
        if c and c.valid and c.surface.index == surface.index then
          local cp = c.position
          if math.abs(lx - cp.x) < 5.4 and ly >= (cp.y - 6.8) and ly <= (cp.y - 1.1) then
            ly = cp.y + 1.55
            valign = "top"
            break
          end
        end
      end
    end
    -- Nudge vertically if colliding with another recently placed label in this batch
    if avoid_pts then
      for _ = 1, 3 do
        local hit = false
        for i = 1, #avoid_pts do
          local ap = avoid_pts[i]
          if math.abs(lx - ap[1]) < 5.5 and math.abs(ly - ap[2]) < 1.35 then
            ly = ly - 1.45
            hit = true
            break
          end
        end
        if not hit then break end
      end
      avoid_pts[#avoid_pts + 1] = { lx, ly }
    end
    local objs = {}
    _fx_label(surface, forces, nil, { lx, ly }, label, col, 1.12, life, "center", valign, objs)
    if storage and group_key then
      storage.__factorio_mcp_fx_groups = storage.__factorio_mcp_fx_groups or {}
      local g = storage.__factorio_mcp_fx_groups[group_key]
      if not g then g = {}; storage.__factorio_mcp_fx_groups[group_key] = g end
      for i = 1, #objs do g[#g + 1] = objs[i] end
    end
  end)
end

function MCP.fx_clear_group(group_key)
  if not storage or not group_key then return end
  pcall(function()
    local gs = storage.__factorio_mcp_fx_groups
    if gs and gs[group_key] then
      _fx_destroy_list(gs[group_key])
      gs[group_key] = nil
    end
  end)
end

function MCP.fx_banner(force, label, color, ttl)
  if not label or label == "" or not rendering then return end
  pcall(function()
    local col = _premul(color, 1.0, 0.78, 0.24, 0.96)
    local life = ttl or 240 -- 4 seconds at 60 UPS
    local store = storage and (storage.__factorio_mcp_fx_banners or {}) or nil
    if storage then storage.__factorio_mcp_fx_banners = store end
    for _, pl in pairs(game.connected_players) do
      if not force or pl.force == force then
        if store then _fx_destroy_list(store[pl.index]) end
        local objs = {}
        -- Place high above the central work area & AI Engineer nametag (-2.85..-3.55) so it avoids
        -- covering nearby machines, anchored to pl.character or /follow-ai's pl.centered_on.
        local banner_y = -9.2
        local banner_scale = 1.06
        local anchor_ent = pl.character
        if not anchor_ent then
          pcall(function()
            if pl.centered_on and pl.centered_on.valid then anchor_ent = pl.centered_on end
          end)
        end
        local target = anchor_ent
          and { entity = anchor_ent, offset = { 0, banner_y } }
          or { pl.position.x, pl.position.y + banner_y }
        -- High-contrast 4-way dark outline halo behind banner text so it stays legible over any factory tile
        local halo = { r = 0, g = 0, b = 0, a = 0.86 }
        local offs = { { -0.07, -0.06 }, { 0.07, -0.06 }, { -0.07, 0.07 }, { 0.07, 0.07 } }
        for i = 1, #offs do
          local dx, dy = offs[i][1], offs[i][2]
          local ht = anchor_ent
            and { entity = anchor_ent, offset = { dx, banner_y + dy } }
            or { pl.position.x + dx, pl.position.y + banner_y + dy }
          objs[#objs + 1] = rendering.draw_text({
            text = label,
            surface = pl.surface,
            target = ht,
            color = halo,
            scale = banner_scale,
            alignment = "center",
            vertical_alignment = "bottom",
            players = { pl },
            time_to_live = life,
          })
        end
        objs[#objs + 1] = rendering.draw_text({
          text = label,
          surface = pl.surface,
          target = target,
          color = col,
          scale = banner_scale,
          alignment = "center",
          vertical_alignment = "bottom",
          players = { pl },
          time_to_live = life,
        })
        if store then store[pl.index] = objs end
      end
    end
  end)
end

-- Factorio 2.1 + 2.0 compatible fluid reader & optional pipe-connection diagnosis for stalled machines.
function MCP.read_fluids(surface, force, e, diagnose)
  local fluids = nil
  local diag = nil
  pcall(function()
    local n21 = nil
    local ok_n, cnt = pcall(function() return e.fluids_count end)
    if ok_n and type(cnt) == "number" then n21 = cnt end
    if n21 ~= nil then
      if n21 > 0 then
        local fl = {}
        for i = 1, n21 do
          local f = e.get_fluid(i)
          if f and f.name then
            fl[f.name] = round((fl[f.name] or 0) + (f.amount or 0), 1)
          end
        end
        fluids = fl
      end
    else
      -- Factorio 2.0 fallback
      local fb = e.fluidbox
      if fb and #fb > 0 then
        local fl = {}
        for i = 1, #fb do
          local f = fb[i]
          if f and f.name then
            fl[f.name] = round((fl[f.name] or 0) + (f.amount or 0), 1)
          end
        end
        fluids = fl
      end
    end

    if diagnose and n21 and n21 > 0 and surface and force then
      local missing = {}
      local missing_seen = {}
      local input_segs = {}
      local proto_fbs = nil
      pcall(function() proto_fbs = e.prototype.fluidbox_prototypes end)
      for i = 1, n21 do
        local f = e.get_fluid(i)
        local amt = (f and f.amount) or 0
        local prod_type, flt_name = nil, nil
        if proto_fbs and proto_fbs[i] then
          pcall(function()
            prod_type = proto_fbs[i].production_type
            if proto_fbs[i].filter then flt_name = proto_fbs[i].filter.name end
          end)
        end
        if not flt_name then
          pcall(function()
            local gf = e.get_fluid_filter(i)
            if type(gf) == "string" then flt_name = gf
            elseif type(gf) == "table" and gf.name then flt_name = gf.name end
          end)
        end
        local is_input = (prod_type == nil or prod_type == "input" or prod_type == "input-output" or prod_type == "none")
        if is_input then
          if amt <= 0.1 and flt_name and not missing_seen[flt_name] then
            missing_seen[flt_name] = true
            missing[#missing + 1] = flt_name
          end
          local ok_s, sid = pcall(function() return e.get_fluid_segment_id(i) end)
          if ok_s and sid then input_segs[sid] = true end
        end
      end

      -- Check recipe fluid ingredients if prototype filters didn't name them (e.g. assembling-machine / chemical-plant)
      if #missing == 0 then
        pcall(function()
          local r = e.get_recipe()
          if r and r.ingredients then
            for _, ing in pairs(r.ingredients) do
              if ing.type == "fluid" and ((fluids and fluids[ing.name]) or 0) <= 0.1 and not missing_seen[ing.name] then
                missing_seen[ing.name] = true
                missing[#missing + 1] = ing.name
              end
            end
          end
        end)
      end

      local dir_vecs = { [0] = { 0, -1 }, [4] = { 1, 0 }, [8] = { 0, 1 }, [12] = { -1, 0 } }
      local function _normal_pipe_ports(ent, only_input)
        local ports = {}
        pcall(function()
          local ep = ent.position
          local ed = math.floor((ent.direction or 0) / 4) * 4 % 16
          local didx = math.floor(ed / 4) + 1
          local mir = false
          pcall(function() mir = ent.mirroring == true end)
          local fb_protos = ent.prototype.fluidbox_prototypes
          if not fb_protos then return end
          for fb_idx, fbp in ipairs(fb_protos) do
            local pt = fbp.production_type
            local want = (not only_input) or (pt == nil or pt == "input" or pt == "input-output" or pt == "none")
            if want and fbp.pipe_connections then
              for _, pc in ipairs(fbp.pipe_connections) do
                if pc.connection_type == nil or pc.connection_type == "normal" then
                  local rel = nil
                  if pc.positions and pc.positions[didx] then
                    rel = pc.positions[didx]
                  elseif pc.position then
                    local px, py = pc.position.x or 0, pc.position.y or 0
                    if ed == 0 then rel = { x = px, y = py }
                    elseif ed == 4 then rel = { x = -py, y = px }
                    elseif ed == 8 then rel = { x = -px, y = -py }
                    else rel = { x = py, y = -px } end
                  end
                  if rel then
                    local rx, ry = rel.x or 0, rel.y or 0
                    local out_dir = ((pc.direction or 0) + ed) % 16
                    if mir then
                      if ed == 0 or ed == 8 then
                        rx = -rx
                        if out_dir == 4 then out_dir = 12 elseif out_dir == 12 then out_dir = 4 end
                      else
                        ry = -ry
                        if out_dir == 0 then out_dir = 8 elseif out_dir == 8 then out_dir = 0 end
                      end
                    end
                    local dv = dir_vecs[out_dir]
                    if dv then
                      ports[#ports + 1] = {
                        fb_idx = fb_idx,
                        px = ep.x + rx,
                        py = ep.y + ry,
                        tx = ep.x + rx + dv[1],
                        ty = ep.y + ry + dv[2],
                        out_dir = out_dir,
                      }
                    end
                  end
                end
              end
            end
          end
        end)
        return ports
      end
      MCP.normal_pipe_ports = MCP.normal_pipe_ports or _normal_pipe_ports

      local required_fluid_inputs = 0
      pcall(function()
        local r = e.get_recipe()
        if r and r.ingredients then
          for _, ing in pairs(r.ingredients) do
            if ing.type == "fluid" then required_fluid_inputs = required_fluid_inputs + 1 end
          end
        end
      end)

      local connected = {}
      local connected_seen = {}
      local connected_input_fbs = {}
      local blocked_ports = {}
      local blocked_seen = {}
      local upstream_stalled = nil
      local function _record_neighbor(nb, fb_idx)
        if fb_idx then connected_input_fbs[fb_idx] = true end
        local key = nb.unit_number or (nb.name .. ":" .. tostring(nb.position.x) .. "," .. tostring(nb.position.y))
        if not connected_seen[key] then
          connected_seen[key] = true
          if #connected < 4 then
            connected[#connected + 1] = nb.name
          end
          if not upstream_stalled and (nb.type == "boiler" or nb.type == "offshore-pump" or nb.type == "pump" or nb.type == "assembling-machine" or nb.type == "mining-drill") then
            local nst = MCP.status_name(nb)
            if nst and nst ~= "working" and nst ~= "normal" then
              upstream_stalled = nb.name .. ":" .. tostring(nst)
            end
          end
        end
      end

      -- 1. Exact Factorio 2.1 + 2.0 pipe-connection geometry check (works even for assembling-machine /
      --    chemical-plant / oil-refinery whose internal fluid storages have no fluid_segment_id in 2.1).
      local my_ports = _normal_pipe_ports(e, true)
      for _, mp in ipairs(my_ports) do
        local opp_dir = (mp.out_dir + 8) % 16
        local cands = surface.find_entities_filtered({
          force = force,
          area = { { mp.tx - 0.4, mp.ty - 0.4 }, { mp.tx + 0.4, mp.ty + 0.4 } },
        })
        for _, nb in ipairs(cands) do
          if nb.valid and nb.unit_number ~= e.unit_number then
            local nb_has_fluid = false
            pcall(function() nb_has_fluid = (nb.fluids_count or 0) > 0 end)
            if not nb_has_fluid then
              pcall(function() nb_has_fluid = nb.fluidbox ~= nil and #nb.fluidbox > 0 end)
            end
            if nb_has_fluid then
              local nb_ports = _normal_pipe_ports(nb, false)
              local matched = false
              for _, np in ipairs(nb_ports) do
                if np.out_dir == opp_dir and math.abs(np.px - mp.tx) <= 0.45 and math.abs(np.py - mp.ty) <= 0.45 then
                  matched = true
                  break
                end
              end
              if matched then
                _record_neighbor(nb, mp.fb_idx)
              elseif nb.type == "pipe-to-ground" or nb.type == "pump" or nb.type == "boiler" or nb.type == "storage-tank" then
                local bkey = tostring(nb.unit_number or nb.name) .. ":" .. tostring(round(mp.tx, 1)) .. "," .. tostring(round(mp.ty, 1))
                if not blocked_seen[bkey] and #blocked_ports < 4 then
                  blocked_seen[bkey] = true
                  blocked_ports[#blocked_ports + 1] = {
                    entity = nb.name,
                    unit_number = nb.unit_number,
                    position = P(nb.position),
                    direction = MCP.dir(nb.direction),
                    port_tile = { x = round(mp.tx, 2), y = round(mp.ty, 2) },
                    expected_facing = MCP.dir(opp_dir),
                    hint = string.format(
                      "Misoriented %s (facing %s) at (%.1f, %.1f) sits on this %s's fluid port tile (%.1f, %.1f) without connecting — replace with normal 'pipe' or rotate so its open port faces %s.",
                      nb.name, tostring(MCP.dir(nb.direction)), nb.position.x, nb.position.y,
                      e.name, mp.tx, mp.ty, tostring(MCP.dir(opp_dir))
                    ),
                  }
                end
              end
            end
          end
        end
      end

      -- 2. Segment-ID fallback (covers shared pipe segments & direct boiler -> generator coupling)
      local bb = e.bounding_box
      if bb and (next(input_segs) ~= nil or e.type == "generator") then
        local nearby = surface.find_entities_filtered({
          force = force,
          area = {
            { bb.left_top.x - 1.5, bb.left_top.y - 1.5 },
            { bb.right_bottom.x + 1.5, bb.right_bottom.y + 1.5 },
          },
        })
        for _, nb in ipairs(nearby) do
          if nb.valid and nb.unit_number ~= e.unit_number then
            local nb_n = 0
            pcall(function() nb_n = nb.fluids_count or 0 end)
            if nb_n > 0 then
              local shares_seg = false
              for j = 1, nb_n do
                local ok_s, nsid = pcall(function() return nb.get_fluid_segment_id(j) end)
                if ok_s and nsid and input_segs[nsid] then
                  shares_seg = true
                  break
                end
              end
              local direct_upstream = false
              if not shares_seg and e.type == "generator" and (nb.type == "boiler" or nb.type == "reactor" or nb.type == "pipe" or nb.type == "pipe-to-ground") then
                local nbb = nb.bounding_box
                if nbb then
                  local gap_x = math.max(0, math.max(bb.left_top.x - nbb.right_bottom.x, nbb.left_top.x - bb.right_bottom.x))
                  local gap_y = math.max(0, math.max(bb.left_top.y - nbb.right_bottom.y, nbb.left_top.y - bb.right_bottom.y))
                  if gap_x <= 0.6 and gap_y <= 0.6 and not (gap_x > 0.25 and gap_y > 0.25) then
                    direct_upstream = true
                  end
                end
              end
              if shares_seg or direct_upstream then
                _record_neighbor(nb, nil)
              end
            end
          end
        end
      end

      local connected_input_ports = 0
      for _ in pairs(connected_input_fbs) do connected_input_ports = connected_input_ports + 1 end
      local req_n = (required_fluid_inputs > 0) and required_fluid_inputs or 1
      local missing_pipe_port = (#connected == 0) or (required_fluid_inputs > 0 and connected_input_ports < required_fluid_inputs)

      local cause
      local sub_cause = nil
      if missing_pipe_port then
        cause = "disconnected_no_pipe_attached"
        if #blocked_ports > 0 then
          sub_cause = "blocked_by_misoriented_pipe"
        end
      elseif upstream_stalled then
        cause = "upstream_stalled:" .. upstream_stalled
      else
        cause = "connected_but_upstream_empty"
      end
      diag = {
        missing_fluids = MCP.arr(missing),
        connected_neighbors = MCP.arr(connected),
        connected_input_ports = connected_input_ports,
        required_fluid_inputs = req_n,
        blocked_ports = (#blocked_ports > 0) and MCP.arr(blocked_ports) or nil,
        sub_cause = sub_cause,
        hint = (#blocked_ports > 0 and missing_pipe_port) and blocked_ports[1].hint or nil,
        likely_cause = cause,
      }
    end
  end)
  return fluids, diag
end

-- recipe categories: 2.1 has `categories` (multiple), 2.0 had `category`
function MCP.recipe_categories(p)
  local out = {}
  local ok = pcall(function()
    for k, v in pairs(p.categories) do
      if type(k) == "string" then out[#out + 1] = k
      elseif type(v) == "string" then out[#out + 1] = v
      elseif type(v) == "table" or type(v) == "userdata" then out[#out + 1] = v.name end
    end
  end)
  if not ok or #out == 0 then pcall(function() out = { p.category } end) end
  return out
end

-- Inserter pickup/drop target inspector (Factorio 2.0 + 2.1 safe, works even on creation tick
-- before the engine binds pickup_target/drop_target, and ignores rails/ghosts awaiting build).
local _INSERTER_BELT_TYPES = {
  ["transport-belt"] = true, ["underground-belt"] = true, ["splitter"] = true,
  ["loader"] = true, ["loader-1x1"] = true, ["linked-belt"] = true, ["lane-splitter"] = true,
}
local _INSERTER_RAIL_TYPES = {
  ["straight-rail"] = true, ["curved-rail-a"] = true, ["curved-rail-b"] = true,
  ["half-diagonal-rail"] = true, ["legacy-straight-rail"] = true, ["legacy-curved-rail"] = true,
  ["elevated-straight-rail"] = true, ["elevated-curved-rail-a"] = true, ["elevated-curved-rail-b"] = true,
  ["elevated-half-diagonal-rail"] = true,
}
local function _is_inserter_endpoint(e, ins)
  if not e or not e.valid or e == ins then return false end
  local t = e.type
  if t == "character" or t == "inserter" or t == "corpse" or t == "entity-ghost" or t == "tile-ghost" or t == "item-entity" then
    return false
  end
  if _INSERTER_BELT_TYPES[t] or _INSERTER_RAIL_TYPES[t] then return true end
  for _, idx in ipairs({ 1, 2, 3, 4, 6 }) do
    local ok, inv = pcall(function() return e.get_inventory(idx) end)
    if ok and inv and inv.valid then return true end
  end
  return false
end

function MCP.inspect_inserter_targets(surface, force, ins)
  if not ins or not ins.valid or ins.type ~= "inserter" then return nil end
  local out = nil
  pcall(function()
    local ppos = ins.pickup_position
    local dpos = ins.drop_position
    local function resolve_side(direct_ent, pos)
      if direct_ent and direct_ent.valid then
        return direct_ent.name, nil
      end
      if not pos then return nil, nil end
      local hits = surface.find_entities_filtered({ position = pos, force = force })
      local ghost_name = nil
      for _, h in ipairs(hits) do
        if h.valid then
          if _is_inserter_endpoint(h, ins) then
            return h.name, nil
          elseif h.type == "entity-ghost" and not ghost_name then
            ghost_name = h.ghost_name
          end
        end
      end
      return nil, ghost_name
    end

    local p_tgt, p_ghost = resolve_side(ins.pickup_target, ppos)
    local d_tgt, d_ghost = resolve_side(ins.drop_target, dpos)
    local miss_p = (p_tgt == nil and p_ghost == nil)
    local miss_d = (d_tgt == nil and d_ghost == nil)
    local issue = nil
    if miss_p and miss_d then
      issue = "no_pickup_or_drop_target"
    elseif miss_p then
      issue = "no_pickup_target"
    elseif miss_d then
      issue = "no_drop_target"
    end

    local nearby_unreached = nil
    if miss_p and ppos then
      local ipos = ins.position
      local dx, dy = ppos.x - ipos.x, ppos.y - ipos.y
      local len = math.sqrt(dx * dx + dy * dy)
      if len > 0.1 then
        local step_x = ppos.x + (dx / len)
        local step_y = ppos.y + (dy / len)
        local hits2 = surface.find_entities_filtered({ position = { step_x, step_y }, force = force })
        for _, h in ipairs(hits2) do
          if _is_inserter_endpoint(h, ins) then
            nearby_unreached = { name = h.name, position = P(h.position), gap_tiles = 1 }
            break
          end
        end
      end
    end

    out = {
      pickup_position = P(ppos),
      drop_position = P(dpos),
      pickup_target = p_tgt,
      drop_target = d_tgt,
      pickup_ghost = p_ghost,
      drop_ghost = d_ghost,
      missing_pickup = miss_p,
      missing_drop = miss_d,
      issue = issue,
      nearby_unreached_pickup = nearby_unreached,
    }
  end)
  return out
end

-- Read transport belt / underground-belt / splitter / loader lane contents (Factorio 2.0/2.1).
function MCP.read_transport_lines(e)
  if not e or not e.valid then return nil end
  local res = nil
  pcall(function()
    local max_tl = e.get_max_transport_line_index()
    if max_tl and max_tl > 0 then
      local lines = {}
      local summary = {}
      local mixed_lanes = {}
      for i = 1, max_tl do
        local tl = e.get_transport_line(i)
        if tl and tl.valid then
          local c = MCP.contents(tl)
          if c and next(c) then
            lines[tostring(i)] = c
            local distinct = 0
            for k, v in pairs(c) do
              summary[k] = (summary[k] or 0) + v
              distinct = distinct + 1
            end
            if distinct >= 2 then
              mixed_lanes[#mixed_lanes + 1] = i
            end
          end
        end
      end
      res = {
        line_count = max_tl,
        total_items = summary,
        lines = lines,
        mixed_lanes = (#mixed_lanes > 0) and MCP.arr(mixed_lanes) or nil,
      }
    end
  end)
  return res
end

-- Fair-play bounded upstream belt tracer: walks own-force charted belt_neighbours.inputs
-- (and paired underground-belt inputs) to pinpoint inserters, mining drills, or splitters
-- injecting unexpected/target items onto a belt line.
function MCP.trace_belt_upstream(surface, force, start_belt, target_items, max_steps)
  if not surface or not force or not start_belt or not start_belt.valid then return nil end
  if not _INSERTER_BELT_TYPES[start_belt.type] then return nil end
  local cap = tonumber(max_steps) or 32
  if cap < 1 then cap = 1 elseif cap > 64 then cap = 64 end
  local filter_set = nil
  if type(target_items) == "table" then
    local fs = {}
    if #target_items > 0 then
      for i = 1, #target_items do
        if type(target_items[i]) == "string" then fs[target_items[i]] = true end
      end
    else
      for k, v in pairs(target_items) do
        if type(k) == "string" and v then fs[k] = true end
      end
    end
    if next(fs) then filter_set = fs end
  end

  local out = nil
  pcall(function()
    local visited = {}
    local queue = { { ent = start_belt, depth = 0 } }
    local qhead = 1
    local scanned = 0
    local carrying = 0
    local mixed_belts = {}
    local sources = {}
    local seen_src = {}
    local unpaired_ug_outs = nil

    local function belt_key(ent)
      return ent.unit_number or (tostring(ent.position.x) .. "," .. tostring(ent.position.y) .. ":" .. ent.name)
    end
    local function matches_items(tl)
      if not tl or not tl.total_items then return nil end
      if not filter_set then
        return next(tl.total_items) and tl.total_items or nil
      end
      local matched = {}
      for k, v in pairs(tl.total_items) do
        if filter_set[k] then matched[k] = v end
      end
      return next(matched) and matched or nil
    end

    visited[belt_key(start_belt)] = true
    while qhead <= #queue and scanned < cap do
      local node = queue[qhead]
      qhead = qhead + 1
      local b = node.ent
      if b and b.valid and b.force == force and MCP.can_see(surface, force, b) then
        scanned = scanned + 1
        local tl = MCP.read_transport_lines(b)
        local matched = matches_items(tl)
        if matched then carrying = carrying + 1 end
        if tl and tl.mixed_lanes and #mixed_belts < 8 then
          mixed_belts[#mixed_belts + 1] = {
            name = b.name,
            unit_number = b.unit_number,
            position = P(b.position),
            mixed_lanes = tl.mixed_lanes,
            items = tl.total_items,
            depth = node.depth,
          }
        end

        -- Always trace upstream along the connected belt line (up to `cap`) so empty gap tiles
        -- on a moving belt between an upstream injector/splitter and a downstream jam are never missed.
        if b.type == "splitter" and #sources < 8 then
          local sk = "sp:" .. tostring(belt_key(b))
          if not seen_src[sk] then
            seen_src[sk] = true
            local sf, ip, op = nil, nil, nil
            pcall(function()
              local fobj = b.splitter_filter
              if fobj and fobj.name then sf = fobj.name end
              ip = b.splitter_input_priority
              op = b.splitter_output_priority
            end)
            sources[#sources + 1] = {
              kind = "splitter",
              name = b.name,
              unit_number = b.unit_number,
              position = P(b.position),
              direction = MCP.dir(b.direction),
              filter = sf,
              input_priority = ip,
              output_priority = op,
              items_seen = matched,
              depth = node.depth,
            }
          end
        end

        -- Nearby inserters / mining drills dropping directly onto this belt tile
        if #sources < 8 then
          local bp = b.position
          local drops = surface.find_entities_filtered({
            force = force,
            type = { "inserter", "mining-drill" },
            area = { { bp.x - 2.6, bp.y - 2.6 }, { bp.x + 2.6, bp.y + 2.6 } },
          })
          for _, src in ipairs(drops) do
            if src.valid and #sources < 8 then
              local dt = nil
              pcall(function() dt = src.drop_target end)
              if dt == b then
                local sk = tostring(src.type) .. ":" .. tostring(belt_key(src))
                if not seen_src[sk] then
                  seen_src[sk] = true
                  local entry = {
                    kind = src.type,
                    name = src.name,
                    unit_number = src.unit_number,
                    position = P(src.position),
                    belt_position = P(bp),
                    depth = node.depth,
                  }
                  if src.type == "inserter" then
                    pcall(function()
                      local pt = src.pickup_target
                      if pt and pt.valid then
                        entry.pickup_target = { name = pt.name, type = pt.type, unit_number = pt.unit_number, position = P(pt.position) }
                        local rok, prec = pcall(function() return pt.get_recipe() end)
                        if (not rok or not prec) and pt.type == "furnace" then
                          local pok, pprev = pcall(function() return pt.previous_recipe end)
                          if pok and pprev then
                            if type(pprev) == "table" and pprev.name then
                              prec = (type(pprev.name) == "table") and pprev.name or prototypes.recipe[pprev.name]
                            else
                              prec = pprev
                            end
                          end
                        end
                        if prec and prec.name then
                          entry.pickup_recipe = prec.name
                          if prec.products then
                            local prods = {}
                            for _, pr in ipairs(prec.products) do
                              if pr.name then prods[#prods + 1] = pr.name end
                            end
                            if #prods > 0 then entry.pickup_products = MCP.arr(prods) end
                          end
                        end
                      end
                    end)
                    pcall(function()
                      local hs = src.held_stack
                      if hs and hs.valid_for_read then entry.held_item = hs.name end
                    end)
                  elseif src.type == "mining-drill" then
                    pcall(function()
                      local mt = src.mining_target
                      if mt and mt.valid then entry.mining_resource = mt.name end
                    end)
                  end
                  sources[#sources + 1] = entry
                end
              end
            end
          end
        end

        -- Enqueue upstream belt neighbours
        local next_ents = {}
        pcall(function()
          local bn = b.belt_neighbours
          if bn and bn.inputs then
            for _, inp in ipairs(bn.inputs) do
              if inp and inp.valid then next_ents[#next_ents + 1] = inp end
            end
          end
        end)
        if b.type == "underground-belt" then
          pcall(function()
            if b.belt_to_ground_type == "output" then
              local nb = b.underground_belt_neighbour
              if nb and nb.valid then
                next_ents[#next_ents + 1] = nb
              else
                unpaired_ug_outs = unpaired_ug_outs or {}
                if #unpaired_ug_outs < 4 then
                  unpaired_ug_outs[#unpaired_ug_outs + 1] = {
                    name = b.name,
                    unit_number = b.unit_number,
                    position = P(b.position),
                    direction = MCP.dir(b.direction),
                    belt_to_ground_type = "output",
                  }
                end
              end
            end
          end)
        end
        for _, ne in ipairs(next_ents) do
          local nk = belt_key(ne)
          if not visited[nk] then
            visited[nk] = true
            queue[#queue + 1] = { ent = ne, depth = node.depth + 1 }
          end
        end
      end
    end

    out = {
      scanned_belts = scanned,
      carrying_belts = carrying,
      mixed_lane_belts = (#mixed_belts > 0) and MCP.arr(mixed_belts) or nil,
      suspected_sources = (#sources > 0) and MCP.arr(sources) or nil,
      unpaired_underground_outputs = (unpaired_ug_outs and #unpaired_ug_outs > 0) and MCP.arr(unpaired_ug_outs) or nil,
    }
  end)
  return out
end

-- Exact Factorio 2.0/2.1 belt lane index (1 = left, 2 = right) for a world point relative to a belt.
-- Facing North(0): right=(+1,0); East(4): right=(0,+1); South(8): right=(-1,0); West(12): right=(0,-1).
function MCP.belt_lane_for_point(belt, pos)
  if not belt or not belt.valid or not pos then return nil end
  local d = belt.direction
  local bp = belt.position
  local dx = (pos.x or pos[1] or bp.x) - bp.x
  local dy = (pos.y or pos[2] or bp.y) - bp.y
  local dot = 0
  if d == defines.direction.north then
    dot = dx
  elseif d == defines.direction.east then
    dot = dy
  elseif d == defines.direction.south then
    dot = -dx
  elseif d == defines.direction.west then
    dot = -dy
  else
    return nil
  end
  if math.abs(dot) < 1e-4 then return nil end
  return (dot > 0) and 2 or 1
end

-- Sample distinct item names carried on a specific lane (1 or 2) of a belt tile,
-- walking up to `max_walk` straight-connected upstream/downstream tiles if the tile itself is sparse.
function MCP.sample_belt_lane_items(belt, lane_idx, max_walk)
  local found = {}
  if not belt or not belt.valid or (lane_idx ~= 1 and lane_idx ~= 2) then return found end
  local cap = max_walk or 4
  local function read_lane(b)
    local ok, tl = pcall(function() return b.get_transport_line(lane_idx) end)
    if ok and tl and tl.valid then
      local c = MCP.contents(tl)
      if c then
        for k, v in pairs(c) do
          if (v or 0) > 0 then found[k] = (found[k] or 0) + v end
        end
      end
    end
  end
  read_lane(belt)
  if next(found) then return found end
  -- Walk a few same-direction upstream & downstream tiles to detect items on sparse belts
  local function walk(start_b, go_in)
    local cur = start_b
    for _ = 1, cap do
      local nxt = nil
      pcall(function()
        local bn = cur.belt_neighbours
        local list = bn and (go_in and bn.inputs or bn.outputs)
        if list then
          for _, nb in ipairs(list) do
            if nb and nb.valid and nb.type == "transport-belt" and nb.direction == cur.direction then
              nxt = nb
              break
            end
          end
        end
      end)
      if not nxt then break end
      read_lane(nxt)
      if next(found) then return end
      cur = nxt
    end
  end
  walk(belt, true)
  if not next(found) then walk(belt, false) end
  return found
end

local function _sorted_item_keys(tbl)
  local arr = {}
  if type(tbl) == "table" then
    for k, v in pairs(tbl) do
      if v and (type(v) ~= "number" or v > 0) then arr[#arr + 1] = k end
    end
  end
  table.sort(arr)
  return arr
end

local function _items_conflict(set_a, set_b)
  local a_list = _sorted_item_keys(set_a)
  local b_list = _sorted_item_keys(set_b)
  if #a_list == 0 or #b_list == 0 then return false, a_list, b_list end
  for _, ka in ipairs(a_list) do
    for _, kb in ipairs(b_list) do
      if ka ~= kb then return true, a_list, b_list end
    end
  end
  return false, a_list, b_list
end

-- Query persistent spatial memos overlapping a point or area on `surface`.
function MCP.matching_spatial_memos(surface, pos_or_area, only_warn)
  if not surface or not pos_or_area then return nil end
  local store = storage and storage.__factorio_mcp_memos
  local by_id = store and store[surface.name]
  if not by_id or not next(by_id) then return nil end
  local x1, y1, x2, y2
  if pos_or_area.left_top and pos_or_area.right_bottom then
    x1 = pos_or_area.left_top.x or pos_or_area.left_top[1]
    y1 = pos_or_area.left_top.y or pos_or_area.left_top[2]
    x2 = pos_or_area.right_bottom.x or pos_or_area.right_bottom[1]
    y2 = pos_or_area.right_bottom.y or pos_or_area.right_bottom[2]
  else
    local px = pos_or_area.x or pos_or_area[1]
    local py = pos_or_area.y or pos_or_area[2]
    if not (px and py) then return nil end
    x1, y1, x2, y2 = px, py, px, py
  end
  local hits = {}
  for _, m in pairs(by_id) do
    if (not only_warn or m.warn_on_touch ~= false) and m.area then
      local a = m.area
      if not (a.right_bottom.x < x1 or a.left_top.x > x2 or a.right_bottom.y < y1 or a.left_top.y > y2) then
        hits[#hits + 1] = {
          id = m.id,
          tag = m.tag,
          note = m.note,
          warn_on_touch = m.warn_on_touch,
        }
      end
    end
  end
  if #hits == 0 then return nil end
  table.sort(hits, function(a, b) return tostring(a.id) < tostring(b.id) end)
  return MCP.arr(hits)
end

local function _entity_has_circuit_wire(e)
  if not e or not e.valid then return false end
  local wired = false
  pcall(function()
    local ids = defines.wire_connector_id
    if ids then
      for _, key in ipairs({ "circuit_red", "circuit_green" }) do
        local cid = ids[key]
        if cid then
          local wc = e.get_wire_connector(cid, false)
          if wc and (wc.connection_count or 0) > 0 then
            wired = true
            return
          end
        end
      end
    end
  end)
  return wired
end

-- Distinguish intentional sushi belts (circuit-controlled closed loop OR memo-tagged `intentional_sushi`/`sushi`/`allow_mixed`)
-- from accidental belt contamination, so agents aren't nagged about deliberate sushi malls.
function MCP.is_intentional_sushi_belt(surface, force, belt)
  if not surface or not force or not belt or not belt.valid then return false, nil end
  -- 1. Explicit spatial memo opt-in
  local memos = MCP.matching_spatial_memos(surface, belt.position, false)
  if type(memos) == "table" then
    for _, m in ipairs(memos) do
      local tag = string.lower(tostring(m.tag or ""))
      if tag == "intentional_sushi" or tag == "sushi" or tag == "allow_mixed" then
        return true, "memo:" .. tostring(m.id)
      end
    end
  end
  -- 2. Physical signature: closed belt loop (<= 96 tiles) with circuit wire control on belt or adjacent inserter
  local is_loop = false
  local has_circuit = _entity_has_circuit_wire(belt)
  pcall(function()
    local start_un = belt.unit_number
    local cur = belt
    local visited = {}
    if start_un then visited[start_un] = true end
    for step = 1, 96 do
      if not has_circuit and _entity_has_circuit_wire(cur) then
        has_circuit = true
      end
      local nxt = nil
      local bn = cur.belt_neighbours
      if bn and bn.outputs then
        for _, out_b in ipairs(bn.outputs) do
          if out_b and out_b.valid then
            if start_un and out_b.unit_number == start_un and step >= 3 then
              is_loop = true
              return
            end
            if not nxt and (not out_b.unit_number or not visited[out_b.unit_number]) then
              nxt = out_b
            end
          end
        end
      end
      if not nxt and cur.type == "underground-belt" and cur.belt_to_ground_type == "input" then
        local nb = cur.underground_belt_neighbour
        if nb and nb.valid then
          if start_un and nb.unit_number == start_un and step >= 3 then
            is_loop = true
            return
          end
          if not nb.unit_number or not visited[nb.unit_number] then
            nxt = nb
          end
        end
      end
      if not nxt then break end
      if nxt.unit_number then visited[nxt.unit_number] = true end
      cur = nxt
    end
  end)
  if is_loop and not has_circuit then
    -- Check if nearby inserters controlling this loop are circuit-wired
    pcall(function()
      local ins = surface.find_entities_filtered({
        force = force,
        type = "inserter",
        position = belt.position,
        radius = 8,
      })
      for _, e in ipairs(ins) do
        if _entity_has_circuit_wire(e) then
          has_circuit = true
          break
        end
      end
    end)
  end
  if is_loop and has_circuit then
    return true, "circuit_closed_loop"
  end
  return false, nil
end

-- Real-time mixed-belt contamination risk check for a newly placed or rotated entity
-- (inserter, transport-belt, underground-belt, splitter, mining-drill). Strictly fair-play.
function MCP.check_belt_contamination_risk(surface, force, ent)
  if not surface or not force or not ent or not ent.valid then return nil end
  local etype = ent.type

  -- 1. Inserter: check DROP target lane contamination AND unfiltered PICKUP from mixed belt
  if etype == "inserter" then
    local warn = nil
    pcall(function()
      -- 1a. Determine items this inserter is expected to drop
      local drop_items = {}
      if ent.use_filters and ent.inserter_filter_mode ~= "blacklist" then
        local n = ent.filter_slot_count or 0
        for idx = 1, n do
          local sf = MCP.serialize_item_filter(ent.get_filter(idx), idx)
          if sf and sf.name then drop_items[sf.name] = true end
        end
      end
      if not next(drop_items) then
        local pt = ent.pickup_target
        if not (pt and pt.valid) and ent.pickup_position then
          local hits = surface.find_entities_filtered({ position = ent.pickup_position, force = force })
          for _, h in ipairs(hits) do
            if h.valid and h.unit_number ~= ent.unit_number and h.type ~= "character" and h.type ~= "entity-ghost" then
              pt = h
              break
            end
          end
        end
        if pt and pt.valid then
          if pt.type == "assembling-machine" or pt.type == "furnace" or pt.type == "rocket-silo" then
            local rok, rec = pcall(function() return pt.get_recipe() end)
            if (not rok or not rec) and pt.type == "furnace" then
              local pok, prev = pcall(function() return pt.previous_recipe end)
              if pok and prev then
                rec = (type(prev) == "table" and prev.name and prototypes.recipe[prev.name]) or prev
              end
            end
            if rec and rec.products then
              for _, pr in ipairs(rec.products) do
                if pr.type ~= "fluid" and pr.name then drop_items[pr.name] = true end
              end
            end
            local ook, oinv = pcall(function() return pt.get_output_inventory() end)
            if ook and oinv and oinv.valid then
              for k, v in pairs(MCP.contents(oinv) or {}) do
                if v > 0 then drop_items[k] = true end
              end
            end
          elseif _INSERTER_BELT_TYPES[pt.type] then
            local tl = MCP.read_transport_lines(pt)
            if tl and tl.total_items then
              for k, v in pairs(tl.total_items) do
                if v > 0 then drop_items[k] = true end
              end
            end
          elseif pt.type == "container" or pt.type == "logistic-container" then
            local cok, cinv = pcall(function() return pt.get_inventory(defines.inventory.chest) end)
            if cok and cinv and cinv.valid then
              for k, v in pairs(MCP.contents(cinv) or {}) do
                if v > 0 then drop_items[k] = true end
              end
            end
          elseif pt.type == "mining-drill" then
            local mt = pt.mining_target
            if mt and mt.valid then drop_items[mt.name] = true end
          end
        end
      end

      -- Compare expected drop items against the exact belt lane at drop_position
      if next(drop_items) and ent.drop_position then
        local dpos = ent.drop_position
        local dbelt = nil
        local dt = ent.drop_target
        if dt and dt.valid and _INSERTER_BELT_TYPES[dt.type] then
          dbelt = dt
        else
          local near_b = surface.find_entities_filtered({
            force = force,
            type = { "transport-belt", "underground-belt", "splitter" },
            position = dpos,
            radius = 0.5,
          })
          for _, b in ipairs(near_b) do
            if b.valid then dbelt = b break end
          end
        end
        if dbelt and dbelt.valid then
          local is_sushi = MCP.is_intentional_sushi_belt(surface, force, dbelt)
          if not is_sushi then
          local lane = MCP.belt_lane_for_point(dbelt, dpos)
          local lane_items = lane and MCP.sample_belt_lane_items(dbelt, lane, 4) or nil
          if not lane_items or not next(lane_items) then
            -- If splitter or centerline drop, inspect total belt items only if single-lane couldn't be determined
            if not lane then
              local tl = MCP.read_transport_lines(dbelt)
              lane_items = tl and tl.total_items or {}
            end
          end
          local conflict, d_list, e_list = _items_conflict(drop_items, lane_items or {})
          if conflict then
            warn = {
              severity = "WARNING",
              kind = "inserter_drop_mixes_belt_lane",
              belt_unit_number = dbelt.unit_number,
              belt_position = P(dbelt.position),
              lane = lane,
              dropping_items = MCP.arr(d_list),
              existing_lane_items = MCP.arr(e_list),
              hint = string.format(
                "MIXED-BELT WARNING: Inserter #%s drops [%s] onto lane %s of belt #%s at (%.1f, %.1f) which already carries [%s]. Verify whether intentional (e.g. circuit sushi loop — tag via memo_write(tag='intentional_sushi')) or accidental leak (reposition/re-route).",
                tostring(ent.unit_number),
                table.concat(d_list, ", "),
                tostring(lane or "?"),
                tostring(dbelt.unit_number),
                dbelt.position.x, dbelt.position.y,
                table.concat(e_list, ", ")
              ),
            }
          end
          end
        end
      end

      -- 1b. Also warn if an unfiltered inserter picks from a live multi-item belt
      if not warn and not ent.use_filters and ent.pickup_position then
        local ppos = ent.pickup_position
        local pbelts = surface.find_entities_filtered({
          force = force,
          type = { "transport-belt", "underground-belt", "splitter", "loader", "loader-1x1" },
          position = ppos,
          radius = 0.5,
        })
        for _, pb in ipairs(pbelts) do
          if pb.valid then
            local tl = MCP.read_transport_lines(pb)
            if tl and tl.total_items then
              local inames = _sorted_item_keys(tl.total_items)
              if #inames >= 2 then
                warn = {
                  severity = "WARNING",
                  kind = "unfiltered_inserter_on_mixed_belt",
                  belt_unit_number = pb.unit_number,
                  belt_position = P(pb.position),
                  belt_items = MCP.arr(inames),
                  hint = string.format(
                    "MIXED-BELT WARNING: Unfiltered inserter #%s picks from multi-item belt (%s); pass filters=[...] or call ai_configure(unit_number=%s, filters=[...]) to avoid picking wrong items!",
                    tostring(ent.unit_number),
                    table.concat(inames, ", "),
                    tostring(ent.unit_number)
                  ),
                }
                break
              end
            end
          end
        end
      end
    end)
    return warn
  end

  -- 2. Transport belt / underground-belt / splitter: check same-lane merge & side-loading conflicts
  if etype == "transport-belt" or etype == "underground-belt" or etype == "splitter" then
    if MCP.is_intentional_sushi_belt(surface, force, ent) then
      return nil
    end
    local warn = nil
    pcall(function()
      -- 2a. Check if this belt itself already has 2+ items on one lane
      local self_tl = MCP.read_transport_lines(ent)
      if self_tl and self_tl.mixed_lanes and #self_tl.mixed_lanes > 0 then
        local li = self_tl.mixed_lanes[1]
        local items = _sorted_item_keys(self_tl.lines and self_tl.lines[tostring(li)] or self_tl.total_items)
        warn = {
          severity = "WARNING",
          kind = "same_lane_already_mixed",
          belt_unit_number = ent.unit_number,
          belt_position = P(ent.position),
          lane = li,
          items = MCP.arr(items),
          hint = string.format(
            "MIXED-BELT WARNING: Belt #%s at (%.1f, %.1f) lane %d ALREADY has mixed items [%s]! Remove upstream leak and flush in-place with ai_flush_belt(unit_number=%s, keep_items=['...']).",
            tostring(ent.unit_number), ent.position.x, ent.position.y, li,
            table.concat(items, ", "), tostring(ent.unit_number)
          ),
        }
        return
      end

      -- Collect what items this belt receives from upstream inputs per lane (1 & 2)
      local in_lane = { [1] = {}, [2] = {} }
      local bn = ent.belt_neighbours
      local function add_items(dst_set, src_set)
        for k, v in pairs(src_set or {}) do
          if v and (type(v) ~= "number" or v > 0) then dst_set[k] = true end
        end
      end
      -- Seed from self lanes too
      for li = 1, 2 do
        add_items(in_lane[li], MCP.sample_belt_lane_items(ent, li, 0))
      end
      if bn and bn.inputs then
        for _, inp in ipairs(bn.inputs) do
          if inp and inp.valid then
            if inp.direction == ent.direction then
              add_items(in_lane[1], MCP.sample_belt_lane_items(inp, 1, 4))
              add_items(in_lane[2], MCP.sample_belt_lane_items(inp, 2, 4))
            else
              -- Perpendicular side-load into ent: both lanes of inp funnel into ONE lane of ent!
              local tgt_lane = MCP.belt_lane_for_point(ent, inp.position)
              if tgt_lane then
                add_items(in_lane[tgt_lane], MCP.sample_belt_lane_items(inp, 1, 4))
                add_items(in_lane[tgt_lane], MCP.sample_belt_lane_items(inp, 2, 4))
              end
            end
          end
        end
      end

      -- 2b. Check if inputs funneling into the SAME lane of `ent` carry 2+ distinct items
      for li = 1, 2 do
        local keys = _sorted_item_keys(in_lane[li])
        if #keys >= 2 then
          warn = {
            severity = "WARNING",
            kind = "belt_inputs_mix_same_lane",
            belt_unit_number = ent.unit_number,
            belt_position = P(ent.position),
            lane = li,
            items = MCP.arr(keys),
            hint = string.format(
              "MIXED-BELT WARNING: Belt #%s at (%.1f, %.1f) merges [%s] into the SAME lane %d! NEVER merge different items onto one belt lane — use opposite-side T-junction, separate belt, or filtered splitter!",
              tostring(ent.unit_number), ent.position.x, ent.position.y, table.concat(keys, ", "), li
            ),
          }
          return
        end
      end

      -- 2c. Check if `ent` merges or side-loads into a downstream belt lane carrying a DIFFERENT item
      if bn and bn.outputs then
        for _, out_b in ipairs(bn.outputs) do
          if out_b and out_b.valid and out_b.type == "transport-belt" then
            if ent.direction == out_b.direction then
              for li = 1, 2 do
                local dst_items = MCP.sample_belt_lane_items(out_b, li, 4)
                local conflict, u_list, d_list = _items_conflict(in_lane[li], dst_items)
                if conflict then
                  warn = {
                    severity = "WARNING",
                    kind = "belt_merge_mixes_downstream_lane",
                    belt_unit_number = out_b.unit_number,
                    belt_position = P(out_b.position),
                    lane = li,
                    upstream_items = MCP.arr(u_list),
                    downstream_items = MCP.arr(d_list),
                    hint = string.format(
                      "MIXED-BELT WARNING: Belt #%s feeds [%s] directly into downstream belt #%s lane %d at (%.1f, %.1f) which already carries [%s]! Do NOT connect mismatched belts!",
                      tostring(ent.unit_number), table.concat(u_list, ", "),
                      tostring(out_b.unit_number), li, out_b.position.x, out_b.position.y,
                      table.concat(d_list, ", ")
                    ),
                  }
                  return
                end
              end
            else
              -- `ent` side-loads perpendicular into `out_b`! Both lanes of `ent` enter `tgt_lane` of `out_b`!
              local tgt_lane = MCP.belt_lane_for_point(out_b, ent.position)
              if tgt_lane then
                local all_src = {}
                add_items(all_src, in_lane[1])
                add_items(all_src, in_lane[2])
                local src_keys = _sorted_item_keys(all_src)
                if #src_keys >= 2 then
                  warn = {
                    severity = "WARNING",
                    kind = "dual_lane_sideload_mixes_single_lane",
                    belt_unit_number = out_b.unit_number,
                    belt_position = P(out_b.position),
                    lane = tgt_lane,
                    upstream_items = MCP.arr(src_keys),
                    hint = string.format(
                      "MIXED-BELT WARNING: Dual-item belt #%s (%s) side-loads BOTH lanes into single lane %d of belt #%s at (%.1f, %.1f), creating instant sushi-belt contamination! Separate lanes with a filtered splitter first.",
                      tostring(ent.unit_number), table.concat(src_keys, ", "),
                      tgt_lane, tostring(out_b.unit_number), out_b.position.x, out_b.position.y
                    ),
                  }
                  return
                end
                local dst_items = MCP.sample_belt_lane_items(out_b, tgt_lane, 4)
                local conflict, u_list, d_list = _items_conflict(all_src, dst_items)
                if conflict then
                  warn = {
                    severity = "WARNING",
                    kind = "sideload_mixes_downstream_lane",
                    belt_unit_number = out_b.unit_number,
                    belt_position = P(out_b.position),
                    lane = tgt_lane,
                    upstream_items = MCP.arr(u_list),
                    downstream_items = MCP.arr(d_list),
                    hint = string.format(
                      "MIXED-BELT WARNING: Belt #%s side-loads [%s] into lane %d of belt #%s at (%.1f, %.1f) which already carries [%s]! Side-load from the opposite side onto an empty lane, or run a separate belt!",
                      tostring(ent.unit_number), table.concat(u_list, ", "),
                      tgt_lane, tostring(out_b.unit_number), out_b.position.x, out_b.position.y,
                      table.concat(d_list, ", ")
                    ),
                  }
                  return
                end
              end
            end
          end
        end
      end
    end)
    return warn
  end

  -- 3. Mining drill: check if ore dropped onto belt lane mismatches existing belt lane item
  if etype == "mining-drill" then
    local warn = nil
    pcall(function()
      local mt = ent.mining_target
      local dpos = ent.drop_position
      local dt = ent.drop_target
      if not (dt and dt.valid) and dpos then
        local near_b = surface.find_entities_filtered({
          force = force,
          type = { "transport-belt", "underground-belt", "splitter" },
          position = dpos,
          radius = 0.5,
        })
        for _, b in ipairs(near_b) do
          if b.valid then dt = b break end
        end
      end
      if mt and mt.valid and dt and dt.valid and _INSERTER_BELT_TYPES[dt.type] then
        local lane = MCP.belt_lane_for_point(dt, dpos or dt.position)
        local dst_items = lane and MCP.sample_belt_lane_items(dt, lane, 4) or {}
        local conflict, _, e_list = _items_conflict({ [mt.name] = true }, dst_items)
        if conflict then
          warn = {
            severity = "WARNING",
            kind = "drill_drop_mixes_belt_lane",
            belt_unit_number = dt.unit_number,
            belt_position = P(dt.position),
            lane = lane,
            dropping_items = MCP.arr({ mt.name }),
            existing_lane_items = MCP.arr(e_list),
            hint = string.format(
              "MIXED-BELT WARNING: Mining drill #%s outputs [%s] onto lane %s of belt #%s at (%.1f, %.1f) already carrying [%s]! Route ore onto a dedicated belt.",
              tostring(ent.unit_number), mt.name, tostring(lane or "?"),
              tostring(dt.unit_number), dt.position.x, dt.position.y, table.concat(e_list, ", ")
            ),
          }
        end
      end
    end)
    return warn
  end

  return nil
end

-- Fast 1-tick surface/area scan for single-lane mixed-belt contamination ("混带").
-- Detects both same-tile multi-item lanes and consecutive same-direction sparse mismatches,
-- clusters nearby contaminated tiles into actionable belt-line incidents, and traces suspected upstream sources.
function MCP.scan_mixed_belt_lanes(surface, force, area, max_clusters)
  local cap = math.max(1, math.min(20, tonumber(max_clusters) or 8))
  local flt = { force = force, type = { "transport-belt", "underground-belt", "splitter" } }
  if area then flt.area = area end
  local belts = surface.find_entities_filtered(flt)
  local clusters = {}
  local total_tiles = 0

  local function find_or_add_cluster(b, lane_idx, items_list, items_map, kind)
    total_tiles = total_tiles + 1
    local bp = b.position
    local sig = table.concat(items_list, "+")
    -- Merge into an existing nearby cluster (<= 14 tiles) sharing same item signature
    for _, cl in ipairs(clusters) do
      if cl._sig == sig then
        local dx = bp.x - cl._x
        local dy = bp.y - cl._y
        if dx * dx + dy * dy <= 196 then
          cl.tile_count = cl.tile_count + 1
          return
        end
      end
    end
    if #clusters < cap then
      clusters[#clusters + 1] = {
        _sig = sig,
        _x = bp.x,
        _y = bp.y,
        _belt = b,
        kind = kind,
        belt_unit_number = b.unit_number,
        belt_name = b.name,
        belt_position = P(bp),
        lane = lane_idx,
        items = MCP.arr(items_list),
        item_counts = items_map,
        tile_count = 1,
      }
    end
  end

  -- Fast closure-free 2-pass scan: O(1) `#tl == 0` empty-line skip, per-chunk charted cache,
  -- and O(1) tile hash map for cross-tile straight-through checks (zero C++ belt_neighbours / double get_contents!).
  local charted_chunks = {}
  local function chunk_charted(px, py)
    local cx, cy = math.floor(px / 32), math.floor(py / 32)
    local ck = cx * 100000 + cy
    local v = charted_chunks[ck]
    if v == nil then
      v = MCP.is_charted(surface, force, px, py) == true
      charted_chunks[ck] = v
    end
    return v
  end

  local by_tile = {}
  local lane1_item = {}
  local lane1_cnt = {}
  local lane2_item = {}
  local lane2_cnt = {}
  local single_belts = {}
  local single_n = 0

  local function tkey(tx, ty) return tx * 100000 + ty end

  for i = 1, #belts do
    local b = belts[i]
    if b.valid then
      local bp = b.position
      if chunk_charted(bp.x, bp.y) then
        local btype = b.type
        local is_tb = (btype == "transport-belt")
        local tk = is_tb and tkey(math.floor(bp.x), math.floor(bp.y)) or nil
        if tk then by_tile[tk] = b end
        local max_li = (btype == "splitter") and 4 or 2
        local flagged_tile = false
        local l1_it, l1_c, l2_it, l2_c = nil, nil, nil, nil
        for li = 1, max_li do
          local tl = b.get_transport_line(li)
          if tl and tl.valid and #tl > 0 then
            local raw_c = tl.get_contents()
            local first_name, first_cnt = nil, 0
            local multi = false
            for idx = 1, #raw_c do
              local entry = raw_c[idx]
              local nm = entry.name
              local cnt = entry.count or 0
              if nm and cnt > 0 then
                if first_name == nil then
                  first_name = nm
                  first_cnt = cnt
                elseif nm == first_name then
                  first_cnt = first_cnt + cnt
                else
                  multi = true
                  break
                end
              end
            end
            if multi then
              local c = {}
              for idx = 1, #raw_c do
                local entry = raw_c[idx]
                local nm = entry.name
                local cnt = entry.count or 0
                if nm and cnt > 0 then c[nm] = (c[nm] or 0) + cnt end
              end
              local keys = _sorted_item_keys(c)
              find_or_add_cluster(b, li, keys, c, "same_tile_mixed_lane")
              flagged_tile = true
              break
            elseif first_name ~= nil and is_tb then
              if li == 1 then
                l1_it, l1_c = first_name, first_cnt
              elseif li == 2 then
                l2_it, l2_c = first_name, first_cnt
              end
            end
          end
        end
        if not flagged_tile and is_tb and (l1_it ~= nil or l2_it ~= nil) then
          lane1_item[tk] = l1_it
          lane1_cnt[tk] = l1_c
          lane2_item[tk] = l2_it
          lane2_cnt[tk] = l2_c
          single_n = single_n + 1
          single_belts[single_n] = b
        end
      end
    end
  end

  -- Pass 2: O(1) straight-through cross-tile lane mismatch check (zero extra C++ calls!)
  local dn, de, ds, dw = defines.direction.north, defines.direction.east, defines.direction.south, defines.direction.west
  for i = 1, single_n do
    local b = single_belts[i]
    local d = b.direction
    local dx, dy = 0, 0
    if d == dn then dy = -1
    elseif d == de then dx = 1
    elseif d == ds then dy = 1
    elseif d == dw then dx = -1 end
    if dx ~= 0 or dy ~= 0 then
      local bp = b.position
      local tx, ty = math.floor(bp.x), math.floor(bp.y)
      local ftk = tkey(tx + dx, ty + dy)
      local front = by_tile[ftk]
      if front and front.direction == d then
        local tk = tkey(tx, ty)
        local a1 = lane1_item[tk]
        local b1 = a1 and lane1_item[ftk] or nil
        if b1 and b1 ~= a1 then
          local pair = (a1 < b1) and { a1, b1 } or { b1, a1 }
          find_or_add_cluster(b, 1, pair, { [a1] = lane1_cnt[tk] or 1, [b1] = lane1_cnt[ftk] or 1 }, "cross_tile_mixed_lane")
        else
          local a2 = lane2_item[tk]
          local b2 = a2 and lane2_item[ftk] or nil
          if b2 and b2 ~= a2 then
            local pair = (a2 < b2) and { a2, b2 } or { b2, a2 }
            find_or_add_cluster(b, 2, pair, { [a2] = lane2_cnt[tk] or 1, [b2] = lane2_cnt[ftk] or 1 }, "cross_tile_mixed_lane")
          end
        end
      end
    end
  end

  -- Attach bounded upstream source trace & concrete fix_hint to each cluster
  -- Filter out intentional circuit-controlled closed-loop sushi belts (or memo-tagged sushi zones)
  local actionable_clusters = {}
  local intentional_sushi = {}
  for _, cl in ipairs(clusters) do
    local is_sushi, sushi_reason = false, nil
    if cl._belt and cl._belt.valid then
      is_sushi, sushi_reason = MCP.is_intentional_sushi_belt(surface, force, cl._belt)
    end
    if is_sushi then
      total_tiles = math.max(0, total_tiles - (cl.tile_count or 1))
      intentional_sushi[#intentional_sushi + 1] = {
        belt_unit_number = cl.belt_unit_number,
        belt_position = cl.belt_position,
        items = cl.items,
        tile_count = cl.tile_count,
        reason = sushi_reason,
      }
    else
      if #actionable_clusters < 3 and cl._belt and cl._belt.valid then
        local tr = MCP.trace_belt_upstream(surface, force, cl._belt, cl.items, 20)
        if tr and tr.suspected_sources and #tr.suspected_sources > 0 then
          cl.suspected_sources = tr.suspected_sources
        end
      end
      cl.fix_hint = string.format(
        "MIXED-BELT [%s] on lane %d (%d tile(s) near %.1f, %.1f): verify whether accidental leak or intentional sushi belt; if accidental, stop upstream source (see suspected_sources) and flush in-place with ai_flush_belt(unit_number=%s, keep_items=['<intended_item>']) — if intentional sushi, tag with memo_write(tag='intentional_sushi').",
        table.concat(cl.items, " + "),
        cl.lane,
        cl.tile_count,
        cl.belt_position.x, cl.belt_position.y,
        tostring(cl.belt_unit_number)
      )
      cl._sig = nil
      cl._x = nil
      cl._y = nil
      cl._belt = nil
      actionable_clusters[#actionable_clusters + 1] = cl
    end
  end

  return {
    clusters_count = #actionable_clusters,
    contaminated_tiles = total_tiles,
    clusters = MCP.arr(actionable_clusters),
    intentional_sushi_loops = (#intentional_sushi > 0) and MCP.arr(intentional_sushi) or nil,
  }
end

-- Fair-play bounded downstream belt tracer: walks own-force charted belt_neighbours.outputs
-- (and paired underground-belt outputs) to locate the TRUE terminal end(s) of a belt line,
-- active consumers picking from the belt, backed-up lane stalls, and orphan underground inputs.
function MCP.trace_belt_downstream(surface, force, start_belt, target_items, max_steps)
  if not surface or not force or not start_belt or not start_belt.valid then return nil end
  if not _INSERTER_BELT_TYPES[start_belt.type] then return nil end
  local cap = tonumber(max_steps) or 96
  if cap < 1 then cap = 1 elseif cap > 256 then cap = 256 end
  local filter_set = nil
  if type(target_items) == "table" then
    local fs = {}
    if #target_items > 0 then
      for i = 1, #target_items do
        if type(target_items[i]) == "string" then fs[target_items[i]] = true end
      end
    else
      for k, v in pairs(target_items) do
        if type(k) == "string" and v then fs[k] = true end
      end
    end
    if next(fs) then filter_set = fs end
  end

  local out = nil
  pcall(function()
    local visited = {}
    local queue = { { ent = start_belt, depth = 0 } }
    local qhead = 1
    local scanned = 0
    local carrying = 0
    local terminals = {}
    local consumers = {}
    local seen_cons = {}
    local mixed_belts = {}
    local unpaired_ug_in = nil
    local loops_detected = false

    local function belt_key(ent)
      return ent.unit_number or (tostring(ent.position.x) .. "," .. tostring(ent.position.y) .. ":" .. ent.name)
    end
    local function matches_items(tl)
      if not tl or not tl.total_items then return nil end
      if not filter_set then
        return next(tl.total_items) and tl.total_items or nil
      end
      local matched = {}
      for k, v in pairs(tl.total_items) do
        if filter_set[k] then matched[k] = v end
      end
      return next(matched) and matched or nil
    end

    visited[belt_key(start_belt)] = true
    while qhead <= #queue and scanned < cap do
      local node = queue[qhead]
      qhead = qhead + 1
      local b = node.ent
      if b and b.valid and b.force == force and MCP.can_see(surface, force, b) then
        scanned = scanned + 1
        local tl = MCP.read_transport_lines(b)
        local matched = matches_items(tl)
        if matched then carrying = carrying + 1 end
        if tl and tl.mixed_lanes and #mixed_belts < 8 then
          mixed_belts[#mixed_belts + 1] = {
            name = b.name,
            unit_number = b.unit_number,
            position = P(b.position),
            mixed_lanes = tl.mixed_lanes,
            items = tl.total_items,
            depth = node.depth,
          }
        end

        -- Nearby inserters picking directly from this belt tile
        if #consumers < 12 then
          local bp = b.position
          local picks = surface.find_entities_filtered({
            force = force,
            type = "inserter",
            area = { { bp.x - 2.6, bp.y - 2.6 }, { bp.x + 2.6, bp.y + 2.6 } },
          })
          for _, ins in ipairs(picks) do
            if ins.valid and #consumers < 12 then
              local pt = nil
              pcall(function() pt = ins.pickup_target end)
              if pt == b then
                local ck = tostring(belt_key(ins))
                if not seen_cons[ck] then
                  seen_cons[ck] = true
                  local entry = {
                    name = ins.name,
                    unit_number = ins.unit_number,
                    position = P(ins.position),
                    belt_position = P(bp),
                    depth = node.depth,
                  }
                  pcall(function()
                    local dt = ins.drop_target
                    if dt and dt.valid then
                      entry.drop_target = { name = dt.name, type = dt.type, unit_number = dt.unit_number, position = P(dt.position) }
                      local rok, drec = pcall(function() return dt.get_recipe() end)
                      if rok and drec and drec.name then entry.drop_recipe = drec.name end
                    end
                  end)
                  consumers[#consumers + 1] = entry
                end
              end
            end
          end
        end

        -- Collect downstream belt neighbours
        local next_ents = {}
        pcall(function()
          local bn = b.belt_neighbours
          if bn and bn.outputs then
            for _, outb in ipairs(bn.outputs) do
              if outb and outb.valid then next_ents[#next_ents + 1] = outb end
            end
          end
        end)
        local is_unpaired_ug_in = false
        if b.type == "underground-belt" then
          pcall(function()
            if b.belt_to_ground_type == "input" then
              local nb = b.underground_belt_neighbour
              if nb and nb.valid then
                next_ents[#next_ents + 1] = nb
              else
                is_unpaired_ug_in = true
                unpaired_ug_in = unpaired_ug_in or {}
                if #unpaired_ug_in < 6 then
                  unpaired_ug_in[#unpaired_ug_in + 1] = {
                    name = b.name,
                    unit_number = b.unit_number,
                    position = P(b.position),
                    direction = MCP.dir(b.direction),
                    belt_to_ground_type = "input",
                    depth = node.depth,
                  }
                end
              end
            end
          end)
        end

        if #next_ents == 0 then
          if #terminals < 12 then
            local lane_counts = {}
            local backed_up = false
            if tl and tl.lines then
              for lidx, items in pairs(tl.lines) do
                local lsum = 0
                for _, cnt in pairs(items) do lsum = lsum + (tonumber(cnt) or 0) end
                lane_counts[lidx] = lsum
                if lsum >= 4 then backed_up = true end
              end
            end
            terminals[#terminals + 1] = {
              name = b.name,
              unit_number = b.unit_number,
              position = P(b.position),
              direction = MCP.dir(b.direction),
              depth = node.depth,
              items = (tl and tl.total_items and next(tl.total_items)) and tl.total_items or nil,
              lines = (tl and tl.lines and next(tl.lines)) and tl.lines or nil,
              backed_up = backed_up,
              unpaired_underground_input = is_unpaired_ug_in or nil,
            }
          end
        else
          for _, ne in ipairs(next_ents) do
            local nk = belt_key(ne)
            if not visited[nk] then
              visited[nk] = true
              queue[#queue + 1] = { ent = ne, depth = node.depth + 1 }
            else
              loops_detected = true
            end
          end
        end
      end
    end

    local truncated = (qhead <= #queue)
    out = {
      scanned_belts = scanned,
      carrying_belts = carrying,
      truncated = truncated or nil,
      loops_detected = loops_detected or nil,
      terminal_belts = (#terminals > 0) and MCP.arr(terminals) or MCP.arr({}),
      downstream_consumers = (#consumers > 0) and MCP.arr(consumers) or nil,
      mixed_lane_belts = (#mixed_belts > 0) and MCP.arr(mixed_belts) or nil,
      unpaired_underground_inputs = (unpaired_ug_in and #unpaired_ug_in > 0) and MCP.arr(unpaired_ug_in) or nil,
    }
  end)
  return out
end

-- Detect an inserter jammed holding an item rejected by its drop_target's active recipe or lab inputs.
function MCP.inspect_inserter_jam(ins)
  if not ins or not ins.valid or ins.type ~= "inserter" then return nil end
  local out = nil
  pcall(function()
    local hs = ins.held_stack
    if not hs or not hs.valid_for_read then return end
    local dt = ins.drop_target
    if not dt or not dt.valid or dt.force ~= ins.force then return end
    local held_name = hs.name
    local held_count = hs.count or 1

    local is_valid_fuel = false
    if dt.burner then
      pcall(function()
        local ip = prototypes.item[held_name]
        if ip and (ip.fuel_value or 0) > 0 then is_valid_fuel = true end
      end)
    end
    if is_valid_fuel then return end

    if dt.type == "assembling-machine" or dt.type == "rocket-silo" then
      local rec = dt.get_recipe()
      if not rec or not rec.ingredients then return end
      local accepted = {}
      local expected = {}
      for _, ing in pairs(rec.ingredients) do
        if (ing.type or "item") == "item" and ing.name then
          accepted[ing.name] = true
          expected[#expected + 1] = ing.name
        end
      end
      if #expected > 0 and not accepted[held_name] then
        out = {
          held_item = held_name,
          held_count = held_count,
          drop_target = dt.name,
          drop_target_unit_number = dt.unit_number,
          drop_target_position = P(dt.position),
          target_recipe = rec.name,
          expected_items = MCP.arr(expected),
          hint = "Clear jammed inserter hand with ai_transfer(unit_number=" .. tostring(ins.unit_number) .. ", take_all=true)",
        }
      end
    elseif dt.type == "lab" then
      local accepted = {}
      local expected = {}
      pcall(function()
        for _, nm in pairs(dt.prototype.lab_inputs or {}) do
          accepted[nm] = true
          expected[#expected + 1] = nm
        end
      end)
      if #expected > 0 and not accepted[held_name] then
        out = {
          reason = "rejected_by_lab",
          held_item = held_name,
          held_count = held_count,
          drop_target = dt.name,
          drop_target_unit_number = dt.unit_number,
          drop_target_position = P(dt.position),
          expected_items = MCP.arr(expected),
          hint = "Clear jammed inserter hand with ai_transfer(unit_number=" .. tostring(ins.unit_number) .. ", take_all=true)",
        }
      end
    elseif _INSERTER_BELT_TYPES[dt.type] then
      local pt = ins.pickup_target
      local ins_waiting = (defines.entity_status.waiting_for_space_in_destination ~= nil
        and ins.status == defines.entity_status.waiting_for_space_in_destination)
      local pt_full = (pt and pt.valid and pt.force == ins.force
        and (pt.type == "furnace" or pt.type == "assembling-machine" or pt.type == "rocket-silo")
        and pt.status == defines.entity_status.full_output)
      if pt_full or ins_waiting then
        local tl = MCP.read_transport_lines(dt)
        if tl and tl.total_items and next(tl.total_items) and (tl.total_items[held_name] or 0) == 0 then
          local blocking = {}
          local block_names = {}
          local other_total = 0
          for k, v in pairs(tl.total_items) do
            if k ~= held_name and v > 0 then
              blocking[k] = v
              other_total = other_total + v
              block_names[#block_names + 1] = k
            end
          end
          if #block_names > 0 and other_total >= 3 then
            table.sort(block_names)
            out = {
              reason = "output_lane_blocked",
              held_item = held_name,
              held_count = held_count,
              pickup_target = (pt and pt.valid) and pt.name or nil,
              pickup_target_unit_number = (pt and pt.valid) and pt.unit_number or nil,
              pickup_target_position = (pt and pt.valid) and P(pt.position) or nil,
              drop_target = dt.name,
              drop_target_unit_number = dt.unit_number,
              drop_target_position = P(dt.position),
              blocking_belt_items = blocking,
              belt_lines = tl.lines,
              hint = string.format(
                "Output inserter holding '%s' is blocked by %s on %s%s; separate lanes or route output onto a dedicated belt/lane.",
                held_name,
                table.concat(block_names, ", "),
                dt.name,
                pt_full and (" while " .. pt.name .. " is full_output") or ""
              ),
            }
          end
        end
      end
    end
  end)
  return out
end

-- Diagnose a starved assembling-machine / rocket-silo / furnace / lab: list missing inputs
-- and inspect belts feeding its input inserters to catch:
-- Helper: check whether a machine/drill/chest/belt currently carries or produces `item_name`.
local function _entity_produces_item(ent, item_name)
  if not ent or not ent.valid or not item_name then return false end
  local et = ent.type
  local found = false
  if et == "mining-drill" then
    pcall(function()
      local mt = ent.mining_target
      if mt and mt.valid then
        local mp = mt.prototype and mt.prototype.mineable_properties
        if mp and mp.products then
          for _, pr in ipairs(mp.products) do
            if pr.name == item_name then found = true break end
          end
        elseif mt.name == item_name then
          found = true
        end
      end
    end)
  elseif et == "assembling-machine" or et == "furnace" or et == "rocket-silo" then
    pcall(function()
      local rec = ent.get_recipe()
      if not rec and et == "furnace" then
        local pr = ent.previous_recipe
        if pr then
          if type(pr) == "table" and pr.name then
            rec = (type(pr.name) == "table") and pr.name or prototypes.recipe[pr.name]
          else
            rec = pr
          end
        end
      end
      if rec and rec.products then
        for _, p in ipairs(rec.products) do
          if p.name == item_name then found = true break end
        end
      end
    end)
  end
  return found
end

local function _entity_item_count(ent, item_name)
  if not ent or not ent.valid or not item_name then return 0 end
  local et = ent.type
  local cnt = 0
  if _INSERTER_BELT_TYPES[et] then
    local ml = (et == "splitter") and 4 or 2
    for li = 1, ml do
      pcall(function()
        local line = ent.get_transport_line(li)
        if line and line.valid and #line > 0 then
          cnt = cnt + (line.get_item_count(item_name) or 0)
        end
      end)
    end
  elseif et == "container" or et == "logistic-container" then
    pcall(function()
      local inv = ent.get_inventory(defines.inventory.chest)
      if inv and inv.valid then cnt = inv.get_item_count(item_name) or 0 end
    end)
  elseif et == "assembling-machine" or et == "furnace" or et == "rocket-silo" then
    pcall(function()
      local inv = ent.get_output_inventory()
      if inv and inv.valid then cnt = inv.get_item_count(item_name) or 0 end
    end)
  end
  return cnt
end

local function _inserter_allows_item(ins, item_name)
  if not ins or not ins.valid or not item_name then return true end
  local allowed = true
  pcall(function()
    local fcount = ins.filter_slot_count or 0
    if ins.use_filters and fcount > 0 then
      local mode = ins.inserter_filter_mode or "whitelist"
      local matched = false
      for i = 1, fcount do
        local f = ins.get_filter(i)
        if f then
          local fn = (type(f) == "table") and f.name or f
          if fn == item_name then matched = true break end
        end
      end
      if mode == "blacklist" then
        allowed = not matched
      else
        allowed = matched
      end
    end
  end)
  return allowed
end

local function _inserter_fault_reason(ins)
  if not ins or not ins.valid then return nil end
  local st = ins.status
  if st == defines.entity_status.no_power or st == defines.entity_status.low_power then
    return "unpowered"
  elseif st == defines.entity_status.no_fuel then
    return "no_fuel"
  elseif st == defines.entity_status.disabled_by_control_behavior then
    return "circuit_disabled"
  elseif st == defines.entity_status.disabled_by_logistic_network then
    return "logistic_disabled"
  end
  local no_net = false
  pcall(function()
    if ins.prototype and ins.prototype.electric_energy_source_prototype ~= nil and ins.electric_network_id == nil then
      no_net = true
    end
  end)
  if no_net then return "unpowered" end
  return nil
end

-- Check if a clean (non-mixed) belt carrying `items_map` is legitimately consumed by ANY other
-- own-force machine along the same belt run (bounded 24-hop downstream + upstream BFS).
-- Prevents false `belt_contamination` reports when a stalled machine sits next to a clean shared bus!
local function _belt_items_used_by_other_consumer(surface, force, start_belt, self_ent, items_map)
  if not start_belt or not start_belt.valid or not items_map or not next(items_map) then return false end
  local remaining = {}
  local rem_count = 0
  for k, _ in pairs(items_map) do remaining[k] = true; rem_count = rem_count + 1 end
  if rem_count == 0 then return false end

  local found_all = false
  pcall(function()
    local function check_belt_consumers(b)
      local bp = b.position
      local nearby = surface.find_entities_filtered({
        force = force,
        type = "inserter",
        area = { { bp.x - 2.6, bp.y - 2.6 }, { bp.x + 2.6, bp.y + 2.6 } },
      })
      for _, ins in ipairs(nearby) do
        if ins.valid and ins.pickup_target == b then
          local dt = ins.drop_target
          if dt and dt.valid and dt ~= self_ent and dt.force == force then
            local dty = dt.type
            if dty == "assembling-machine" or dty == "rocket-silo" or dty == "furnace" then
              local rec = dt.get_recipe()
              if not rec and dty == "furnace" then
                local pr = dt.previous_recipe
                if pr then rec = (type(pr) == "table" and pr.name) and ((type(pr.name) == "table") and pr.name or prototypes.recipe[pr.name]) or pr end
              end
              if rec and rec.ingredients then
                for _, ing in pairs(rec.ingredients) do
                  if (ing.type or "item") == "item" and remaining[ing.name] then
                    remaining[ing.name] = nil
                    rem_count = rem_count - 1
                  end
                end
              end
              if dt.burner then
                for iname, _ in pairs(remaining) do
                  local ip = prototypes.item[iname]
                  if ip and (ip.fuel_value or 0) > 0 then remaining[iname] = nil; rem_count = rem_count - 1 end
                end
              end
            elseif dty == "lab" then
              for _, nm in pairs(dt.prototype.lab_inputs or {}) do
                if remaining[nm] then remaining[nm] = nil; rem_count = rem_count - 1 end
              end
            elseif dty == "boiler" or dty == "reactor" then
              for iname, _ in pairs(remaining) do
                local ip = prototypes.item[iname]
                if ip and (ip.fuel_value or 0) > 0 then remaining[iname] = nil; rem_count = rem_count - 1 end
              end
            elseif dty == "ammo-turret" then
              for iname, _ in pairs(remaining) do
                local ip = prototypes.item[iname]
                if ip and ip.type == "ammo" then remaining[iname] = nil; rem_count = rem_count - 1 end
              end
            end
            if rem_count <= 0 then return true end
          end
        end
      end
      return rem_count <= 0
    end

    local vis = {}
    local q = { start_belt }
    local qh = 1
    vis[start_belt.unit_number or tostring(start_belt.position.x) .. "," .. tostring(start_belt.position.y)] = true
    while qh <= #q and qh <= 24 do
      local cur = q[qh]; qh = qh + 1
      if cur and cur.valid then
        if check_belt_consumers(cur) then found_all = true; return end
        local nbs = {}
        local bn = cur.belt_neighbours
        if bn then
          for _, ne in ipairs(bn.outputs or {}) do if ne and ne.valid then nbs[#nbs + 1] = ne end end
          for _, ne in ipairs(bn.inputs or {}) do if ne and ne.valid then nbs[#nbs + 1] = ne end end
        end
        if cur.type == "underground-belt" then
          local un = cur.underground_belt_neighbour
          if un and un.valid then nbs[#nbs + 1] = un end
        end
        for _, ne in ipairs(nbs) do
          local nk = ne.unit_number or tostring(ne.position.x) .. "," .. tostring(ne.position.y)
          if not vis[nk] then vis[nk] = true; q[#q + 1] = ne end
        end
      end
    end
  end)
  return found_all
end

-- Zero-cheat charted-only search for the nearest belt, chest, or producer carrying/making `item_name`
-- within `radius` tiles (default 30, max 48). Used as a `nearest_source` hint on `no_feed_connected`.
function MCP.find_nearest_item_source(surface, force, pos, item_name, radius, fair, exclude_unit)
  if not surface or not force or not pos or not item_name then return nil end
  local r = math.max(2, math.min(48, tonumber(radius) or 30))
  local best = nil
  local best_score = 1e9
  pcall(function()
    local ents = surface.find_entities_filtered({
      force = force,
      position = pos,
      radius = r,
      type = { "transport-belt", "underground-belt", "splitter", "container", "logistic-container", "assembling-machine", "furnace", "rocket-silo", "mining-drill" },
    })
    for i = 1, #ents do
      local ent = ents[i]
      if ent.valid and ent.unit_number ~= exclude_unit and (not fair or MCP.can_see(surface, force, ent)) then
        local dx = ent.position.x - pos.x
        local dy = ent.position.y - pos.y
        local dist = math.sqrt(dx * dx + dy * dy)
        if dist < best_score + 3.0 then
          local et = ent.type
          local kind, cnt = nil, nil
          if _INSERTER_BELT_TYPES[et] then
            local c = _entity_item_count(ent, item_name)
            if c > 0 then kind = "belt"; cnt = c end
          elseif et == "container" or et == "logistic-container" then
            local c = _entity_item_count(ent, item_name)
            if c > 0 then kind = "chest"; cnt = c end
          else
            if _entity_produces_item(ent, item_name) then
              kind = "producer"
              local c = _entity_item_count(ent, item_name)
              if c > 0 then cnt = c end
            end
          end
          if kind then
            local score = dist + ((kind == "producer") and 2.5 or 0)
            if score < best_score then
              best_score = score
              best = {
                kind = kind,
                name = ent.name,
                unit_number = ent.unit_number,
                position = P(ent.position),
                distance = MCP.round(dist, 1),
                count = cnt,
              }
            end
          end
        end
      end
    end
  end)
  return best
end

-- Exact per-ingredient feed root-cause classifier for any stalled machine (read-only, zero-cheat):
-- Classifies each missing ingredient into one of 4 canonical `feed_status` values:
--   - `same_lane_contamination`: foreign item physically shares/blocks the ingredient's lane (or dedicated garbage belt)
--   - `inserter_misoriented_or_unpowered`: inserter touches a source carrying the item, but is unpowered/filtered/reversed/misoriented
--   - `empty_supply_lane`: connected belt/chest/producer supplies this ingredient (seen locally or upstream) but ran dry
--   - `no_feed_connected`: zero connected inserters/belts/chests/pipes carry or trace upstream to this ingredient (+ nearest_source hint)
function MCP.diagnose_machine_feeds(surface, force, e, opts)
  if not surface or not force or not e or not e.valid then return nil end
  if e.type ~= "assembling-machine" and e.type ~= "rocket-silo" and e.type ~= "furnace" and e.type ~= "lab" then return nil end
  opts = opts or {}
  local trace_upstream = (opts.trace_upstream ~= false)
  local include_nearest = (opts.include_nearest_source ~= false)
  local nearest_r = tonumber(opts.nearest_source_radius) or 30
  local fair = (opts.fair == true)
  local out = nil

  pcall(function()
    local rec = nil
    local accepted = {}
    local recipe_products = {}
    local missing_items = {}
    local missing_fluids = {}
    local in_inv = nil

    if e.type == "lab" then
      pcall(function() in_inv = e.get_inventory(defines.inventory.lab_input) end)
      pcall(function()
        for _, nm in pairs(e.prototype.lab_inputs or {}) do accepted[nm] = true end
      end)
      local cr = force.current_research
      if cr and cr.research_unit_ingredients then
        for _, ing in pairs(cr.research_unit_ingredients) do
          if ing and ing.name then
            accepted[ing.name] = true
            local cur = (in_inv and in_inv.valid) and in_inv.get_item_count(ing.name) or 0
            if cur <= 0 then
              missing_items[#missing_items + 1] = { name = ing.name, required = ing.amount or 1, have = 0 }
            end
          end
        end
      end
      if not next(accepted) then return end
    else
      pcall(function() rec = e.get_recipe() end)
      if not rec and e.type == "furnace" then
        pcall(function()
          local pr = e.previous_recipe
          if pr then
            if type(pr) == "table" and pr.name then
              rec = (type(pr.name) == "table") and pr.name or prototypes.recipe[pr.name]
            else
              rec = pr
            end
          end
        end)
      end
      pcall(function()
        if e.type == "furnace" and defines.inventory.furnace_source then
          in_inv = e.get_inventory(defines.inventory.furnace_source)
        elseif defines.inventory.crafter_input then
          in_inv = e.get_inventory(defines.inventory.crafter_input)
        elseif defines.inventory.assembling_machine_input then
          in_inv = e.get_inventory(defines.inventory.assembling_machine_input)
        end
      end)
      local fluid_have = {}
      pcall(function()
        for fi = 1, (e.fluids_count or 0) do
          local fl = e.get_fluid(fi)
          if fl and fl.name then fluid_have[fl.name] = (fluid_have[fl.name] or 0) + (fl.amount or 0) end
        end
      end)
      if rec and rec.products then
        for _, pr in pairs(rec.products) do
          if pr.name then recipe_products[pr.name] = true end
        end
      end
      if rec and rec.ingredients then
        for _, ing in pairs(rec.ingredients) do
          local itype = ing.type or "item"
          if itype == "item" and ing.name then
            accepted[ing.name] = true
            local cur = (in_inv and in_inv.valid) and (in_inv.get_item_count(ing.name) or 0) or 0
            if cur < (ing.amount or 1) then
              missing_items[#missing_items + 1] = { name = ing.name, required = ing.amount or 1, have = cur }
            end
          elseif itype == "fluid" and ing.name then
            local cur = fluid_have[ing.name] or 0
            if cur < (ing.amount or 1) then
              missing_fluids[#missing_fluids + 1] = { name = ing.name, required = ing.amount or 1, have = MCP.round(cur, 2) }
            end
          end
        end
        if #missing_items == 0 and #missing_fluids == 0 and e.type ~= "furnace" then return end
      elseif e.type ~= "furnace" then
        return
      end
    end

    local function is_fuel_item(iname)
      if not e.burner then return false end
      local ip = prototypes.item[iname]
      return (ip and (ip.fuel_value or 0) > 0) and true or false
    end

    local bb = e.bounding_box
    local belt_items = {}
    local contam = {}
    local contam_by_belt = {}
    local has_recipe_known = next(accepted) ~= nil

    local in_inserters = {}
    local other_inserters = {}
    local belt_tls = {}
    local belt_mixed_bad = {}
    local belt_fuel_flooded = {}
    local belt_unexp = {}

    if bb then
      local ins_list = surface.find_entities_filtered({
        force = force,
        type = "inserter",
        area = {
          { bb.left_top.x - 2.5, bb.left_top.y - 2.5 },
          { bb.right_bottom.x + 2.5, bb.right_bottom.y + 2.5 },
        },
      })
      for _, ins in ipairs(ins_list) do
        if ins.valid then
          if ins.drop_target == e then
            in_inserters[#in_inserters + 1] = ins
          else
            other_inserters[#other_inserters + 1] = ins
          end
        end
      end

      for _, ins in ipairs(in_inserters) do
        local pt = ins.pickup_target
        if pt and pt.valid and _INSERTER_BELT_TYPES[pt.type] then
          local bk = pt.unit_number or tostring(pt.position.x) .. "," .. tostring(pt.position.y)
          if not belt_tls[bk] then
            local tl = MCP.read_transport_lines(pt) or {}
            belt_tls[bk] = tl
            if tl.total_items and next(tl.total_items) then
              local unexpected = {}
              local has_needed = false
              local has_non_fuel = false
              for iname, cnt in pairs(tl.total_items) do
                belt_items[iname] = (belt_items[iname] or 0) + cnt
                local fuel = is_fuel_item(iname)
                if not fuel then has_non_fuel = true end
                if has_recipe_known then
                  if accepted[iname] then
                    has_needed = true
                  elseif not fuel then
                    unexpected[iname] = cnt
                  end
                end
              end

              local mixed_bad_lanes = {}
              if tl.mixed_lanes and tl.lines then
                for _, lidx in ipairs(tl.mixed_lanes) do
                  local lmap = tl.lines[tostring(lidx)]
                  if lmap then
                    local has_unexp_on_lane = false
                    for iname, cnt in pairs(lmap) do
                      if has_recipe_known then
                        if not accepted[iname] and not is_fuel_item(iname) then
                          has_unexp_on_lane = true
                          unexpected[iname] = unexpected[iname] or cnt
                        end
                      else
                        has_unexp_on_lane = true
                        if not is_fuel_item(iname) then unexpected[iname] = unexpected[iname] or cnt end
                      end
                    end
                    if has_unexp_on_lane then mixed_bad_lanes[#mixed_bad_lanes + 1] = lidx end
                  end
                end
              end
              belt_mixed_bad[bk] = mixed_bad_lanes
              belt_unexp[bk] = unexpected

              local fuel_flooded = false
              if e.type == "furnace" and e.burner and not has_non_fuel and tl.lines then
                local fuel_lanes = 0
                for _, lmap in pairs(tl.lines) do
                  if lmap and next(lmap) then
                    for iname, _ in pairs(lmap) do
                      if is_fuel_item(iname) then fuel_lanes = fuel_lanes + 1; break end
                    end
                  end
                end
                if fuel_lanes >= 2 then
                  fuel_flooded = true
                  for iname, cnt in pairs(tl.total_items) do unexpected[iname] = cnt end
                end
              end
              belt_fuel_flooded[bk] = fuel_flooded

              local lab_foreign = (e.type == "lab" and next(unexpected) ~= nil)
              local dedicated_foreign = false
              local ins_holding_accepted = false
              pcall(function()
                local hs = ins.held_stack
                if hs and hs.valid_for_read and accepted[hs.name] then ins_holding_accepted = true end
              end)
              if has_recipe_known and (not has_needed) and (not ins_holding_accepted) and next(unexpected) ~= nil and #mixed_bad_lanes == 0 and (not fuel_flooded) and (not lab_foreign) then
                local is_clean_dual_empty = false
                if (pt.type == "transport-belt" or pt.type == "underground-belt") and tl.lines then
                  local l1_has = (tl.lines["1"] ~= nil and next(tl.lines["1"]) ~= nil)
                  local l2_has = (tl.lines["2"] ~= nil and next(tl.lines["2"]) ~= nil)
                  if l1_has ~= l2_has then
                    local t_acc = MCP.trace_belt_upstream(surface, force, pt, accepted, 36)
                    if t_acc and (t_acc.carrying_belts or 0) > 0 then
                      is_clean_dual_empty = true
                    elseif t_acc and type(t_acc.suspected_sources) == "table" then
                      for _, src in ipairs(t_acc.suspected_sources) do
                        if (src.kind == "splitter" and src.filter and accepted[src.filter])
                          or (src.kind == "mining-drill" and src.mining_resource and accepted[src.mining_resource])
                          or (src.kind == "inserter" and src.held_item and accepted[src.held_item])
                        then
                          is_clean_dual_empty = true
                          break
                        elseif src.kind == "inserter" and type(src.pickup_products) == "table" then
                          for _, pp in ipairs(src.pickup_products) do
                            if accepted[pp] then is_clean_dual_empty = true; break end
                          end
                          if is_clean_dual_empty then break end
                        end
                      end
                    end
                  end
                end
                if (not is_clean_dual_empty) and (not _belt_items_used_by_other_consumer(surface, force, pt, e, unexpected)) then
                  dedicated_foreign = true
                end
              end

              local is_contam = dedicated_foreign or (#mixed_bad_lanes > 0) or fuel_flooded or lab_foreign
              if is_contam then
                local c_entry = {
                  belt_name = pt.name,
                  belt_unit_number = pt.unit_number,
                  belt_position = P(pt.position),
                  unexpected_items = unexpected,
                  mixed_lanes = (#mixed_bad_lanes > 0) and MCP.arr(mixed_bad_lanes) or nil,
                  fuel_flooded_both_lanes = fuel_flooded or nil,
                  dedicated_wrong_belt = dedicated_foreign or nil,
                }
                if trace_upstream then
                  local tr = MCP.trace_belt_upstream(surface, force, pt, unexpected, 28)
                  if tr and tr.suspected_sources then
                    c_entry.upstream_sources = tr.suspected_sources
                  end
                end
                contam[#contam + 1] = c_entry
                contam_by_belt[bk] = c_entry
              end
            end
          end
        end
      end
    end

    local upstream_cache = {}
    local function get_upstream(pt)
      local bk = pt.unit_number or tostring(pt.position.x) .. "," .. tostring(pt.position.y)
      if upstream_cache[bk] ~= nil then
        return upstream_cache[bk] or nil
      end
      local tr = MCP.trace_belt_upstream(surface, force, pt, nil, 36)
      upstream_cache[bk] = tr or false
      return tr
    end

    local function upstream_carries_item(pt, iname)
      local tr = get_upstream(pt)
      if not tr then return false, nil end
      if type(tr.suspected_sources) == "table" then
        for _, src in ipairs(tr.suspected_sources) do
          if src.kind == "splitter" and (src.filter == iname or (src.items_seen and src.items_seen[iname])) then
            return true, tr
          elseif src.kind == "mining-drill" and src.mining_resource == iname then
            return true, tr
          elseif src.kind == "inserter" then
            if src.held_item == iname then return true, tr end
            if type(src.pickup_products) == "table" then
              for _, pp in ipairs(src.pickup_products) do
                if pp == iname then return true, tr end
              end
            elseif src.pickup_recipe == iname then
              return true, tr
            end
          end
        end
      end
      local has_on_belt = false
      pcall(function()
        local t2 = MCP.trace_belt_upstream(surface, force, pt, { iname }, 36)
        if t2 and (t2.carrying_belts or 0) > 0 then has_on_belt = true end
      end)
      if has_on_belt then return true, tr end
      return false, tr
    end

    local ingredient_feeds = {}
    local status_rank = {
      same_lane_contamination = 1,
      inserter_misoriented_or_unpowered = 2,
      no_feed_connected = 3,
      empty_supply_lane = 4,
    }
    local primary_status = nil
    local primary_rank = 99

    for _, mi in ipairs(missing_items) do
      local iname = mi.name
      local feed_status = nil
      local detail = {}

      local has_healthy_source = false
      local faulted_ins = nil
      local contam_match = nil
      local empty_belt_supply = nil
      local empty_nonbelt_supply = nil
      local any_empty_lane_belt = nil

      for _, ins in ipairs(in_inserters) do
        local pt = ins.pickup_target
        local fault = _inserter_fault_reason(ins)
        local filter_ok = _inserter_allows_item(ins, iname)
        local hs_match = false
        pcall(function()
          local hs = ins.held_stack
          if hs and hs.valid_for_read and hs.name == iname then hs_match = true end
        end)

        if pt and pt.valid then
          if _INSERTER_BELT_TYPES[pt.type] then
            local bk = pt.unit_number or tostring(pt.position.x) .. "," .. tostring(pt.position.y)
            local tl = belt_tls[bk] or {}
            local local_cnt = (tl.total_items and tl.total_items[iname]) or 0
            local c_entry = contam_by_belt[bk]
            if c_entry then
              if c_entry.mixed_lanes or c_entry.fuel_flooded_both_lanes or e.type == "lab" or c_entry.dedicated_wrong_belt then
                contam_match = contam_match or c_entry
              end
            end
            if local_cnt > 0 or hs_match then
              if fault or not filter_ok then
                faulted_ins = faulted_ins or {
                  unit_number = ins.unit_number,
                  name = ins.name,
                  position = P(ins.position),
                  reason = fault or "wrong_filter",
                }
              else
                has_healthy_source = true
              end
            else
              local up_has, up_tr = upstream_carries_item(pt, iname)
              if up_has then
                if fault or not filter_ok then
                  faulted_ins = faulted_ins or {
                    unit_number = ins.unit_number,
                    name = ins.name,
                    position = P(ins.position),
                    reason = fault or "wrong_filter",
                  }
                else
                  empty_belt_supply = empty_belt_supply or {
                    belt_unit_number = pt.unit_number,
                    belt_position = P(pt.position),
                    unpaired_underground_outputs = up_tr and up_tr.unpaired_underground_outputs or nil,
                  }
                end
                if up_tr and up_tr.mixed_lane_belts and not contam_match then
                  contam_match = {
                    belt_name = up_tr.mixed_lane_belts[1].name,
                    belt_unit_number = up_tr.mixed_lane_belts[1].unit_number,
                    belt_position = up_tr.mixed_lane_belts[1].position,
                    mixed_lanes = up_tr.mixed_lane_belts[1].mixed_lanes,
                    unexpected_items = up_tr.mixed_lane_belts[1].items,
                    upstream_mixed = true,
                  }
                end
              elseif tl.total_items == nil or not next(tl.total_items) then
                local explicit_for_item = (ins.use_filters and filter_ok)
                if explicit_for_item or (up_tr and up_tr.unpaired_underground_outputs) then
                  any_empty_lane_belt = any_empty_lane_belt or {
                    belt_unit_number = pt.unit_number,
                    belt_position = P(pt.position),
                    unpaired_underground_outputs = up_tr and up_tr.unpaired_underground_outputs or nil,
                  }
                end
              end
            end
          else
            local cnt = _entity_item_count(pt, iname)
            local produces = _entity_produces_item(pt, iname)
            if cnt > 0 or hs_match then
              if fault or not filter_ok then
                faulted_ins = faulted_ins or {
                  unit_number = ins.unit_number,
                  name = ins.name,
                  position = P(ins.position),
                  reason = fault or "wrong_filter",
                }
              else
                has_healthy_source = true
              end
            elseif produces then
              if fault or not filter_ok then
                faulted_ins = faulted_ins or {
                  unit_number = ins.unit_number,
                  name = ins.name,
                  position = P(ins.position),
                  reason = fault or "wrong_filter",
                }
              else
                empty_nonbelt_supply = empty_nonbelt_supply or {
                  source_kind = "producer",
                  source_name = pt.name,
                  source_unit_number = pt.unit_number,
                  source_position = P(pt.position),
                }
              end
            elseif (pt.type == "container" or pt.type == "logistic-container") and ins.use_filters and filter_ok then
              empty_nonbelt_supply = empty_nonbelt_supply or {
                source_kind = "chest",
                source_name = pt.name,
                source_unit_number = pt.unit_number,
                source_position = P(pt.position),
              }
            end
          end
        end
      end

      if not has_healthy_source and not faulted_ins and not contam_match then
        for _, ins in ipairs(other_inserters) do
          if ins.valid then
            local ipos = ins.position
            if ins.pickup_target == e and not recipe_products[iname] then
              local dt = ins.drop_target
              if dt and dt.valid and (_entity_item_count(dt, iname) > 0 or _entity_produces_item(dt, iname)) then
                faulted_ins = {
                  unit_number = ins.unit_number,
                  name = ins.name,
                  position = P(ipos),
                  direction = MCP.dir(ins.direction),
                  reason = "reversed",
                }
                break
              end
            else
              local pt = ins.pickup_target
              if pt and pt.valid and pt ~= e and (_entity_item_count(pt, iname) > 0 or _entity_produces_item(pt, iname)) then
                local arm_reach = math.max(
                  math.abs(ins.drop_position.x - ipos.x),
                  math.abs(ins.drop_position.y - ipos.y),
                  1.0
                )
                local near_x = (ipos.x >= bb.left_top.x - arm_reach - 0.35 and ipos.x <= bb.right_bottom.x + arm_reach + 0.35)
                local near_y = (ipos.y >= bb.left_top.y - arm_reach - 0.35 and ipos.y <= bb.right_bottom.y + arm_reach + 0.35)
                local dt = ins.drop_target
                local busy_for_other = dt and dt.valid and dt ~= e and (dt.type == "assembling-machine" or dt.type == "furnace" or dt.type == "lab" or dt.type == "rocket-silo")
                if near_x and near_y and not busy_for_other then
                  faulted_ins = {
                    unit_number = ins.unit_number,
                    name = ins.name,
                    position = P(ipos),
                    direction = MCP.dir(ins.direction),
                    reason = _inserter_fault_reason(ins) or "misoriented",
                  }
                  break
                end
              end
            end
          end
        end
      end

      if contam_match and (not has_healthy_source or contam_match.mixed_lanes or contam_match.fuel_flooded_both_lanes or e.type == "lab") then
        feed_status = "same_lane_contamination"
        detail.contamination = contam_match
      elseif faulted_ins and not has_healthy_source then
        feed_status = "inserter_misoriented_or_unpowered"
        detail.inserter_issue = faulted_ins
      elseif has_healthy_source or empty_belt_supply or empty_nonbelt_supply or any_empty_lane_belt then
        feed_status = "empty_supply_lane"
        if empty_belt_supply then detail.belt = empty_belt_supply
        elseif any_empty_lane_belt then detail.belt = any_empty_lane_belt
        elseif empty_nonbelt_supply then detail.source = empty_nonbelt_supply end
      else
        feed_status = "no_feed_connected"
        if include_nearest then
          detail.nearest_source = MCP.find_nearest_item_source(surface, force, e.position, iname, nearest_r, fair, e.unit_number)
        end
      end

      local frow = {
        item = iname,
        type = "item",
        required = mi.required,
        have = mi.have,
        feed_status = feed_status,
        nearest_source = detail.nearest_source,
        inserter_issue = detail.inserter_issue,
        contamination = detail.contamination,
        belt = detail.belt,
        source = detail.source,
      }
      ingredient_feeds[#ingredient_feeds + 1] = frow
      local rk = status_rank[feed_status] or 50
      if rk < primary_rank then
        primary_rank = rk
        primary_status = feed_status
      end
    end

    if #missing_fluids > 0 then
      local _, fd = MCP.read_fluids(surface, force, e, true)
      local f_disconnected = (fd and fd.likely_cause == "disconnected_no_pipe_attached")
      for _, mf in ipairs(missing_fluids) do
        local fs = f_disconnected and "no_feed_connected" or "empty_supply_lane"
        ingredient_feeds[#ingredient_feeds + 1] = {
          item = mf.name,
          type = "fluid",
          required = mf.required,
          have = mf.have,
          feed_status = fs,
          fluid_cause = fd and (fd.sub_cause or fd.likely_cause) or nil,
          hint = fd and fd.hint or nil,
        }
        local rk = status_rank[fs] or 50
        if rk < primary_rank then
          primary_rank = rk
          primary_status = fs
        end
      end
    end

    local missing_names = {}
    for _, mi in ipairs(missing_items) do missing_names[#missing_names + 1] = mi.name end
    for _, mf in ipairs(missing_fluids) do missing_names[#missing_names + 1] = mf.name end

    if #missing_names == 0 and not next(belt_items) and #contam == 0 then return end
    out = {
      recipe = rec and rec.name or (e.type == "lab" and force.current_research and force.current_research.name or nil),
      missing_ingredients = (#missing_names > 0) and MCP.arr(missing_names) or nil,
      ingredient_feeds = (#ingredient_feeds > 0) and MCP.arr(ingredient_feeds) or nil,
      primary_feed_status = primary_status,
      input_belt_items = next(belt_items) and belt_items or nil,
      contaminated_belts = (#contam > 0) and MCP.arr(contam) or nil,
    }
  end)
  return out
end

-- Backward-compatible wrapper used by factory_health_check / diagnose_product.
function MCP.diagnose_starved_machine(surface, force, e, trace_upstream)
  return MCP.diagnose_machine_feeds(surface, force, e, {
    trace_upstream = trace_upstream == true,
    include_nearest_source = false,
  })
end

-- Universal downstream output-blockage inspector for ANY backed-up producer (full_output / waiting_for_space).
-- Finds outgoing inserters, checks hand jams, and traces downstream belts (including paired undergrounds)
-- to pinpoint exact terminals, unpaired underground inputs, or lane contamination blocking delivery.
function MCP.inspect_output_blockage(surface, force, producer, product_name, max_steps)
  if not surface or not force or not producer or not producer.valid then return nil end
  local out = nil
  pcall(function()
    local bb = producer.bounding_box
    if not bb then return end
    local ins_list = surface.find_entities_filtered({
      force = force,
      type = "inserter",
      area = {
        { bb.left_top.x - 2.5, bb.left_top.y - 2.5 },
        { bb.right_bottom.x + 2.5, bb.right_bottom.y + 2.5 },
      },
    })
    local out_belt = nil
    local jammed = nil
    local has_output_inserter = false
    for _, ins in ipairs(ins_list) do
      if ins.valid and ins.pickup_target == producer then
        has_output_inserter = true
        if not jammed then
          local j = MCP.inspect_inserter_jam(ins)
          if j then
            jammed = {
              unit_number = ins.unit_number,
              name = ins.name,
              position = P(ins.position),
              reason = j.reason,
              held_item = j.held_item,
              blocking_belt_items = j.blocking_belt_items,
              hint = j.hint,
            }
          end
        end
        local dt = ins.drop_target
        if not out_belt and dt and dt.valid and _INSERTER_BELT_TYPES[dt.type] then
          out_belt = dt
        end
      end
    end
    local ds = nil
    if out_belt then
      ds = MCP.trace_belt_downstream(surface, force, out_belt, nil, max_steps or 64)
    end
    out = {
      producer_unit_number = producer.unit_number,
      producer_name = producer.name,
      producer_position = P(producer.position),
      product = product_name,
      has_output_inserter = has_output_inserter,
      output_belt = out_belt and {
        unit_number = out_belt.unit_number,
        name = out_belt.name,
        position = P(out_belt.position),
        direction = MCP.dir(out_belt.direction),
      } or nil,
      jammed_output_inserter = jammed,
      downstream_trace = ds,
    }
  end)
  return out
end

-- Diagnose non-entity placement failures (offshore-pump shoreline, drill off-ore, unbuildable tile)
-- Strictly fair-play: only inspects charted tiles when fair=true.
function MCP.diagnose_placement_failure(surface, force, proto, x, y, dir, blocked_by, fair)
  if not proto or (blocked_by and #blocked_by > 0) then return nil end
  local diag = {}
  pcall(function()
    local tx, ty = math.floor(x), math.floor(y)
    local tile = surface.get_tile(tx, ty)
    local tname = (tile and tile.valid) and tile.name or nil
    if tname then diag.tile = tname end

    if proto.type == "offshore-pump" then
      diag.failure_detail = "invalid_shore_tile"
      local wnames = {}
      for _, wn in ipairs({ "water", "deepwater", "water-shallow", "water-mud", "water-green", "deepwater-green" }) do
        if prototypes.tile[wn] then wnames[#wnames + 1] = wn end
      end
      local cands = {}
      if #wnames > 0 then
        local wtiles = surface.find_tiles_filtered({
          area = { { tx - 9, ty - 9 }, { tx + 9, ty + 9 } },
          name = wnames,
        })
        local tested = {}
        local try_dirs = { defines.direction.north, defines.direction.east, defines.direction.south, defines.direction.west }
        local offs = { { 0, 0 }, { 0, -1 }, { 1, 0 }, { 0, 1 }, { -1, 0 } }
        for i = 1, #wtiles do
          local wp = wtiles[i].position
          for _, off in ipairs(offs) do
            local cx, cy = wp.x + off[1], wp.y + off[2]
            local key = cx .. "," .. cy
            if not tested[key] then
              tested[key] = true
              local px, py = cx + 0.5, cy + 0.5
              local dist2 = (px - x) * (px - x) + (py - y) * (py - y)
              if dist2 <= 81 and (not fair or MCP.is_charted(surface, force, px, py)) then
                for _, d in ipairs(try_dirs) do
                  if surface.can_place_entity({
                    name = proto.name,
                    position = { px, py },
                    direction = d,
                    force = force,
                    build_check_type = defines.build_check_type.manual,
                  }) then
                    cands[#cands + 1] = {
                      position = { x = px, y = py },
                      direction = MCP.dir(d),
                      distance = round(math.sqrt(dist2), 2),
                      _d2 = dist2,
                    }
                    break
                  end
                end
              end
            end
          end
        end
        table.sort(cands, function(a, b) return a._d2 < b._d2 end)
      end
      local top = {}
      for i = 1, math.min(#cands, 5) do
        local c = cands[i]
        c._d2 = nil
        top[i] = c
      end
      if #top > 0 then
        diag.valid_shore_candidates = MCP.arr(top)
        local c0 = top[1]
        diag.hint = string.format(
          "Invalid shoreline tile/direction for %s (tile='%s'). Nearest valid shore candidate: x=%.1f, y=%.1f, direction='%s' (dist=%.1f); see valid_shore_candidates or call find_build_site(mode='offshore_pump').",
          proto.name, tostring(tname or "unknown"), c0.position.x, c0.position.y, tostring(c0.direction), c0.distance
        )
      else
        diag.hint = string.format(
          "Invalid shoreline tile for %s (tile='%s') and no valid shore within 8 tiles. Call find_build_site(mode='offshore_pump', position={x=%.1f, y=%.1f}).",
          proto.name, tostring(tname or "unknown"), x, y
        )
      end
    elseif proto.type == "mining-drill" then
      local mrad = 0.99
      pcall(function()
        local r = proto.get_mining_drill_radius()
        if type(r) == "number" and r > 0 then mrad = r end
      end)
      local ores = surface.find_entities_filtered({
        area = { { x - mrad, y - mrad }, { x + mrad, y + mrad } },
        type = "resource",
      })
      if #ores == 0 then
        diag.failure_detail = "no_minable_resource_under_drill"
        diag.hint = "No minable resource under drill footprint; call find_build_site(mode='mining_drill', resource=...) for valid drill coordinates."
      end
    elseif tname and (tname:find("water") or tname:find("lava") or tname:find("oil%-ocean") or tname:find("out%-of%-map") or tname:find("empty%-space")) then
      diag.failure_detail = "unbuildable_tile"
      diag.hint = string.format("Tile '%s' at (%.1f, %.1f) cannot hold '%s'.", tname, x, y, proto.name)
    end
  end)
  if next(diag) == nil then return nil end
  return diag
end

-- Fair-play research science-pack gap diagnosis (own force labs, own production stats, own tech tree).
-- Fair-play helper: inspect which science pack types are currently present in own labs OR produced (>0/m).
function MCP.available_science_packs(surface, force)
  local present = {}
  local in_labs = {}
  local prod_1m = {}
  local lab_count = 0
  if not surface or not force then
    return { present = present, names = {}, in_labs = in_labs, prod_1m = prod_1m, lab_count = 0 }
  end
  pcall(function()
    local labs = surface.find_entities_filtered({ force = force, type = "lab" })
    lab_count = #labs
    for _, lab in ipairs(labs) do
      pcall(function()
        local inv = lab.get_inventory(defines.inventory.lab_input)
        if inv and inv.valid then
          for _, it in pairs(inv.get_contents()) do
            if it and it.name and (it.count or 0) > 0 then
              in_labs[it.name] = (in_labs[it.name] or 0) + it.count
              present[it.name] = true
            end
          end
        end
      end)
    end
    local stats = force.get_item_production_statistics(surface)
    local prec = defines.flow_precision_index.one_minute
    if stats then
      for iname, _ in pairs(stats.input_counts or {}) do
        local p = prototypes.item[iname]
        if p and p.type == "tool" then
          local rate = stats.get_flow_count({ name = iname, precision_index = prec, count = true, category = "input" }) or 0
          if rate > 0 then
            prod_1m[iname] = round(rate, 1)
            present[iname] = true
          end
        end
      end
    end
  end)
  local names = {}
  for pname, _ in pairs(present) do names[#names + 1] = pname end
  table.sort(names)
  return { present = present, names = names, in_labs = in_labs, prod_1m = prod_1m, lab_count = lab_count }
end

-- Fair-play helper: list ready non-trigger technologies whose required packs are all in `present`.
function MCP.researchable_with_packs(force, present, exclude_name, max_n)
  local ready = {}
  if not force or type(present) ~= "table" or next(present) == nil then return ready end
  pcall(function()
    for tname, t in pairs(force.technologies) do
      if tname ~= exclude_name and not t.researched and t.enabled then
        local is_trig = false
        pcall(function() is_trig = t.prototype.research_trigger ~= nil end)
        if not is_trig then
          local pre_ok = true
          for _, pre in pairs(t.prerequisites or {}) do
            if not pre.researched then pre_ok = false break end
          end
          if pre_ok then
            local ok_ing, ings = pcall(function() return t.research_unit_ingredients end)
            if ok_ing and ings and #ings > 0 then
              local all_present = true
              local packs = {}
              for _, ing in pairs(ings) do
                packs[#packs + 1] = ing.name
                if not present[ing.name] then all_present = false break end
              end
              if all_present then
                local cost = 100
                pcall(function() cost = t.research_unit_count or 100 end)
                ready[#ready + 1] = { name = tname, unit_count = cost, packs = MCP.arr(packs) }
              end
            end
          end
        end
      end
    end
    table.sort(ready, function(a, b)
      if a.unit_count ~= b.unit_count then return a.unit_count < b.unit_count end
      return a.name < b.name
    end)
  end)
  local cap = max_n or 8
  if #ready > cap then
    local trimmed = {}
    for i = 1, cap do trimmed[i] = ready[i] end
    return trimmed
  end
  return ready
end

-- Identifies which packs required by current_research are missing from labs / have 0 1m production,
-- and lists available technologies that can be researched immediately with currently available packs.
function MCP.diagnose_research_packs(surface, force)
  if not surface or not force then return nil end
  local cr = force.current_research
  if not cr then return nil end
  local out = nil
  pcall(function()
    local req = {}
    local req_set = {}
    for _, ing in pairs(cr.research_unit_ingredients or {}) do
      if ing and ing.name and not req_set[ing.name] then
        req_set[ing.name] = true
        req[#req + 1] = ing.name
      end
    end
    if #req == 0 then return end

    local in_labs = {}
    local present = {}
    local labs_missing_pack = {}
    for _, pname in ipairs(req) do labs_missing_pack[pname] = 0 end
    local lab_count = 0
    local active_labs = 0
    local stalled_labs = 0
    local missing_pack_labs = 0
    local ok_lab_st = {
      [defines.entity_status.working] = true,
      [defines.entity_status.normal] = true,
    }
    local labs = surface.find_entities_filtered({ force = force, type = "lab" })
    lab_count = #labs
    for _, lab in ipairs(labs) do
      local lst = lab.status
      if lst == nil or ok_lab_st[lst] then
        active_labs = active_labs + 1
      else
        stalled_labs = stalled_labs + 1
        if lst == defines.entity_status.missing_science_packs then
          missing_pack_labs = missing_pack_labs + 1
        end
      end
      local lab_has = {}
      pcall(function()
        local inv = lab.get_inventory(defines.inventory.lab_input)
        if inv and inv.valid then
          for _, it in pairs(inv.get_contents()) do
            if it and it.name and (it.count or 0) > 0 then
              in_labs[it.name] = (in_labs[it.name] or 0) + it.count
              present[it.name] = true
              lab_has[it.name] = true
            end
          end
        end
      end)
      for _, pname in ipairs(req) do
        if not lab_has[pname] then
          labs_missing_pack[pname] = (labs_missing_pack[pname] or 0) + 1
        end
      end
    end

    local prod_1m = {}
    pcall(function()
      local stats = force.get_item_production_statistics(surface)
      local prec = defines.flow_precision_index.one_minute
      if stats then
        for pname, _ in pairs(req_set) do
          local rate = stats.get_flow_count({ name = pname, precision_index = prec, count = true, category = "input" }) or 0
          prod_1m[pname] = round(rate, 1)
          if rate > 0 then present[pname] = true end
        end
        for iname, _ in pairs(stats.input_counts or {}) do
          if not prod_1m[iname] then
            local p = prototypes.item[iname]
            if p and p.type == "tool" then
              local rate = stats.get_flow_count({ name = iname, precision_index = prec, count = true, category = "input" }) or 0
              if rate > 0 then
                prod_1m[iname] = round(rate, 1)
                present[iname] = true
              end
            end
          end
        end
      end
    end)

    local in_labs_out = {}
    local missing_in_labs = {}
    local unproduced_missing = {}
    local bottleneck_packs = {}
    for _, pname in ipairs(req) do
      local cnt = in_labs[pname] or 0
      in_labs_out[pname] = cnt
      if prod_1m[pname] == nil then prod_1m[pname] = 0 end
      if cnt <= 0 then
        missing_in_labs[#missing_in_labs + 1] = pname
        if (prod_1m[pname] or 0) <= 0 then
          unproduced_missing[#unproduced_missing + 1] = pname
        end
      end
      local lmiss = labs_missing_pack[pname] or 0
      if lmiss > 0 then
        bottleneck_packs[#bottleneck_packs + 1] = {
          name = pname,
          labs_missing = lmiss,
          total_labs = lab_count,
          in_labs = cnt,
          prod_1m = prod_1m[pname] or 0,
        }
      end
    end
    table.sort(bottleneck_packs, function(a, b)
      if a.labs_missing ~= b.labs_missing then return a.labs_missing > b.labs_missing end
      if a.prod_1m ~= b.prod_1m then return a.prod_1m < b.prod_1m end
      return a.name < b.name
    end)
    for pname, cnt in pairs(in_labs) do
      if in_labs_out[pname] == nil then in_labs_out[pname] = cnt end
    end
    local active_lab_ratio = (lab_count > 0) and round(active_labs / lab_count, 3) or nil
    local lab_utilization_degraded = (lab_count >= 2 and active_lab_ratio ~= nil and active_lab_ratio < 0.5 and #bottleneck_packs > 0)
      or (lab_count == 1 and missing_pack_labs >= 1 and #bottleneck_packs > 0)

    local ready = {}
    if #unproduced_missing > 0 and next(present) ~= nil then
      for tname, t in pairs(force.technologies) do
        if tname ~= cr.name and not t.researched and t.enabled then
          local pre_ok = true
          for _, pre in pairs(t.prerequisites or {}) do
            if not pre.researched then pre_ok = false break end
          end
          if pre_ok then
            local ok_ing, ings = pcall(function() return t.research_unit_ingredients end)
            if ok_ing and ings and #ings > 0 then
              local all_present = true
              local packs = {}
              for _, ing in pairs(ings) do
                packs[#packs + 1] = ing.name
                if not present[ing.name] then all_present = false break end
              end
              if all_present then
                local cost = 100
                pcall(function() cost = t.research_unit_count or 100 end)
                ready[#ready + 1] = { name = tname, unit_count = cost, packs = MCP.arr(packs) }
              end
            end
          end
        end
      end
      table.sort(ready, function(a, b)
        if a.unit_count ~= b.unit_count then return a.unit_count < b.unit_count end
        return a.name < b.name
      end)
    end
    local ready_top = {}
    local ready_names = {}
    for i = 1, math.min(#ready, 6) do
      ready_top[i] = ready[i]
      ready_names[i] = ready[i].name
    end

    local alt_without_bottleneck = nil
    local alt_names = {}
    if lab_utilization_degraded and #bottleneck_packs > 0 then
      local severe_bn = {}
      local half_labs = math.max(1, math.ceil(lab_count * 0.5))
      for _, bp in ipairs(bottleneck_packs) do
        if (bp.labs_missing or 0) >= half_labs then
          severe_bn[bp.name] = true
        end
      end
      if next(severe_bn) == nil then
        severe_bn[bottleneck_packs[1].name] = true
      end
      local healthy_present = {}
      for pname, ok_p in pairs(present) do
        if ok_p and not severe_bn[pname] then
          healthy_present[pname] = true
        end
      end
      alt_without_bottleneck = MCP.researchable_with_packs(force, healthy_present, cr.name, 6)
      for i = 1, math.min(#alt_without_bottleneck, 3) do
        alt_names[i] = alt_without_bottleneck[i].name
      end
    end

    local hint = nil
    if #unproduced_missing > 0 then
      local have = {}
      for pname, _ in pairs(present) do have[#have + 1] = pname end
      table.sort(have)
      if #ready_names > 0 then
        hint = string.format(
          "Current research '%s' is blocked on missing pack(s): %s (0 in labs, 0/min). Currently available pack(s): %s -> switch to a ready tech (%s) or automate %s.",
          cr.name,
          table.concat(unproduced_missing, ", "),
          (#have > 0) and table.concat(have, ", ") or "none",
          table.concat(ready_names, ", "),
          table.concat(unproduced_missing, ", ")
        )
      else
        hint = string.format(
          "Current research '%s' needs %s (0 in labs, 0/min) -> produce or load %s into labs.",
          cr.name,
          table.concat(unproduced_missing, ", "),
          table.concat(unproduced_missing, ", ")
        )
      end
    elseif #missing_in_labs > 0 then
      hint = string.format(
        "Current research '%s' is missing %s in labs (production active) -> deliver or belt %s to labs.",
        cr.name,
        table.concat(missing_in_labs, ", "),
        table.concat(missing_in_labs, ", ")
      )
    elseif lab_utilization_degraded and #bottleneck_packs > 0 then
      local bparts = {}
      for i = 1, math.min(#bottleneck_packs, 3) do
        local bp = bottleneck_packs[i]
        bparts[#bparts + 1] = string.format("%s (missing in %d/%d labs, %.1f/m)", bp.name, bp.labs_missing, bp.total_labs, bp.prod_1m)
      end
      local top_pack = bottleneck_packs[1].name
      if #alt_names > 0 then
        hint = string.format(
          "Research degraded: only %d/%d labs (%.0f%%) active for '%s' — bottleneck pack(s): %s -> switch immediately to non-bottleneck tech (%s) OR scale '%s' via diagnose_product('%s')!",
          active_labs, lab_count, (active_lab_ratio or 0) * 100, cr.name,
          table.concat(bparts, ", "), table.concat(alt_names, ", "), top_pack, top_pack
        )
      else
        hint = string.format(
          "Research degraded: only %d/%d labs (%.0f%%) active for '%s' — bottleneck pack(s): %s (0 alternative unlocked techs exist without '%s'!) -> MUST expand '%s' production now via diagnose_product('%s') / trace_item_flow('%s')!",
          active_labs, lab_count, (active_lab_ratio or 0) * 100, cr.name,
          table.concat(bparts, ", "), top_pack, top_pack, top_pack, top_pack
        )
      end
    end

    out = {
      technology = cr.name,
      lab_count = lab_count,
      active_labs = active_labs,
      stalled_labs = stalled_labs,
      active_lab_ratio = active_lab_ratio,
      lab_utilization_degraded = lab_utilization_degraded or nil,
      required_packs = MCP.arr(req),
      in_labs = in_labs_out,
      prod_1m = prod_1m,
      missing_in_labs = MCP.arr(missing_in_labs),
      unproduced_missing_packs = MCP.arr(unproduced_missing),
      bottleneck_packs = (#bottleneck_packs > 0) and MCP.arr(bottleneck_packs) or nil,
      alternative_techs_without_bottleneck = alt_without_bottleneck and MCP.arr(alt_without_bottleneck) or nil,
      researchable_now = MCP.arr(ready_top),
      hint = hint,
    }
  end)
  return out
end

-- Factorio 2.0/2.1 underground pipe orientation & pairing helper.
-- In Factorio, a `pipe-to-ground`'s `direction` is the ABOVE-GROUND pipe port;
-- the underground tunnel extends in the OPPOSITE direction `(direction + 8) % 16`.
local _UG_DIR_VEC = {
  [0]  = { dx = 0,  dy = -1 }, -- north
  [4]  = { dx = 1,  dy = 0  }, -- east
  [8]  = { dx = 0,  dy = 1  }, -- south
  [12] = { dx = -1, dy = 0  }, -- west
}

function MCP.underground_pipe_proto_info(proto)
  local max_dist = 10
  local normal_dir = 0
  local ug_dir = 8
  pcall(function()
    local fbs = proto and proto.fluidbox_prototypes
    local fb = fbs and fbs[1]
    if fb and fb.pipe_connections then
      for _, pc in ipairs(fb.pipe_connections) do
        if pc.connection_type == "underground" then
          if type(pc.max_underground_distance) == "number" and pc.max_underground_distance > 0 then
            max_dist = pc.max_underground_distance
          end
          if type(pc.direction) == "number" then ug_dir = pc.direction end
        elseif pc.connection_type == "normal" then
          if type(pc.direction) == "number" then normal_dir = pc.direction end
        end
      end
    end
  end)
  return max_dist, normal_dir, ug_dir
end

function MCP.inspect_underground_pipe(surface, force, e)
  if not e or not e.valid or e.type ~= "pipe-to-ground" then return nil end
  local out = nil
  pcall(function()
    local max_dist, base_norm, base_ug = MCP.underground_pipe_proto_info(e.prototype)
    local d = e.direction or 0
    local surf_dir = (d + base_norm) % 16
    local ug_dir = (d + base_ug) % 16
    local uvec = _UG_DIR_VEC[ug_dir]
    local seg_id = nil
    pcall(function() seg_id = e.get_fluid_segment_id(1) end)
    local px, py = e.position.x, e.position.y

    local partner = nil
    local partner_dist = nil
    local nearby_unpaired = nil
    local nearby_unpaired_kind = nil

    if surface and force and uvec then
      local scan_r = max_dist + 4.5
      local cands = surface.find_entities_filtered({
        force = force,
        type = "pipe-to-ground",
        area = { { px - scan_r, py - scan_r }, { px + scan_r, py + scan_r } },
      })
      local best_d = math.huge
      local best_mis_d = math.huge
      for _, nb in ipairs(cands) do
        if nb.valid and nb.unit_number ~= e.unit_number then
          local dx = nb.position.x - px
          local dy = nb.position.y - py
          local aligned_x = math.abs(dx) <= 0.15
          local aligned_y = math.abs(dy) <= 0.15
          if aligned_x or aligned_y then
            local along = dx * uvec.dx + dy * uvec.dy
            local perp = math.abs(dx * uvec.dy - dy * uvec.dx)
            local nb_d = nb.direction or 0
            local nb_ug = (nb_d + base_ug) % 16
            local opposite = (nb_ug == surf_dir)
            local dist = math.sqrt(dx * dx + dy * dy)
            if perp <= 0.15 and along >= 0.9 and along <= (max_dist + 0.15) and opposite then
              local nb_seg = nil
              pcall(function() nb_seg = nb.get_fluid_segment_id(1) end)
              local seg_ok = (seg_id == nil or nb_seg == nil or seg_id == nb_seg)
              if seg_ok and along < best_d then
                best_d = along
                partner = nb
                partner_dist = along
              end
            elseif dist >= 0.9 and dist <= (max_dist + 4.15) then
              -- Detect misaligned or slightly out-of-range aligned neighbor pipe-to-ground
              local kind = nil
              if perp <= 0.15 and along > (max_dist + 0.15) and opposite then
                kind = "out_of_range"
              elseif perp <= 0.15 and along >= 0.9 and along <= (max_dist + 0.15) and not opposite then
                kind = "wrong_direction"
              elseif perp <= 0.15 and along <= -0.9 and math.abs(along) <= (max_dist + 0.15) then
                kind = "facing_away"
              end
              if kind and dist < best_mis_d then
                best_mis_d = dist
                nearby_unpaired = nb
                nearby_unpaired_kind = kind
              end
            end
          end
        end
      end
    end

    out = {
      surface_direction = MCP.dir(surf_dir),
      underground_direction = MCP.dir(ug_dir),
      max_underground_distance = max_dist,
      fluid_segment_id = seg_id,
      paired = partner ~= nil,
    }
    if partner then
      local gap = math.max(0, math.floor(partner_dist + 0.5) - 1)
      out.partner = {
        name = partner.name,
        unit_number = partner.unit_number,
        position = MCP.P(partner.position),
        direction = MCP.dir(partner.direction),
        distance = MCP.round(partner_dist, 2),
        gap_tiles = gap,
      }
    elseif nearby_unpaired then
      local ndist = math.sqrt((nearby_unpaired.position.x - px)^2 + (nearby_unpaired.position.y - py)^2)
      out.warning = (nearby_unpaired_kind == "out_of_range") and "underground_pipe_out_of_range" or "underground_not_paired"
      out.nearby_unpaired_pipe = {
        name = nearby_unpaired.name,
        unit_number = nearby_unpaired.unit_number,
        position = MCP.P(nearby_unpaired.position),
        direction = MCP.dir(nearby_unpaired.direction),
        distance = MCP.round(ndist, 2),
        issue = nearby_unpaired_kind,
      }
      if nearby_unpaired_kind == "out_of_range" then
        out.hint = string.format(
          "Nearest facing %s at (%.1f, %.1f) is %.1f tiles away (max_underground_distance=%d tiles, i.e. <= %d gap tiles). Move closer by %d tile(s).",
          nearby_unpaired.name, nearby_unpaired.position.x, nearby_unpaired.position.y,
          ndist, max_dist, max_dist - 1, math.ceil(ndist - max_dist)
        )
      elseif nearby_unpaired_kind == "wrong_direction" then
        out.hint = string.format(
          "Aligned %s at (%.1f, %.1f) is facing '%s' instead of '%s'. Note: pipe-to-ground `direction` is the ABOVE-GROUND stub; the underground tunnel extends OPPOSITE.",
          nearby_unpaired.name, nearby_unpaired.position.x, nearby_unpaired.position.y,
          tostring(MCP.dir(nearby_unpaired.direction)), tostring(MCP.dir(ug_dir))
        )
      else
        out.hint = string.format(
          "This pipe's underground tunnel goes '%s' (away from %s at (%.1f, %.1f)). To pair with it, rotate this pipe to direction='%s' (surface stub faces '%s', underground goes '%s').",
          tostring(MCP.dir(ug_dir)), nearby_unpaired.name, nearby_unpaired.position.x, nearby_unpaired.position.y,
          tostring(MCP.dir(ug_dir)), tostring(MCP.dir(ug_dir)), tostring(MCP.dir(surf_dir))
        )
      end
    end

    -- Detect adjacent fluid-bearing entities whose normal fluid port points directly onto this pipe-to-ground's
    -- closed side/back without connecting (the #1 cause of dry boilers/assemblers next to underground pipes!).
    if surface and force then
      local blocked_adj = {}
      local seen_adj = {}
      local dir_vecs = { [0] = { 0, -1 }, [4] = { 1, 0 }, [8] = { 0, 1 }, [12] = { -1, 0 } }
      local near_ents = surface.find_entities_filtered({
        force = force,
        area = { { px - 2.6, py - 2.6 }, { px + 2.6, py + 2.6 } },
      })
      for _, nb in ipairs(near_ents) do
        if nb.valid and nb.unit_number ~= e.unit_number and nb.type ~= "pipe" then
          local nb_has_fluid = false
          pcall(function() nb_has_fluid = (nb.fluids_count or 0) > 0 end)
          if not nb_has_fluid then
            pcall(function() nb_has_fluid = nb.fluidbox ~= nil and #nb.fluidbox > 0 end)
          end
          if nb_has_fluid then
            local nb_ports = {}
            pcall(function()
              local ep = nb.position
              local ed = math.floor((nb.direction or 0) / 4) * 4 % 16
              local didx = math.floor(ed / 4) + 1
              local mir = false
              pcall(function() mir = nb.mirroring == true end)
              local fb_protos = nb.prototype.fluidbox_prototypes
              if not fb_protos then return end
              for _, fbp in ipairs(fb_protos) do
                if fbp.pipe_connections then
                  for _, pc in ipairs(fbp.pipe_connections) do
                    if pc.connection_type == nil or pc.connection_type == "normal" then
                      local rel = nil
                      if pc.positions and pc.positions[didx] then
                        rel = pc.positions[didx]
                      elseif pc.position then
                        local rpx, rpy = pc.position.x or 0, pc.position.y or 0
                        if ed == 0 then rel = { x = rpx, y = rpy }
                        elseif ed == 4 then rel = { x = -rpy, y = rpx }
                        elseif ed == 8 then rel = { x = -rpx, y = -rpy }
                        else rel = { x = rpy, y = -rpx } end
                      end
                      if rel then
                        local rx, ry = rel.x or 0, rel.y or 0
                        local out_dir = ((pc.direction or 0) + ed) % 16
                        if mir then
                          if ed == 0 or ed == 8 then
                            rx = -rx
                            if out_dir == 4 then out_dir = 12 elseif out_dir == 12 then out_dir = 4 end
                          else
                            ry = -ry
                            if out_dir == 0 then out_dir = 8 elseif out_dir == 8 then out_dir = 0 end
                          end
                        end
                        local dv = dir_vecs[out_dir]
                        if dv then
                          nb_ports[#nb_ports + 1] = { tx = ep.x + rx + dv[1], ty = ep.y + ry + dv[2], out_dir = out_dir }
                        end
                      end
                    end
                  end
                end
              end
            end)
            for _, np in ipairs(nb_ports) do
              if math.abs(np.tx - px) <= 0.45 and math.abs(np.ty - py) <= 0.45 then
                local need_surf_dir = (np.out_dir + 8) % 16
                if surf_dir ~= need_surf_dir then
                  local k = tostring(nb.unit_number or nb.name) .. ":" .. tostring(need_surf_dir)
                  if not seen_adj[k] and #blocked_adj < 4 then
                    seen_adj[k] = true
                    blocked_adj[#blocked_adj + 1] = {
                      entity = nb.name,
                      unit_number = nb.unit_number,
                      position = P(nb.position),
                      expected_surface_direction = MCP.dir(need_surf_dir),
                    }
                  end
                end
              end
            end
          end
        end
      end
      if #blocked_adj > 0 then
        out.blocked_adjacent_ports = MCP.arr(blocked_adj)
        if not out.warning then
          out.warning = "blocking_adjacent_fluid_port"
        end
        local b1 = blocked_adj[1]
        local bhint = string.format(
          "This pipe-to-ground's above-ground port faces '%s', leaving adjacent %s at (%.1f, %.1f) disconnected (needs open port facing '%s') — replace with regular 'pipe' or rotate to direction='%s'!",
          tostring(MCP.dir(surf_dir)), b1.entity, b1.position.x, b1.position.y,
          tostring(b1.expected_surface_direction), tostring(b1.expected_surface_direction)
        )
        out.hint = out.hint and (out.hint .. " | " .. bhint) or bhint
      end
    end
  end)
  return out
end

-- Factorio 1.1 -> 2.x technology rename / fuzzy suggestion helper (read-only, fair-play).
-- Returns: suggestions (array of valid tech names), recipe_unlockers (array if req is a recipe name)
function MCP.suggest_technology(force, req)
  local suggestions = {}
  local unlockers = {}
  if not force or type(req) ~= "string" or req == "" then return suggestions, unlockers end
  pcall(function()
    local exact_aliases = {
      ["advanced-electronics"] = { "advanced-circuit" },
      ["advanced-electronics-2"] = { "processing-unit" },
      ["battery-2"] = { "battery", "battery-mk2-equipment" },
      ["optics"] = { "lamp" },
      ["rocket-control-unit"] = { "processing-unit", "rocket-silo" },
      ["stack-inserter"] = { "bulk-inserter", "stack-inserter" },
      ["turrets"] = { "gun-turret" },
      ["stone-walls"] = { "stone-wall" },
      ["gates"] = { "gate" },
      ["flamethrower-damage"] = { "refined-flammables-1" },
      ["rail-signals"] = { "railway" },
      ["rail-chain-signals"] = { "railway" },
      ["automated-rail-transportation"] = { "railway" },
      ["logistics-1"] = { "logistics" },
      ["logistics-system"] = { "logistic-system" },
      ["solar-panel"] = { "solar-energy" },
      ["oil-refinery"] = { "oil-processing" },
    }
    local numbered_aliases = {
      ["gun-turret-damage"] = "physical-projectile-damage",
      ["bullet-damage"] = "physical-projectile-damage",
      ["shotgun-shell-damage"] = "physical-projectile-damage",
      ["cannon-shell-damage"] = "physical-projectile-damage",
      ["bullet-speed"] = "weapon-shooting-speed",
      ["gun-turret-speed"] = "weapon-shooting-speed",
      ["shotgun-shell-speed"] = "weapon-shooting-speed",
      ["cannon-shell-speed"] = "weapon-shooting-speed",
      ["rocket-speed"] = "weapon-shooting-speed",
      ["rocket-damage"] = "stronger-explosives",
      ["grenade-damage"] = "stronger-explosives",
      ["land-mine-damage"] = "stronger-explosives",
      ["flamethrower-damage"] = "refined-flammables",
      ["laser-turret-damage"] = "laser-weapons-damage",
      ["laser-turret-speed"] = "laser-shooting-speed",
    }
    local seen = {}
    local function add_sug(name)
      if name and force.technologies[name] and not seen[name] then
        seen[name] = true
        suggestions[#suggestions + 1] = name
      end
    end
    if exact_aliases[req] then
      for _, cand in ipairs(exact_aliases[req]) do add_sug(cand) end
    end
    local base, num = req:match("^(.-)%-(%d+)$")
    if base and numbered_aliases[base] then
      add_sug(numbered_aliases[base] .. "-" .. num)
      add_sug(numbered_aliases[base] .. "-1")
    elseif numbered_aliases[req] then
      add_sug(numbered_aliases[req] .. "-1")
    end
    local singular = req:match("^(.-)s$")
    local unlocker_seen = {}
    for tname, tech in pairs(force.technologies) do
      for _, eff in pairs(tech.prototype.effects or {}) do
        if eff.type == "unlock-recipe" then
          if eff.recipe == req then
            if not unlocker_seen[tname] then
              unlocker_seen[tname] = true
              unlockers[#unlockers + 1] = tname
            end
          elseif singular and #singular >= 4 and eff.recipe == singular then
            add_sug(tname)
          end
        end
      end
    end
    table.sort(unlockers)
    local stem = req:gsub("%-%d+$", "")
    for tname, _ in pairs(force.technologies) do
      if #suggestions < 6 and (tname:find(stem, 1, true) or stem:find(tname, 1, true)) then
        add_sug(tname)
      end
    end
    if #suggestions == 0 and #unlockers == 0 then
      local first_tok = stem:match("^([a-z]+)")
      if first_tok and #first_tok >= 4 then
        for tname, _ in pairs(force.technologies) do
          if #suggestions < 6 and tname:find(first_tok, 1, true) then
            add_sug(tname)
          end
        end
      end
    end
  end)
  return suggestions, unlockers
end

-- ==================== WALKING SPEED & ROLLING COMMUTE TELEMETRY ====================
function MCP.agent_run_speed(c)
  local spd = 0.15 -- vanilla base 0.15 tiles/tick = 9.0 tiles/s
  if c and c.valid then
    pcall(function()
      if c.character_running_speed and c.character_running_speed > 0.03 then
        spd = c.character_running_speed
      end
    end)
  end
  local tps = spd * 60.0
  if tps < 3.0 then tps = 3.0 elseif tps > 60.0 then tps = 60.0 end
  return MCP.round(tps, 2)
end

function MCP.est_walk_secs(dist_tiles, c_or_tps)
  local d = tonumber(dist_tiles) or 0
  if d <= 0.5 then return 0.0 end
  local tps = (type(c_or_tps) == "number" and c_or_tps > 0) and c_or_tps or MCP.agent_run_speed(c_or_tps)
  return MCP.round(d / tps, 1)
end

function MCP.record_walk_commute(rec, sx, sy, ex, ey, start_tick, end_tick, path_len)
  if not rec then return end
  local now = end_tick or game.tick
  local st = start_tick or now
  local secs = math.max(0, (now - st) / 60.0)
  local straight = math.sqrt(((ex or sx or 0) - (sx or 0))^2 + ((ey or sy or 0) - (sy or 0))^2)
  local dist = math.max(straight, tonumber(path_len) or 0)
  if dist < 2.5 and secs < 0.35 then return end
  rec.walk_history = rec.walk_history or {}
  local kept = {}
  for _, w in ipairs(rec.walk_history) do
    if (now - (w.et or 0)) <= 18000 then -- 5-minute rolling window
      kept[#kept + 1] = w
    end
  end
  kept[#kept + 1] = {
    st = st,
    et = now,
    sx = MCP.round(sx or 0, 1),
    sy = MCP.round(sy or 0, 1),
    ex = MCP.round(ex or 0, 1),
    ey = MCP.round(ey or 0, 1),
    dist = MCP.round(dist, 1),
    secs = MCP.round(secs, 2),
  }
  while #kept > 24 do table.remove(kept, 1) end
  rec.walk_history = kept
end

function MCP.commute_summary(rec, c, last_walk_secs)
  local tps = MCP.agent_run_speed(c)
  local now = game.tick
  local hist = {}
  if rec and type(rec.walk_history) == "table" then
    for _, w in ipairs(rec.walk_history) do
      if (now - (w.et or 0)) <= 18000 then
        hist[#hist + 1] = w
      end
    end
    rec.walk_history = hist
  end
  local tot_secs, tot_tiles = 0, 0
  local earliest = now
  for _, w in ipairs(hist) do
    tot_secs = tot_secs + (w.secs or 0)
    tot_tiles = tot_tiles + (w.dist or 0)
    if (w.st or now) < earliest then earliest = w.st end
  end
  local win_secs = math.max(30.0, math.min(300.0, (now - earliest) / 60.0))
  local ratio_pct = MCP.round(math.min(100.0, (tot_secs / win_secs) * 100.0), 1)

  -- Detect back-and-forth ping-ponging across the map in the last 3 minutes
  local ping_pong = false
  local recent_long = {}
  for i = #hist, 1, -1 do
    local w = hist[i]
    if (now - (w.et or 0)) <= 10800 and (w.dist or 0) >= 18 then
      recent_long[#recent_long + 1] = w
      if #recent_long >= 4 then break end
    end
  end
  if #recent_long >= 3 then
    local w1, w2 = recent_long[1], recent_long[2]
    local back_d = math.sqrt((w1.ex - w2.sx)^2 + (w1.ey - w2.sy)^2)
    if back_d <= 20.0 then
      ping_pong = true
    end
  end

  local warn = nil
  local lws = tonumber(last_walk_secs) or 0
  if ping_pong or (ratio_pct >= 32.0 and tot_secs >= 12.0) or tot_secs >= 30.0 or lws >= 4.5 then
    local reason_tag = ping_pong and "; BACK-AND-FORTH PING-PONG DETECTED" or ""
    warn = string.format(
      "WALKING IS SLOW (%.1f tiles/s): last walk %.1fs; %.0fs / %.0f tiles walking in recent window (%.0f%% commute time%s). "
        .. "Do MORE per trip: finish ALL nearby builds/repairs/transfers before leaving a zone, fetch full BOM in 1 ai_fetch_items call, "
        .. "carry spare belts/poles/inserters/ammo, queue ai_craft(wait=false) BEFORE walking, and rush Construction Robots + paved paths.",
      tps, lws, tot_secs, tot_tiles, ratio_pct, reason_tag
    )
  end

  return {
    run_speed_tiles_per_sec = tps,
    recent_walks_5m = #hist,
    recent_walk_tiles_5m = MCP.round(tot_tiles, 1),
    recent_walk_secs_5m = MCP.round(tot_secs, 1),
    commute_ratio_pct_5m = ratio_pct,
    ping_pong_detected = ping_pong or nil,
    warning = warn,
  }
end

-- Factorio 2.0/2.1 compatible fuel-category lookup for a LuaItemPrototype.
-- Returns (set: { [cat] = true }, list: { cat, ... }).
function MCP.item_fuel_categories(ip)
  local set, list = {}, {}
  if not ip then return set, list end
  local ok_arr, cats = pcall(function() return ip.fuel_categories end)
  if ok_arr and type(cats) == "table" then
    for k, v in pairs(cats) do
      local cname = (type(v) == "string") and v or ((v == true and type(k) == "string") and k or nil)
      if cname and not set[cname] then
        set[cname] = true
        list[#list + 1] = cname
      end
    end
  end
  if #list == 0 then
    local ok_one, single = pcall(function() return ip.fuel_category end)
    if ok_one and type(single) == "string" and single ~= "" then
      set[single] = true
      list[#list + 1] = single
    end
  end
  return set, list
end

-- Compact fair-play readout of a character's equipped armor, equipment grid, gun/ammo slots, and combat capsules.
function MCP.read_agent_equipment(c)
  local out = {
    armor = nil,
    armor_grid = nil,
    selected_gun_index = nil,
    weapons = {},
    combat_capsules_in_backpack = {},
  }
  if not c or not c.valid then return out end
  pcall(function() out.selected_gun_index = c.selected_gun_index end)
  pcall(function()
    local a_inv = c.get_inventory(defines.inventory.character_armor)
    if a_inv and a_inv.valid and #a_inv >= 1 and a_inv[1].valid_for_read then
      local st = a_inv[1]
      out.armor = st.name
      local g = st.grid
      if g and g.valid then
        local mod_counts = {}
        local mod_list = {}
        local used_cells = 0
        for _, eq in ipairs(g.equipment or {}) do
          if eq and eq.valid then
            mod_counts[eq.name] = (mod_counts[eq.name] or 0) + 1
            local sh = eq.shape or {}
            local w, h = sh.width or 1, sh.height or 1
            used_cells = used_cells + w * h
            mod_list[#mod_list + 1] = {
              name = eq.name,
              position = { x = eq.position.x, y = eq.position.y },
              width = w,
              height = h,
            }
          end
        end
        out.armor_grid = {
          width = g.width,
          height = g.height,
          used_cells = used_cells,
          total_cells = g.width * g.height,
          shield = MCP.round(g.shield or 0, 1),
          max_shield = MCP.round(g.max_shield or 0, 1),
          battery_charge = MCP.round(g.available_in_batteries or 0, 1),
          battery_capacity = MCP.round(g.battery_capacity or 0, 1),
          module_counts = mod_counts,
          modules = MCP.arr(mod_list),
        }
      end
    end
  end)
  pcall(function()
    local g_inv = c.get_inventory(defines.inventory.character_guns)
    local am_inv = c.get_inventory(defines.inventory.character_ammo)
    local slots = math.max((g_inv and g_inv.valid) and #g_inv or 0, (am_inv and am_inv.valid) and #am_inv or 0)
    local wlist = {}
    for i = 1, slots do
      local gname, grange = nil, nil
      local aname, acnt = nil, 0
      if g_inv and g_inv.valid and i <= #g_inv and g_inv[i].valid_for_read then
        gname = g_inv[i].name
        pcall(function()
          local ap = g_inv[i].prototype and g_inv[i].prototype.attack_parameters
          if ap and ap.range then grange = MCP.round(ap.range, 1) end
        end)
      end
      if am_inv and am_inv.valid and i <= #am_inv and am_inv[i].valid_for_read then
        aname = am_inv[i].name
        acnt = am_inv[i].count
      end
      wlist[#wlist + 1] = {
        slot = i,
        selected = (out.selected_gun_index == i) or nil,
        weapon = gname,
        range = grange,
        ammo = aname,
        ammo_count = acnt,
      }
    end
    out.weapons = MCP.arr(wlist)
  end)
  pcall(function()
    local main = c.get_main_inventory()
    if main and main.valid then
      local caps = {}
      for _, it in pairs(main.get_contents()) do
        local ip = it and it.name and prototypes.item[it.name]
        if ip and ip.capsule_action then
          caps[it.name] = (caps[it.name] or 0) + (it.count or 0)
        end
      end
      out.combat_capsules_in_backpack = caps
    end
  end)
  return out
end

-- Factorio 2.0/2.1 quality-aware item filter helpers (inserters, splitters, cargo-wagon slots)
local VALID_FILTER_COMP = {
  ["="] = "=", ["=="] = "=",
  [">"] = ">", ["<"] = "<",
  [">="] = ">=", ["≥"] = ">=",
  ["<="] = "<=", ["≤"] = "<=",
  ["!="] = "!=", ["≠"] = "!=",
}

local function normalize_filter_quality_name(q)
  if q == nil then return nil end
  if type(q) == "userdata" then
    local ok, qn = pcall(function() return q.name end)
    if ok and type(qn) == "string" then return qn end
    return nil
  end
  if type(q) == "table" and type(q.name) == "string" then return q.name end
  if type(q) == "string" then return q end
  return nil
end

function MCP.parse_item_filter(raw, default_quality, default_comparator)
  local name, qual, comp = nil, nil, nil
  if type(raw) == "string" then
    name = raw
  elseif type(raw) == "table" then
    name = raw.name or raw.item
    if name ~= nil then name = tostring(name) end
    if raw.quality ~= nil then qual = normalize_filter_quality_name(raw.quality) end
    if raw.comparator ~= nil then comp = tostring(raw.comparator) end
  else
    return nil, "invalid_filter_entry"
  end
  if not name or name == "" then
    return nil, "empty_item_filter"
  end
  if not prototypes.item[name] then
    return nil, "unknown_item_filter", name
  end
  if qual == nil and type(default_quality) == "string" and default_quality ~= "" then
    qual = default_quality
  end
  if qual ~= nil then
    local ql = string.lower(qual)
    if ql == "any" or ql == "" or ql == "*" then
      qual = nil
      comp = nil
    else
      local qprotos = prototypes.quality
      if qprotos and not qprotos[qual] then
        return nil, "unknown_quality", qual
      end
      if comp == nil or comp == "" then
        comp = (type(default_comparator) == "string" and default_comparator ~= "") and default_comparator or "="
      end
      local norm_c = VALID_FILTER_COMP[comp]
      if not norm_c then
        return nil, "invalid_comparator", comp
      end
      comp = norm_c
    end
  elseif comp ~= nil and comp ~= "" then
    local norm_c = VALID_FILTER_COMP[comp]
    if not norm_c then
      return nil, "invalid_comparator", comp
    end
    comp = norm_c
  end
  local flt = { name = name }
  if qual ~= nil then
    flt.quality = qual
    flt.comparator = comp or "="
  end
  return flt, nil
end

function MCP.serialize_item_filter(f, slot_index)
  if f == nil then return nil end
  local name = nil
  local qual = nil
  local comp = nil
  if type(f) == "string" then
    name = f
  elseif type(f) == "table" then
    name = f.name
    if type(name) == "userdata" then
      pcall(function() name = name.name end)
    end
    qual = normalize_filter_quality_name(f.quality)
    if f.comparator ~= nil then comp = tostring(f.comparator) end
  else
    pcall(function()
      name = f.name
      if type(name) == "userdata" then name = name.name end
      qual = normalize_filter_quality_name(f.quality)
      if f.comparator ~= nil then comp = tostring(f.comparator) end
    end)
  end
  if not name then return nil end
  local out = { name = tostring(name) }
  if slot_index ~= nil then out.index = slot_index end
  if qual ~= nil then out.quality = qual end
  if comp ~= nil then out.comparator = comp end
  return out
end

local function quality_level(qname)
  local qn = normalize_filter_quality_name(qname) or "normal"
  local lv = 0
  pcall(function()
    local qp = prototypes.quality and prototypes.quality[qn]
    if qp and qp.level ~= nil then lv = qp.level end
  end)
  return lv, qn
end

function MCP.item_matches_filter(item_name, item_quality, f)
  local sf = MCP.serialize_item_filter(f)
  if not sf or sf.name ~= item_name then return false end
  if not sf.quality then return true end
  local ilv, iqn = quality_level(item_quality)
  local flv, fqn = quality_level(sf.quality)
  local comp = VALID_FILTER_COMP[sf.comparator or "="] or "="
  if comp == "=" then return iqn == fqn end
  if comp == "!=" then return iqn ~= fqn end
  if comp == ">" then return ilv > flv end
  if comp == "<" then return ilv < flv end
  if comp == ">=" then return ilv >= flv end
  if comp == "<=" then return ilv <= flv end
  return iqn == fqn
end

-- Fair-play post-rocket-silo progression & launch readiness advisor (zero hardcoding; dynamic prototypes).
function MCP.rocket_progression(surface, force)
  if not surface or not surface.valid or not force or not force.valid then return nil end
  local silo_tech = force.technologies and force.technologies["rocket-silo"]
  if not silo_tech or not silo_tech.researched then return nil end

  local out = {
    silo_researched = true,
    silo_count = 0,
    silo_ghost_count = 0,
    space_platforms_count = 0,
  }

  local ok_run = pcall(function()
    local silo_recipe = force.recipes and force.recipes["rocket-silo"]
    local part_recipe = force.recipes and force.recipes["rocket-part"]
    local payload_name = (force.recipes and force.recipes["space-platform-starter-pack"] and force.recipes["space-platform-starter-pack"].enabled)
      and "space-platform-starter-pack"
      or ((force.recipes and force.recipes["satellite"] and force.recipes["satellite"].enabled) and "satellite" or nil)
    local payload_recipe = payload_name and force.recipes[payload_name] or nil

    -- Collect all relevant item names to count stock in a single own-force charted pass
    local tracked = { ["rocket-silo"] = true }
    local function track_recipe(rec)
      if not rec then return end
      for _, ing in ipairs(rec.ingredients or {}) do
        if ing and ing.type ~= "fluid" and ing.name then tracked[ing.name] = true end
      end
    end
    track_recipe(silo_recipe)
    track_recipe(part_recipe)
    if payload_name then
      tracked[payload_name] = true
      track_recipe(payload_recipe)
    end

    -- Count stock + record top source chest locations across own-force charted chests + force characters
    local stock = {}
    local source_chests = {}
    local backpack_free_slots = nil
    local function add_inv(inv, chest_pos)
      if not inv or not inv.valid then return end
      for iname, _ in pairs(tracked) do
        local c = inv.get_item_count(iname)
        if c and c > 0 then
          stock[iname] = (stock[iname] or 0) + c
          if chest_pos then
            local sc = source_chests[iname]
            if not sc then sc = {}; source_chests[iname] = sc end
            sc[#sc + 1] = { x = MCP.round(chest_pos.x, 1), y = MCP.round(chest_pos.y, 1), count = c }
          end
        end
      end
    end
    local chests = surface.find_entities_filtered({ force = force, type = { "container", "logistic-container" } })
    for _, ch in ipairs(chests) do
      if ch.valid and MCP.is_charted(surface, force, ch.position.x, ch.position.y) then
        add_inv(ch.get_inventory(defines.inventory.chest), ch.position)
      end
    end
    for _, ch in ipairs(surface.find_entities_filtered({ force = force, type = "character" })) do
      if ch.valid then
        local cinv = ch.get_inventory(defines.inventory.character_main)
        add_inv(cinv, nil)
        if cinv and cinv.valid then
          local free_n = cinv.count_empty_stacks()
          if backpack_free_slots == nil or free_n > backpack_free_slots then
            backpack_free_slots = free_n
          end
        end
      end
    end
    for iname, sc in pairs(source_chests) do
      table.sort(sc, function(a, b) return a.count > b.count end)
      if #sc > 2 then source_chests[iname] = { sc[1], sc[2] } end
    end

    -- Scan own-force assemblers/chemical-plants to spot UNBUILT vs STALLED chains AND inspect
    -- in-progress `rocket-silo` assemblers (input + output inventories!) so loaded materials
    -- (e.g. 910/1000 concrete already inside the silo assembler!) are NEVER miscounted as missing!
    local prod_total = {}
    local prod_working = {}
    local silo_crafters = 0
    local silo_crafters_detail = {}
    local silo_ready_in_assembler = nil
    local st_rev_asm = MCP.rev(defines.entity_status)
    for _, m in ipairs(surface.find_entities_filtered({ force = force, type = "assembling-machine" })) do
      if m.valid then
        local rec = nil
        pcall(function() rec = m.get_recipe() end)
        if rec and rec.name then
          if rec.name == "rocket-silo" then
            silo_crafters = silo_crafters + 1
            local inp_map, out_map = {}, {}
            local inp_inv, out_inv = nil, nil
            local inp_idx = defines.inventory.crafter_input or defines.inventory.assembling_machine_input
            local out_idx = defines.inventory.crafter_output or defines.inventory.assembling_machine_output
            pcall(function() if inp_idx then inp_inv = m.get_inventory(inp_idx) end end)
            pcall(function() if out_idx then out_inv = m.get_inventory(out_idx) end end)
            if inp_inv and inp_inv.valid then
              for _, st in ipairs(inp_inv.get_contents() or {}) do
                if st and st.name and (st.count or 0) > 0 then
                  inp_map[st.name] = (inp_map[st.name] or 0) + st.count
                end
              end
            end
            if out_inv and out_inv.valid then
              for _, st in ipairs(out_inv.get_contents() or {}) do
                if st and st.name and (st.count or 0) > 0 then
                  out_map[st.name] = (out_map[st.name] or 0) + st.count
                  if st.name == "rocket-silo" then
                    stock["rocket-silo"] = (stock["rocket-silo"] or 0) + st.count
                    if not silo_ready_in_assembler then
                      silo_ready_in_assembler = {
                        unit_number = m.unit_number,
                        name = m.name,
                        position = MCP.P(m.position),
                        count = st.count,
                      }
                    end
                  end
                end
              end
            end
            if #silo_crafters_detail < 4 then
              local loaded_sum, req_sum = 0, 0
              local miss_in_asm = {}
              if silo_recipe then
                for _, ing in ipairs(silo_recipe.ingredients or {}) do
                  if ing and ing.type ~= "fluid" then
                    local rq = ing.amount or 0
                    local hv = inp_map[ing.name] or 0
                    req_sum = req_sum + rq
                    loaded_sum = loaded_sum + math.min(rq, hv)
                    if hv < rq then
                      miss_in_asm[#miss_in_asm + 1] = {
                        name = ing.name,
                        required = rq,
                        in_assembler = hv,
                        still_needed = rq - hv,
                        source_chests = source_chests[ing.name] and MCP.arr(source_chests[ing.name]) or nil,
                      }
                    end
                  end
                end
              end
              silo_crafters_detail[#silo_crafters_detail + 1] = {
                unit_number = m.unit_number,
                name = m.name,
                position = MCP.P(m.position),
                status = st_rev_asm[m.status] or tostring(m.status),
                crafting_progress = MCP.round(m.crafting_progress or 0, 3),
                loaded_pct = (req_sum > 0) and MCP.round(loaded_sum * 100.0 / req_sum, 1) or 0,
                input_contents = inp_map,
                output_contents = next(out_map) and out_map or nil,
                missing_in_assembler = MCP.arr(miss_in_asm),
                _loaded_sum = loaded_sum,
              }
            end
          end
          for _, pr in ipairs(rec.products or {}) do
            if pr and pr.name and tracked[pr.name] then
              prod_total[pr.name] = (prod_total[pr.name] or 0) + 1
              if m.status == defines.entity_status.working then
                prod_working[pr.name] = (prod_working[pr.name] or 0) + 1
              end
              -- Count finished rocket-silo / rocket-part items already sitting in assembler output slots
              pcall(function()
                local oidx = defines.inventory.crafter_output or defines.inventory.assembling_machine_output
                local oinv = oidx and m.get_inventory(oidx) or nil
                if oinv and oinv.valid then
                  local oc = oinv.get_item_count(pr.name) or 0
                  if oc > 0 and pr.name ~= "rocket-silo" then
                    stock[pr.name] = (stock[pr.name] or 0) + oc
                  end
                end
              end)
            end
          end
        end
      end
    end
    table.sort(silo_crafters_detail, function(a, b)
      if (a.crafting_progress or 0) ~= (b.crafting_progress or 0) then
        return (a.crafting_progress or 0) > (b.crafting_progress or 0)
      end
      return (a._loaded_sum or 0) > (b._loaded_sum or 0)
    end)
    local best_crafter = silo_crafters_detail[1]
    for _, sc in ipairs(silo_crafters_detail) do sc._loaded_sum = nil end
    out.silo_crafters = silo_crafters
    if #silo_crafters_detail > 0 then out.silo_crafters_detail = MCP.arr(silo_crafters_detail) end
    if silo_ready_in_assembler then out.silo_ready_in_assembler = silo_ready_in_assembler end
    if backpack_free_slots ~= nil then out.backpack_free_slots = backpack_free_slots end

    -- 1-minute production stats (fair-play own force)
    local prod_stats = nil
    pcall(function() prod_stats = force.get_item_production_statistics(surface) end)
    local function prod_rate(iname)
      if not prod_stats then return 0 end
      local v = 0
      pcall(function()
        v = prod_stats.get_flow_count({
          name = iname,
          category = "input",
          precision_index = defines.flow_precision_index.one_minute,
          count = false,
        }) or 0
      end)
      return MCP.round(v, 1)
    end

    -- Space platforms count (Space Age 2.x; safely 0 in base game)
    pcall(function()
      if force.platforms then
        local n = 0
        for _, _ in pairs(force.platforms) do n = n + 1 end
        out.space_platforms_count = n
      end
    end)

    -- Live built rocket silos & ghosts
    local parts_required = 50
    pcall(function()
      local sp = prototypes.entity and prototypes.entity["rocket-silo"]
      if sp and sp.rocket_parts_required then parts_required = sp.rocket_parts_required end
    end)
    out.rocket_parts_required = parts_required
    out.silo_in_stock = stock["rocket-silo"] or 0

    local silos = surface.find_entities_filtered({ force = force, type = "rocket-silo" })
    out.silo_count = #silos
    out.silo_ghost_count = surface.count_entities_filtered({ force = force, type = "entity-ghost", ghost_name = "rocket-silo" })

    if #silos > 0 then
      local s_list = {}
      local st_rev = MCP.rev(defines.entity_status)
      for i = 1, math.min(#silos, 6) do
        local s_ent = silos[i]
        if s_ent.valid then
          local cargo = {}
          pcall(function()
            local cinv = s_ent.get_inventory(defines.inventory.rocket_silo_rocket)
            if cinv and cinv.valid then
              for _, st in ipairs(cinv.get_contents() or {}) do
                cargo[st.name] = (cargo[st.name] or 0) + (st.count or 0)
              end
            end
          end)
          s_list[#s_list + 1] = {
            unit_number = s_ent.unit_number,
            position = MCP.P(s_ent.position),
            rocket_parts = s_ent.rocket_parts or 0,
            parts_required = parts_required,
            status = st_rev[s_ent.status] or tostring(s_ent.status),
            cargo = cargo,
          }
        end
      end
      out.silos = MCP.arr(s_list)
    elseif silo_recipe then
      local bom = {}
      local missing_summary = {}
      local topoff_summary = {}
      local unbuilt_chains = {}
      local stalled_chains = {}
      local can_craft = true
      local best_inp = (best_crafter and best_crafter.input_contents) or {}
      for _, ing in ipairs(silo_recipe.ingredients or {}) do
        if ing and ing.type ~= "fluid" then
          local in_asm = best_inp[ing.name] or 0
          local have = stock[ing.name] or 0
          local req = ing.amount or 0
          local still_needed_in_asm = math.max(0, req - in_asm)
          local short = math.max(0, still_needed_in_asm - have)
          local prate = prod_rate(ing.name)
          local p_tot = prod_total[ing.name] or 0
          local p_wrk = prod_working[ing.name] or 0
          if still_needed_in_asm > 0 then
            topoff_summary[#topoff_summary + 1] = string.format("%s:%d", ing.name, still_needed_in_asm)
          end
          if short > 0 then
            can_craft = false
            missing_summary[#missing_summary + 1] = string.format("%s -%d", ing.name, short)
            if p_tot == 0 and prate < 0.5 and ing.name ~= "steel-plate" then
              unbuilt_chains[#unbuilt_chains + 1] = ing.name
            elseif p_tot > 0 and p_wrk == 0 and prate < 0.5 then
              stalled_chains[#stalled_chains + 1] = ing.name
            end
          end
          bom[#bom + 1] = {
            name = ing.name,
            required = req,
            in_silo_assembler = (in_asm > 0) and in_asm or nil,
            still_needed_in_assembler = (best_crafter ~= nil) and still_needed_in_asm or nil,
            available_in_stock = have,
            shortage = short,
            prod_per_min = prate,
            producers_total = p_tot,
            producers_working = p_wrk,
            source_chests = source_chests[ing.name] and MCP.arr(source_chests[ing.name]) or nil,
          }
        end
      end
      out.silo_bom = MCP.arr(bom)
      out.can_craft_silo_now = can_craft or (out.silo_in_stock > 0)
      out.silo_missing_summary = MCP.arr(missing_summary)
      if #unbuilt_chains > 0 then out.unbuilt_silo_chains = MCP.arr(unbuilt_chains) end
      if #stalled_chains > 0 then out.stalled_silo_chains = MCP.arr(stalled_chains) end
      if backpack_free_slots ~= nil and backpack_free_slots < 25 and out.silo_in_stock == 0 and silo_crafters == 0 then
        out.craft_tip = string.format(
          "AI backpack only has %d free slots (hand-crafting rocket-silo needs ~25 stacks!). Place/reuse ONE assembling-machine-2 with recipe='rocket-silo' fed by chests/inserters instead of hand-crafting!",
          backpack_free_slots
        )
      end
      out._topoff_summary = topoff_summary
    end

    -- Rocket part ingredient pipeline readiness
    local part_bottlenecks = {}
    local unbuilt_part_chains = {}
    if part_recipe then
      local rp = {}
      for _, ing in ipairs(part_recipe.ingredients or {}) do
        if ing and ing.type ~= "fluid" then
          local per_part = ing.amount or 0
          local per_rocket = per_part * parts_required
          local have = stock[ing.name] or 0
          local rate = prod_rate(ing.name)
          local p_tot = prod_total[ing.name] or 0
          local p_wrk = prod_working[ing.name] or 0
          local is_bn = (rate < 1.0 and have < per_rocket)
          if is_bn then
            part_bottlenecks[#part_bottlenecks + 1] = ing.name
            if p_tot == 0 then unbuilt_part_chains[#unbuilt_part_chains + 1] = ing.name end
          end
          rp[#rp + 1] = {
            name = ing.name,
            per_part = per_part,
            per_rocket = per_rocket,
            available_in_stock = have,
            prod_per_min = rate,
            producers_total = p_tot,
            producers_working = p_wrk,
            source_chests = source_chests[ing.name] and MCP.arr(source_chests[ing.name]) or nil,
            bottleneck = is_bn,
          }
        end
      end
      out.rocket_part_supply = MCP.arr(rp)
      if #unbuilt_part_chains > 0 then out.unbuilt_part_chains = MCP.arr(unbuilt_part_chains) end
    end

    -- Payload readiness (space-platform-starter-pack in Space Age, or satellite in base)
    if payload_name then
      local p_missing = {}
      if payload_recipe then
        for _, ing in ipairs(payload_recipe.ingredients or {}) do
          if ing and ing.type ~= "fluid" then
            local short = math.max(0, (ing.amount or 0) - (stock[ing.name] or 0))
            if short > 0 then p_missing[#p_missing + 1] = string.format("%s -%d", ing.name, short) end
          end
        end
      end
      out.payload = {
        name = payload_name,
        in_stock = stock[payload_name] or 0,
        prod_per_min = prod_rate(payload_name),
        missing_for_one = MCP.arr(p_missing),
        source_chests = source_chests[payload_name] and MCP.arr(source_chests[payload_name]) or nil,
      }
    end

    -- Crisp next_milestone, executable_next_step & action_nudge to prevent endless side-quests after rocket-silo tech!
    local topoff_list = out._topoff_summary
    out._topoff_summary = nil
    if out.silo_count == 0 then
      if silo_ready_in_assembler then
        out.next_milestone = "PLACE_ROCKET_SILO"
        out.executable_next_step = string.format(
          "rocket-silo is ALREADY CRAFTED inside assembler #%s at (%.1f, %.1f)! Call ai_transfer(unit_number=%s, take={'rocket-silo': 1}) and stamp builtin/rocket/rocket_silo_pad NOW!",
          tostring(silo_ready_in_assembler.unit_number),
          silo_ready_in_assembler.position.x,
          silo_ready_in_assembler.position.y,
          tostring(silo_ready_in_assembler.unit_number)
        )
        out.action_nudge = "ROCKET PROGRESSION [P0]: " .. out.executable_next_step
      elseif out.silo_in_stock > 0 then
        out.next_milestone = "PLACE_ROCKET_SILO"
        out.executable_next_step = "Stamp builtin/rocket/rocket_silo_pad via blueprint_instantiate(id='rocket/rocket_silo_pad', x=..., y=...) + ai_build_blueprint, or ai_place(name='rocket-silo') and feed processing-unit, low-density-structure & rocket-fuel!"
        out.action_nudge = "ROCKET PROGRESSION [P1]: rocket-silo is ALREADY in stock! " .. out.executable_next_step
      elseif best_crafter and (best_crafter.status == "working" or (best_crafter.crafting_progress or 0) > 0) then
        out.next_milestone = "WAIT_FOR_SILO_CRAFT"
        out.executable_next_step = string.format(
          "rocket-silo is ACTIVELY CRAFTING (%.0f%%) in assembler #%s at (%.1f, %.1f) — wait/collect via ai_transfer(unit_number=%s, take={'rocket-silo': 1}) and stamp builtin/rocket/rocket_silo_pad!",
          (best_crafter.crafting_progress or 0) * 100,
          tostring(best_crafter.unit_number),
          best_crafter.position.x,
          best_crafter.position.y,
          tostring(best_crafter.unit_number)
        )
        out.action_nudge = "ROCKET PROGRESSION [P1]: " .. out.executable_next_step
      elseif out.can_craft_silo_now then
        out.next_milestone = "CRAFT_AND_PLACE_ROCKET_SILO"
        if best_crafter and type(topoff_list) == "table" and #topoff_list > 0 then
          out.executable_next_step = string.format(
            "Silo assembler #%s at (%.1f, %.1f) is %.0f%% loaded and ALL remaining items (%s) are ALREADY in stock! Fetch from source_chests and call ai_transfer(unit_number=%s, put=...) to finish crafting rocket-silo NOW!",
            tostring(best_crafter.unit_number),
            best_crafter.position.x,
            best_crafter.position.y,
            best_crafter.loaded_pct or 0,
            table.concat(topoff_list, ", "),
            tostring(best_crafter.unit_number)
          )
        else
          out.executable_next_step = (out.craft_tip ~= nil)
            and "Set an assembling-machine-2 to recipe='rocket-silo' fed from source_chests (avoids 25-slot backpack limit), then stamp builtin/rocket/rocket_silo_pad!"
            or "Fetch silo BOM from source_chests via ai_fetch_items, craft rocket-silo, and stamp builtin/rocket/rocket_silo_pad!"
        end
        out.action_nudge = "ROCKET PROGRESSION [P1]: All materials for rocket-silo are in stock! " .. out.executable_next_step
      else
        out.next_milestone = "COLLECT_ROCKET_SILO_BOM"
        local ms_tbl = (type(out.silo_missing_summary) == "table") and out.silo_missing_summary or nil
        local ms = (ms_tbl and #ms_tbl > 0) and table.concat(ms_tbl, ", ") or "rocket-silo ingredients"
        local uc_tbl = (type(out.unbuilt_silo_chains) == "table") and out.unbuilt_silo_chains or nil
        local unbuilt_txt = (uc_tbl and #uc_tbl > 0)
          and (" UNBUILT assembler chain(s): " .. table.concat(uc_tbl, ", ") .. " — place dedicated AM2/chem-plant lines for them FIRST!")
          or ""
        if best_crafter then
          out.executable_next_step = string.format(
            "Silo assembler #%s at (%.1f, %.1f) is %.0f%% loaded — only short (%s)!%s Finish loading unit #%s via ai_transfer and stamp builtin/rocket/rocket_silo_pad.",
            tostring(best_crafter.unit_number),
            best_crafter.position.x,
            best_crafter.position.y,
            best_crafter.loaded_pct or 0,
            ms,
            unbuilt_txt,
            tostring(best_crafter.unit_number)
          )
        else
          out.executable_next_step = "Eliminate missing rocket-silo BOM (" .. ms .. ")." .. unbuilt_txt .. " Craft rocket-silo in an assembling-machine-2 (fed by chests) and stamp builtin/rocket/rocket_silo_pad."
        end
        out.action_nudge = "ROCKET PROGRESSION [P1]: rocket-silo tech is unlocked but 0 silos built! " .. out.executable_next_step
      end
    elseif #part_bottlenecks > 0 then
      out.next_milestone = "SCALE_ROCKET_PARTS"
      local ub_p = (#unbuilt_part_chains > 0) and (" (0 assemblers built for: " .. table.concat(unbuilt_part_chains, ", ") .. ")") or ""
      out.executable_next_step = "Feed/build rocket-part ingredient(s) at 0/min: " .. table.concat(part_bottlenecks, ", ") .. ub_p .. " into your rocket-silo!"
      out.action_nudge = "ROCKET PROGRESSION [P1]: rocket-silo is built, but rocket-part supply is stalled: " .. out.executable_next_step
    elseif out.space_platforms_count == 0 and payload_name == "space-platform-starter-pack" then
      out.next_milestone = "LAUNCH_FIRST_SPACE_PLATFORM"
      out.executable_next_step = "Craft/load 'space-platform-starter-pack' via ai_transfer(unit_number=silo, put={'space-platform-starter-pack': 1}) and launch via ai_configure(unit_number=silo, send_to_orbit_automatically=true, create_space_platform={name='Orbital-1'}) or launch_rocket=true!"
      out.action_nudge = "ROCKET PROGRESSION [P1]: rocket-silo & parts ready — " .. out.executable_next_step
    else
      out.next_milestone = "ROCKET_OPERATIONAL"
    end
  end)

  if not ok_run then return nil end
  return out
end

-- Identify lowest-barrier next science pack(s) to automate when all current-pack technologies are done.
function MCP.next_science_pack_unlocks(force, avail_present, available_list)
  if not force or not available_list or #available_list == 0 then return nil end
  local present = avail_present or {}
  local pack_buckets = {}
  for _, item in ipairs(available_list) do
    if not item.trigger and type(item.ingredients) == "table" and #item.ingredients > 0 then
      local missing = {}
      for _, ing in ipairs(item.ingredients) do
        if ing and ing.name and not present[ing.name] then
          missing[#missing + 1] = ing.name
        end
      end
      if #missing == 1 then
        local pk = missing[1]
        local b = pack_buckets[pk]
        if not b then
          b = { pack = pk, unlocks_count = 0, sample_techs = {} }
          pack_buckets[pk] = b
        end
        b.unlocks_count = b.unlocks_count + 1
        if #b.sample_techs < 4 then b.sample_techs[#b.sample_techs + 1] = item.name end
      end
    end
  end
  local ranked = {}
  for pk, b in pairs(pack_buckets) do
    local rec = force.recipes and force.recipes[pk]
    local ings = {}
    if rec and rec.enabled then
      for _, ing in ipairs(rec.ingredients or {}) do
        if ing and ing.name then
          ings[#ings + 1] = { name = ing.name, amount = ing.amount }
        end
      end
    end
    b.recipe_unlocked = (rec ~= nil and rec.enabled == true)
    b.recipe_ingredients = MCP.arr(ings)
    b.sample_techs = MCP.arr(b.sample_techs)
    ranked[#ranked + 1] = b
  end
  table.sort(ranked, function(a, b)
    if a.recipe_unlocked ~= b.recipe_unlocked then return a.recipe_unlocked end
    if a.unlocks_count ~= b.unlocks_count then return a.unlocks_count > b.unlocks_count end
    return a.pack < b.pack
  end)
  if #ranked == 0 then return nil end
  local out = {}
  for i = 1, math.min(#ranked, 4) do out[i] = ranked[i] end
  return MCP.arr(out)
end
