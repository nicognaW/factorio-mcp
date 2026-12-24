-- plan_outpost: Fair-play compact mining outpost layout compiler on charted ore patches.
-- Scans a charted resource patch and generates a high-density double-row electric-mining-drill array
-- feeding shared central belts with full electric-pole coverage (underground-belt gaps for small poles
-- or inline poles for medium poles), skipping water/cliffs/existing buildings.
-- Strictly zero-cheat: read-only geometric planner; build via ai_place / ai_build_blueprint / ai_place_ghosts.
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local resource = args.resource or args.name or "iron-ore"
if not prototypes.entity[resource] then
  return { ok = false, reason = "unknown_resource", resource = resource }
end
local drill_name = args.drill_name or "electric-mining-drill"
local belt_name = args.belt_name or "transport-belt"
local pole_name = args.pole_name or "small-electric-pole"
local d_proto = prototypes.entity[drill_name]
local b_proto = prototypes.entity[belt_name]
local p_proto = prototypes.entity[pole_name]
if not d_proto or d_proto.type ~= "mining-drill" then return { ok = false, reason = "unknown_drill", drill_name = drill_name } end
if not b_proto or b_proto.type ~= "transport-belt" then return { ok = false, reason = "unknown_belt", belt_name = belt_name } end
if not p_proto or p_proto.type ~= "electric-pole" then return { ok = false, reason = "unknown_pole", pole_name = pole_name } end

local ug_name = "underground-belt"
if belt_name == "fast-transport-belt" then ug_name = "fast-underground-belt"
elseif belt_name == "express-transport-belt" then ug_name = "express-underground-belt"
elseif belt_name == "turbo-transport-belt" then ug_name = "turbo-underground-belt" end

local out_dir_str = string.lower(tostring(args.output_direction or "south"))
if out_dir_str ~= "north" and out_dir_str ~= "south" and out_dir_str ~= "east" and out_dir_str ~= "west" then
  out_dir_str = "south"
end
local max_drills = math.max(1, math.min(64, math.floor(tonumber(args.max_drills) or 24)))
local search_r = math.max(16, math.min(256, tonumber(args.radius) or 120))

-- Reference center: explicit position/x/y, else AI Engineer position, else player position
local ref_x, ref_y = tonumber(args.x), tonumber(args.y)
if (ref_x == nil or ref_y == nil) and type(args.position) == "table" then
  ref_x = tonumber(args.position.x or args.position[1])
  ref_y = tonumber(args.position.y or args.position[2])
end
if ref_x == nil or ref_y == nil then
  local agents = storage and storage.__factorio_mcp_agents
  local rec = agents and agents[args.agent_id or "ai"]
  if rec and rec.entity and rec.entity.valid then
    ref_x, ref_y = rec.entity.position.x, rec.entity.position.y
  else
    local pl = MCP.player(args, true)
    ref_x, ref_y = (pl and pl.position.x or 0), (pl and pl.position.y or 0)
  end
end

-- Find charted ore tiles in search radius and isolate the nearest contiguous patch
local res_ents = surface.find_entities_filtered({
  name = resource,
  area = { { ref_x - search_r, ref_y - search_r }, { ref_x + search_r, ref_y + search_r } },
})
local seed_e, best_d2 = nil, math.huge
local all_ore = {}
local function tkey(tx, ty) return tx * 100000 + ty end

for _, e in ipairs(res_ents) do
  if e.valid and (not fair or MCP.is_charted(surface, force, e.position.x, e.position.y)) then
    local tx, ty = math.floor(e.position.x), math.floor(e.position.y)
    all_ore[tkey(tx, ty)] = e.amount or 1
    local d2 = (e.position.x - ref_x)^2 + (e.position.y - ref_y)^2
    if d2 < best_d2 then best_d2 = d2; seed_e = { x = tx, y = ty } end
  end
end

if not seed_e then
  return { ok = false, reason = "no_charted_resource_found", resource = resource, center = { x = MCP.round(ref_x, 1), y = MCP.round(ref_y, 1) }, radius = search_r }
end

-- Flood-fill connected patch around seed tile (capped at 1600 tiles)
local patch = {}
local queue = { seed_e }
local qi = 1
patch[tkey(seed_e.x, seed_e.y)] = true
local minx, miny, maxx, maxy = seed_e.x, seed_e.y, seed_e.x, seed_e.y
local patch_tiles = 0
local total_ore = 0

while qi <= #queue and patch_tiles < 1600 do
  local cur = queue[qi]; qi = qi + 1
  patch_tiles = patch_tiles + 1
  total_ore = total_ore + (all_ore[tkey(cur.x, cur.y)] or 0)
  if cur.x < minx then minx = cur.x end
  if cur.y < miny then miny = cur.y end
  if cur.x > maxx then maxx = cur.x end
  if cur.y > maxy then maxy = cur.y end
  for _, d in ipairs({ { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }) do
    local nx, ny = cur.x + d[1], cur.y + d[2]
    local nk = tkey(nx, ny)
    if all_ore[nk] and not patch[nk] then
      patch[nk] = true
      queue[#queue + 1] = { x = nx, y = ny }
    end
  end
end

-- Helper: check if 3x3 drill centered at (cx + 0.5, cy + 0.5) covers at least 1 ore tile in its 5x5 mining area
-- and can be placed cleanly (respecting water/cliffs/existing buildings)
local function drill_ore_count(cx, cy)
  local cnt = 0
  for dy = -2, 2 do
    for dx = -2, 2 do
      if patch[tkey(cx + dx, cy + dy)] then cnt = cnt + 1 end
    end
  end
  return cnt
end

local function can_place(name, px, py, dir)
  if fair and not MCP.is_charted(surface, force, px, py) then return false end
  return surface.can_place_entity({
    name = name,
    position = { px, py },
    direction = dir or defines.direction.north,
    force = force,
    build_check_type = defines.build_check_type.manual,
  })
end

-- Compact double-row layout:
-- For vertical belts (north/south): lanes repeat every 7 tiles in X:
--   left drill col at lx (3 wide: lx-1..lx+1), facing EAST onto belt at lx+2,
--   right drill col at lx+4 (3 wide: lx+3..lx+5), facing WEST onto belt at lx+2.
--   Drills spaced every 3 tiles along Y (zero wasted gap!).
--   Poles placed along the belt corridor using underground-belt gaps every 6 tiles (for small-electric-pole)
--   or every 7 tiles (for medium-electric-pole), covering BOTH left and right drill rows cleanly!
-- For horizontal belts (east/west): transposed (X <-> Y).
local is_vertical = (out_dir_str == "north" or out_dir_str == "south")
local belt_dir = defines.direction[out_dir_str]
local d_dir_a = is_vertical and defines.direction.east or defines.direction.south
local d_dir_b = is_vertical and defines.direction.west or defines.direction.north

local entities = {}
local bom = {}
local function push_ent(e)
  entities[#entities + 1] = e
  bom[e.name] = (bom[e.name] or 0) + 1
end

local drills_placed = 0
local output_ends = {}
-- Stride 6 keeps every pole strictly OFF drill drop tiles (min_along + 3*k) while covering 100% of drills!
local pole_stride = 6

local primary_min = is_vertical and minx or miny
local primary_max = is_vertical and maxx or maxy
local along_min = is_vertical and miny or minx
local along_max = is_vertical and maxy or maxx

local lane_start = primary_min + 1
while lane_start <= primary_max + 1 and drills_placed < max_drills do
  local belt_coord = lane_start + 2
  local row_b_coord = lane_start + 4
  local lane_drills = {}
  local min_along, max_along = nil, nil

  local pos_a = along_min + 1
  while pos_a <= along_max + 1 and drills_placed < max_drills do
    -- Try side A drill (left / top)
    local ax = is_vertical and (lane_start + 0.5) or (pos_a + 0.5)
    local ay = is_vertical and (pos_a + 0.5) or (lane_start + 0.5)
    if drill_ore_count(math.floor(ax), math.floor(ay)) > 0 and can_place(drill_name, ax, ay, d_dir_a) then
      lane_drills[#lane_drills + 1] = { name = drill_name, x = ax, y = ay, direction = MCP.dir(d_dir_a) }
      drills_placed = drills_placed + 1
      if not min_along or pos_a < min_along then min_along = pos_a end
      if not max_along or pos_a > max_along then max_along = pos_a end
    end
    -- Try side B drill (right / bottom)
    if drills_placed < max_drills then
      local bx_ = is_vertical and (row_b_coord + 0.5) or (pos_a + 0.5)
      local by_ = is_vertical and (pos_a + 0.5) or (row_b_coord + 0.5)
      if drill_ore_count(math.floor(bx_), math.floor(by_)) > 0 and can_place(drill_name, bx_, by_, d_dir_b) then
        lane_drills[#lane_drills + 1] = { name = drill_name, x = bx_, y = by_, direction = MCP.dir(d_dir_b) }
        drills_placed = drills_placed + 1
        if not min_along or pos_a < min_along then min_along = pos_a end
        if not max_along or pos_a > max_along then max_along = pos_a end
      end
    end
    pos_a = pos_a + 3
  end

  if #lane_drills > 0 and min_along and max_along then
    for _, dr in ipairs(lane_drills) do push_ent(dr) end
    -- Extend collection belt 2 tiles past the output end for clean bus hookup
    local b_start = min_along - 1
    local b_end = max_along + 1
    if out_dir_str == "south" or out_dir_str == "east" then
      b_end = b_end + 2
    else
      b_start = b_start - 2
    end

    -- Place shared central belt with underground-belt gaps for inline poles every `pole_stride` (6) tiles!
    -- Offset by +1 (forward) or -1 (reverse) from `min_along` so poles ALWAYS land between drill drop tiles
    -- (`min_along + 3*k`) and NEVER block any mining drill's output spout!
    local ug_dir_forward = (out_dir_str == "south" or out_dir_str == "east")
    local pole_slots = {}
    local idx = ug_dir_forward and (min_along + 1) or (min_along - 1)
    while idx <= b_end - 1 do
      if idx >= b_start + 1 then
        pole_slots[idx] = true
      end
      idx = idx + pole_stride
    end
    -- Ensure at least one pole if the lane is short (still off drill drop tile)
    if next(pole_slots) == nil then
      local fb = ug_dir_forward and (min_along + 1) or (min_along - 1)
      if fb >= b_start + 1 and fb <= b_end - 1 then
        pole_slots[fb] = true
      end
    end
    for s_c = b_start, b_end do
      local bx_ = is_vertical and (belt_coord + 0.5) or (s_c + 0.5)
      local by_ = is_vertical and (s_c + 0.5) or (belt_coord + 0.5)
      if pole_slots[s_c] then
        if can_place(pole_name, bx_, by_, defines.direction.north) then
          push_ent({ name = pole_name, x = bx_, y = by_ })
        end
      elseif pole_slots[s_c + 1] then
        -- Tile right before a pole slot: underground input (if flowing +) or output (if flowing -)
        local ut = ug_dir_forward and "input" or "output"
        if can_place(ug_name, bx_, by_, belt_dir) then
          push_ent({ name = ug_name, x = bx_, y = by_, direction = MCP.dir(belt_dir), type = ut })
        end
      elseif pole_slots[s_c - 1] then
        -- Tile right after a pole slot: underground output (if flowing +) or input (if flowing -)
        local ut = ug_dir_forward and "output" or "input"
        if can_place(ug_name, bx_, by_, belt_dir) then
          push_ent({ name = ug_name, x = bx_, y = by_, direction = MCP.dir(belt_dir), type = ut })
        end
      else
        if can_place(belt_name, bx_, by_, belt_dir) then
          push_ent({ name = belt_name, x = bx_, y = by_, direction = MCP.dir(belt_dir) })
        end
      end
    end

    local end_c = ug_dir_forward and b_end or b_start
    output_ends[#output_ends + 1] = {
      x = is_vertical and (belt_coord + 0.5) or (end_c + 0.5),
      y = is_vertical and (end_c + 0.5) or (belt_coord + 0.5),
      direction = out_dir_str,
    }
  end

  lane_start = lane_start + 7
end

local rate_per_drill = 0.5 -- vanilla electric-mining-drill = 0.5 ore/s (stone/coal/iron/copper)
pcall(function()
  if d_proto.mining_speed then rate_per_drill = d_proto.mining_speed end
end)

if args._stream_fx and drills_placed > 0 then
  MCP.fx_area(
    surface, force,
    { { minx - 1, miny - 1 }, { maxx + 2, maxy + 2 } },
    string.format("[AI] 矿区布局规划 (%d台 %s)", drills_placed, MCP.cn_name(resource)),
    { r = 0.25, g = 0.92, b = 0.72, a = 0.90 },
    300
  )
end

return {
  ok = true,
  resource = resource,
  patch_tiles = patch_tiles,
  patch_total_ore = total_ore,
  patch_bounds = { left_top = { x = minx, y = miny }, right_bottom = { x = maxx + 1, y = maxy + 1 } },
  drills_planned = drills_placed,
  estimated_ore_per_sec = MCP.round(drills_placed * rate_per_drill, 2),
  estimated_ore_per_min = MCP.round(drills_placed * rate_per_drill * 60, 1),
  output_direction = out_dir_str,
  output_belt_ends = MCP.arr(output_ends),
  entity_count = #entities,
  bom = bom,
  entities = MCP.arr(entities),
  note = "Ready to feed directly into ai_build_blueprint(entities=...), ai_fetch_items(items=bom), or blueprint_create(entities=...).",
}
