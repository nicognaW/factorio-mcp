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

function MCP.is_charted(surface, force, x, y)
  local cx, cy = math.floor(x / 32), math.floor(y / 32)
  local key = (surface.index * 1000003 + cx) * 1000003 + cy
  local v = _chart_cache[key]
  if v == nil then
    v = force.is_chunk_charted(surface, { cx, cy }) and true or false
    _chart_cache[key] = v
  end
  return v
end

function MCP.is_visible(surface, force, x, y)
  local cx, cy = math.floor(x / 32), math.floor(y / 32)
  local key = (surface.index * 1000003 + cx) * 1000003 + cy
  local v = _vis_cache[key]
  if v == nil then
    v = force.is_chunk_visible(surface, { cx, cy }) and true or false
    _vis_cache[key] = v
  end
  return v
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
-- Uses sleek hollow corner brackets only (never filled tint rects that wash out the screen).
function MCP.fx_area(surface, force, area, label, color, ttl)
  if not area or not surface or not rendering then return end
  pcall(function()
    local lt = area.left_top or area[1]
    local rb = area.right_bottom or area[2]
    local x1, y1 = lt.x or lt[1], lt.y or lt[2]
    local x2, y2 = rb.x or rb[1], rb.y or rb[2]
    local c0 = color or { r = 0.95, g = 0.65, b = 0.18, a = 0.85 }
    local a = c0.a or 0.85
    -- Factorio LuaRendering expects premultiplied alpha
    local col = { r = (c0.r or 0.95) * a, g = (c0.g or 0.65) * a, b = (c0.b or 0.18) * a, a = a }
    local life = ttl or 180
    local w, h = math.abs(x2 - x1), math.abs(y2 - y1)
    local arm = math.max(1.5, math.min(6.0, math.min(w, h) * 0.22))
    local forces = force and { force } or nil
    local function seg(ax, ay, bx, by)
      rendering.draw_line({
        color = col,
        width = 2.5,
        from = { ax, ay },
        to = { bx, by },
        surface = surface,
        forces = forces,
        time_to_live = life,
      })
    end
    -- 4 clean tactical corner brackets (no full-screen tint)
    seg(x1, y1, x1 + arm, y1)
    seg(x1, y1, x1, y1 + arm)
    seg(x2, y1, x2 - arm, y1)
    seg(x2, y1, x2, y1 + arm)
    seg(x1, y2, x1 + arm, y2)
    seg(x1, y2, x1, y2 - arm)
    seg(x2, y2, x2 - arm, y2)
    seg(x2, y2, x2, y2 - arm)
    if label and label ~= "" then
      rendering.draw_text({
        text = label,
        surface = surface,
        target = { x1 + 0.5, y1 - 0.8 },
        color = col,
        scale = 1.25,
        forces = forces,
        time_to_live = life,
      })
    end
  end)
end

function MCP.fx_entity(surface, force, e, label, color, ttl)
  if not e or not e.valid or not surface or not rendering then return end
  pcall(function()
    local c0 = color or { r = 0.95, g = 0.68, b = 0.2, a = 0.9 }
    local a = c0.a or 0.9
    local col = { r = (c0.r or 0.95) * a, g = (c0.g or 0.68) * a, b = (c0.b or 0.2) * a, a = a }
    local life = ttl or 210
    local bb = e.bounding_box
    local rad = 1.2
    if bb then
      local w = (bb.right_bottom.x - bb.left_top.x)
      local h = (bb.right_bottom.y - bb.left_top.y)
      rad = math.max(0.8, math.max(w, h) * 0.62)
    end
    rendering.draw_circle({
      color = col,
      radius = rad,
      width = 2.5,
      filled = false,
      target = e,
      surface = surface,
      forces = force and { force } or nil,
      time_to_live = life,
    })
    if label and label ~= "" then
      rendering.draw_text({
        text = label,
        surface = surface,
        target = { entity = e, offset = { 0, -(rad + 0.6) } },
        color = col,
        scale = 1.2,
        alignment = "center",
        forces = force and { force } or nil,
        time_to_live = life,
      })
    end
  end)
end

function MCP.fx_banner(force, label, color, ttl)
  if not label or label == "" or not rendering then return end
  pcall(function()
    local c0 = color or { r = 0.95, g = 0.68, b = 0.2, a = 0.9 }
    local a = c0.a or 0.9
    local col = { r = (c0.r or 0.95) * a, g = (c0.g or 0.68) * a, b = (c0.b or 0.2) * a, a = a }
    local life = ttl or 210
    for _, pl in pairs(game.connected_players) do
      if not force or pl.force == force then
        local target = pl.character and { entity = pl.character, offset = { 0, -2.6 } } or { pl.position.x, pl.position.y - 2.6 }
        rendering.draw_text({
          text = label,
          surface = pl.surface,
          target = target,
          color = col,
          scale = 1.35,
          alignment = "center",
          players = { pl },
          time_to_live = life,
        })
      end
    end
  end)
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
