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
  return _in_agent_sight(surface, force, x, y, 36)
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
  ["small-electric-pole"] = "小型电线杆", ["medium-electric-pole"] = "中型电线杆",
  ["big-electric-pole"] = "大型电线杆", ["substation"] = "广域配电站",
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
  ["automation-science-pack"] = "红瓶", ["logistic-science-pack"] = "绿瓶",
  ["military-science-pack"] = "灰瓶", ["chemical-science-pack"] = "蓝瓶",
  ["production-science-pack"] = "紫瓶", ["utility-science-pack"] = "黄瓶", ["space-science-pack"] = "白瓶",
  -- Common technologies
  ["automation"] = "自动化", ["automation-2"] = "自动化2", ["logistics"] = "物流学", ["logistics-2"] = "物流学2",
  ["steel-processing"] = "炼钢技术", ["military"] = "军工学", ["military-2"] = "军工学2",
  ["gun-turret-tech"] = "机枪炮塔", ["fast-inserter-tech"] = "高速机械臂",
  ["advanced-material-processing"] = "高等冶炼处理", ["engine"] = "内燃机", ["fluid-handling"] = "流体处理",
  ["oil-processing"] = "原油处理", ["plastics"] = "塑料", ["electronics"] = "电子学",
  ["steam-power"] = "蒸汽发电", ["solar-energy"] = "太阳能", ["electric-energy-distribution-1"] = "输电技术1",
}

function MCP.cn_name(raw)
  if type(raw) ~= "string" or raw == "" then return tostring(raw or "") end
  local hit = _CN_NAMES[raw]
  if hit then return hit end
  local low = string.lower(raw)
  if _CN_NAMES[low] then return _CN_NAMES[low] end
  if low:find("^tree%-") or low == "tree" then return "树木" end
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

function MCP.fx_entity(surface, force, e, label, color, ttl, avoid_pts)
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
    local life = ttl or 300 -- 5 seconds at 60 UPS
    local store = storage and (storage.__factorio_mcp_fx_banners or {}) or nil
    if storage then storage.__factorio_mcp_fx_banners = store end
    for _, pl in pairs(game.connected_players) do
      if not force or pl.force == force then
        if store then _fx_destroy_list(store[pl.index]) end
        local objs = {}
        -- Place well above the AI Engineer nametag (-2.85..-3.55) & adjacent building labels,
        -- and anchor to pl.character or /follow-ai's pl.centered_on so it glides smoothly with camera!
        local anchor_ent = pl.character
        if not anchor_ent then
          pcall(function()
            if pl.centered_on and pl.centered_on.valid then anchor_ent = pl.centered_on end
          end)
        end
        local target = anchor_ent
          and { entity = anchor_ent, offset = { 0, -5.6 } }
          or { pl.position.x, pl.position.y - 5.6 }
        -- High-contrast 4-way dark outline halo behind banner text so it stays legible over any factory tile
        local halo = { r = 0, g = 0, b = 0, a = 0.88 }
        local offs = { { -0.09, -0.07 }, { 0.09, -0.07 }, { -0.09, 0.09 }, { 0.09, 0.09 } }
        for i = 1, #offs do
          local dx, dy = offs[i][1], offs[i][2]
          local ht = anchor_ent
            and { entity = anchor_ent, offset = { dx, -5.6 + dy } }
            or { pl.position.x + dx, pl.position.y - 5.6 + dy }
          objs[#objs + 1] = rendering.draw_text({
            text = label,
            surface = pl.surface,
            target = ht,
            color = halo,
            scale = 1.22,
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
          scale = 1.22,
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

      local connected = {}
      local upstream_stalled = nil
      local bb = e.bounding_box
      if bb then
        local nearby = surface.find_entities_filtered({
          force = force,
          area = {
            { bb.left_top.x - 1.5, bb.left_top.y - 1.5 },
            { bb.right_bottom.x + 1.5, bb.right_bottom.y + 1.5 },
          },
        })
        for _, nb in ipairs(nearby) do
          if nb.unit_number ~= e.unit_number then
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
              -- Direct boiler -> generator coupling: boiler output fluidbox has no segment ID of its own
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
                if #connected < 4 then
                  connected[#connected + 1] = nb.name
                end
                if not upstream_stalled and (nb.type == "boiler" or nb.type == "offshore-pump" or nb.type == "pump") then
                  local nst = MCP.status_name(nb)
                  if nst and nst ~= "working" and nst ~= "normal" then
                    upstream_stalled = nb.name .. ":" .. tostring(nst)
                  end
                end
              end
            end
          end
        end
      end

      local cause
      if #connected == 0 then
        cause = "disconnected_no_pipe_attached"
      elseif upstream_stalled then
        cause = "upstream_stalled:" .. upstream_stalled
      else
        cause = "connected_but_upstream_empty"
      end
      diag = {
        missing_fluids = MCP.arr(missing),
        connected_neighbors = MCP.arr(connected),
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
