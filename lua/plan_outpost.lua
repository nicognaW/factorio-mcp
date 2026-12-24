-- plan_outpost: Fair-play compact mining & fluid-well outpost layout compiler on charted patches.
-- Solid ore patches: high-density double-row mining-drill array feeding shared central belts with
-- underground-belt pole gaps, `exclude_mixed_ore_tiles` (default true) to prevent mixed-ore contamination,
-- incremental remaining-patch packing around existing drills/belts, and `patch_coverage_pct` reporting.
-- Fluid-well patches (crude-oil / sulfuric-acid-geyser / lithium-brine / fluorine-vent): auto-places
-- pumpjacks on charted wells + routes a pipe/pipe-to-ground collector manifold + electric poles.
-- Strictly zero-cheat: read-only geometric planner; build via ai_place / ai_build_blueprint / ai_place_ghosts.
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local resource = args.resource or args.name or "iron-ore"
local res_proto = prototypes.entity[resource]
if not res_proto then
  return { ok = false, reason = "unknown_resource", resource = resource }
end

-- Detect whether this resource is a fluid well (crude-oil, sulfuric-acid-geyser, lithium-brine, fluorine-vent, etc.)
local res_cat = nil
local is_fluid_resource = false
pcall(function()
  res_cat = res_proto.resource_category
  if type(res_cat) == "string" and string.find(string.lower(res_cat), "fluid", 1, true) then
    is_fluid_resource = true
  end
  local mp = res_proto.mineable_properties
  if mp and mp.products then
    for _, pr in ipairs(mp.products) do
      if pr.type == "fluid" then is_fluid_resource = true break end
    end
  end
end)

local drill_name = args.drill_name
if not drill_name or drill_name == "" then
  if is_fluid_resource then
    drill_name = "pumpjack"
    if not prototypes.entity[drill_name] or (res_cat and prototypes.entity[drill_name].resource_categories and not prototypes.entity[drill_name].resource_categories[res_cat]) then
      -- Fallback: find any mining-drill prototype matching this fluid resource_category
      for pname, proto in pairs(prototypes.entity) do
        if proto.type == "mining-drill" and proto.resource_categories and res_cat and proto.resource_categories[res_cat] then
          drill_name = pname
          break
        end
      end
    end
  else
    drill_name = "electric-mining-drill"
  end
end
if drill_name == "pumpjack" then is_fluid_resource = true end

local belt_name = args.belt_name or "transport-belt"
local pole_name = args.pole_name or "small-electric-pole"
local pipe_name = args.pipe_name or "pipe"
local pipe_ug_name = args.pipe_ug_name or "pipe-to-ground"
local d_proto = prototypes.entity[drill_name]
local b_proto = prototypes.entity[belt_name]
local p_proto = prototypes.entity[pole_name]
if not d_proto or d_proto.type ~= "mining-drill" then return { ok = false, reason = "unknown_drill", drill_name = drill_name } end
if not p_proto or p_proto.type ~= "electric-pole" then return { ok = false, reason = "unknown_pole", pole_name = pole_name } end
if not is_fluid_resource and (not b_proto or b_proto.type ~= "transport-belt") then
  return { ok = false, reason = "unknown_belt", belt_name = belt_name }
end

local out_dir_str = string.lower(tostring(args.output_direction or "south"))
if out_dir_str ~= "north" and out_dir_str ~= "south" and out_dir_str ~= "east" and out_dir_str ~= "west" then
  out_dir_str = "south"
end
local max_drills = math.max(1, math.min(64, math.floor(tonumber(args.max_drills) or 24)))
local search_r = math.max(16, math.min(256, tonumber(args.radius) or 120))
local exclude_mixed = (args.exclude_mixed_ore_tiles ~= false)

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

local function tkey(tx, ty) return tx * 100000 + ty end

-- ==================== FLUID-WELL OUTPOST MODE (crude-oil / geysers / vents) ====================
if is_fluid_resource then
  local spots_raw = surface.find_entities_filtered({
    name = resource,
    area = { { ref_x - search_r, ref_y - search_r }, { ref_x + search_r, ref_y + search_r } },
  })
  local charted_spots = {}
  local seed_idx, best_d2 = nil, math.huge
  for _, e in ipairs(spots_raw) do
    if e.valid and (not fair or MCP.is_charted(surface, force, e.position.x, e.position.y)) then
      local idx = #charted_spots + 1
      charted_spots[idx] = { x = e.position.x, y = e.position.y, amount = e.amount or 0 }
      local d2 = (e.position.x - ref_x)^2 + (e.position.y - ref_y)^2
      if d2 < best_d2 then best_d2 = d2; seed_idx = idx end
    end
  end
  if not seed_idx then
    return { ok = false, reason = "no_charted_resource_found", resource = resource, mode = "fluid_outpost", center = { x = MCP.round(ref_x, 1), y = MCP.round(ref_y, 1) }, radius = search_r }
  end

  -- Cluster fluid wells connected within 40 tiles of each other (oil patches are spaced apart)
  local in_cluster = { [seed_idx] = true }
  local cluster = { charted_spots[seed_idx] }
  local qi = 1
  while qi <= #cluster do
    local cur = cluster[qi]; qi = qi + 1
    for i, sp in ipairs(charted_spots) do
      if not in_cluster[i] then
        local d2 = (sp.x - cur.x)^2 + (sp.y - cur.y)^2
        if d2 <= 40 * 40 then
          in_cluster[i] = true
          cluster[#cluster + 1] = sp
        end
      end
    end
  end

  local minx, miny, maxx, maxy = math.huge, math.huge, -math.huge, -math.huge
  local total_yield = 0
  for _, sp in ipairs(cluster) do
    if sp.x < minx then minx = sp.x end
    if sp.y < miny then miny = sp.y end
    if sp.x > maxx then maxx = sp.x end
    if sp.y > maxy then maxy = sp.y end
    total_yield = total_yield + (sp.amount or 0)
  end

  -- Check existing pumpjacks already placed on this cluster
  local existing_pjs = surface.find_entities_filtered({
    force = force,
    type = "mining-drill",
    area = { { minx - 4, miny - 4 }, { maxx + 4, maxy + 4 } },
  })
  local existing_on_patch = 0
  local covered_spot = {}
  for i, sp in ipairs(cluster) do
    for _, pj in ipairs(existing_pjs) do
      if pj.valid and math.abs(pj.position.x - sp.x) <= 1.5 and math.abs(pj.position.y - sp.y) <= 1.5 then
        covered_spot[i] = true
        existing_on_patch = existing_on_patch + 1
        break
      end
    end
  end

  local entities = {}
  local bom = {}
  local occupied = {}
  local function mark_occ(tx, ty) occupied[tkey(tx, ty)] = true end
  local function is_occ(tx, ty) return occupied[tkey(tx, ty)] == true end
  local function push_ent(e)
    entities[#entities + 1] = e
    bom[e.name] = (bom[e.name] or 0) + 1
  end

  -- Pumpjack output pipe tile offsets by direction (verified on Factorio 2.1.28 prototype)
  local pj_dir_offsets = {
    { dir = defines.direction.north, name = "north", ox = 1, oy = -2 },
    { dir = defines.direction.east,  name = "east",  ox = 2, oy = 1 },
    { dir = defines.direction.south, name = "south", ox = -1, oy = 2 },
    { dir = defines.direction.west,  name = "west",  ox = -2, oy = -1 },
  }
  local cx_mid = (minx + maxx) * 0.5
  local cy_mid = (miny + maxy) * 0.5
  local is_vert = (out_dir_str == "north" or out_dir_str == "south")

  local planned_pjs = {}
  local port_tiles = {}
  for i, sp in ipairs(cluster) do
    if not covered_spot[i] and #planned_pjs < max_drills then
      local sx, sy = sp.x, sp.y
      -- Choose best valid orientation whose fluid port faces toward the manifold spine / output side
      local best_opt, best_sc = nil, math.huge
      for _, opt in ipairs(pj_dir_offsets) do
        if can_place(drill_name, sx, sy, opt.dir) then
          local px = math.floor(sx + opt.ox)
          local py = math.floor(sy + opt.oy)
          if can_place(pipe_name, px + 0.5, py + 0.5, defines.direction.north) then
            local sc = math.abs((px + 0.5) - cx_mid) + math.abs((py + 0.5) - cy_mid)
            if opt.name == out_dir_str then sc = sc - 2.0 end
            if sc < best_sc then
              best_sc = sc
              best_opt = { dir = opt.dir, dir_name = opt.name, px = px, py = py }
            end
          end
        end
      end
      if best_opt then
        local pj_ent = { name = drill_name, x = sx, y = sy, direction = best_opt.dir_name }
        push_ent(pj_ent)
        planned_pjs[#planned_pjs + 1] = pj_ent
        covered_spot[i] = true
        -- Mark 3x3 pumpjack footprint occupied so pipes/poles never collide with planned pumpjacks
        local fx, fy = math.floor(sx), math.floor(sy)
        for dy = -1, 1 do
          for dx = -1, 1 do mark_occ(fx + dx, fy + dy) end
        end
        port_tiles[#port_tiles + 1] = { x = best_opt.px, y = best_opt.py }
      end
    end
  end

  -- Route a connected pipe manifold linking all planned pumpjack output ports + 1 clean output pipe end
  local pipe_tiles = {}
  local pipe_list = {}
  local function add_pipe_tile(tx, ty)
    local k = tkey(tx, ty)
    if not pipe_tiles[k] then
      pipe_tiles[k] = { x = tx, y = ty }
      pipe_list[#pipe_list + 1] = pipe_tiles[k]
      mark_occ(tx, ty)
    end
  end

  local function pipe_tile_ok(tx, ty)
    local k = tkey(tx, ty)
    if pipe_tiles[k] then return true end
    if is_occ(tx, ty) then return false end
    return can_place(pipe_name, tx + 0.5, ty + 0.5, defines.direction.north)
  end

  local function route_pipe_bfs(sx, sy, gx, gy, bminx, bminy, bmaxx, bmaxy)
    local q = { { x = sx, y = sy } }
    local head = 1
    local sk = tkey(sx, sy)
    local prev = { [sk] = false }
    local expanded = 0
    while head <= #q and expanded < 1400 do
      local cur = q[head]; head = head + 1
      expanded = expanded + 1
      if cur.x == gx and cur.y == gy then
        local path = {}
        local p = cur
        while p do
          path[#path + 1] = p
          local pk = prev[tkey(p.x, p.y)]
          p = (pk ~= false) and pk or nil
        end
        return path
      end
      for _, d in ipairs({ { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }) do
        local nx, ny = cur.x + d[1], cur.y + d[2]
        if nx >= bminx and nx <= bmaxx and ny >= bminy and ny <= bmaxy then
          local nk = tkey(nx, ny)
          if prev[nk] == nil and ((nx == gx and ny == gy) or pipe_tile_ok(nx, ny)) then
            prev[nk] = cur
            q[#q + 1] = { x = nx, y = ny }
          end
        end
      end
    end
    return nil
  end

  local output_pipe_end = nil
  if #port_tiles > 0 then
    local bminx = math.floor(minx) - 6
    local bminy = math.floor(miny) - 6
    local bmaxx = math.floor(maxx) + 6
    local bmaxy = math.floor(maxy) + 6

    -- Seed manifold with first port tile, then connect each remaining port to the nearest already-connected pipe tile
    add_pipe_tile(port_tiles[1].x, port_tiles[1].y)
    for i = 2, #port_tiles do
      local pt = port_tiles[i]
      add_pipe_tile(pt.x, pt.y)
      local best_t, best_d = nil, math.huge
      for _, existing in ipairs(pipe_list) do
        if not (existing.x == pt.x and existing.y == pt.y) then
          local d = math.abs(existing.x - pt.x) + math.abs(existing.y - pt.y)
          if d < best_d then best_d = d; best_t = existing end
        end
      end
      if best_t then
        local path = route_pipe_bfs(pt.x, pt.y, best_t.x, best_t.y, bminx, bminy, bmaxx, bmaxy)
        if path then
          for _, step in ipairs(path) do add_pipe_tile(step.x, step.y) end
        end
      end
    end

    -- Choose output pipe end on the requested `output_direction` edge of the manifold
    local best_end = pipe_list[1]
    for _, pt in ipairs(pipe_list) do
      if out_dir_str == "south" and pt.y > best_end.y then best_end = pt
      elseif out_dir_str == "north" and pt.y < best_end.y then best_end = pt
      elseif out_dir_str == "east" and pt.x > best_end.x then best_end = pt
      elseif out_dir_str == "west" and pt.x < best_end.x then best_end = pt end
    end
    -- Extend 2 tiles outward in `output_direction` if clear
    local ex_dx = (out_dir_str == "east" and 1) or (out_dir_str == "west" and -1) or 0
    local ex_dy = (out_dir_str == "south" and 1) or (out_dir_str == "north" and -1) or 0
    for step = 1, 2 do
      local nx, ny = best_end.x + ex_dx, best_end.y + ex_dy
      if pipe_tile_ok(nx, ny) then
        add_pipe_tile(nx, ny)
        best_end = { x = nx, y = ny }
      else
        break
      end
    end
    output_pipe_end = { x = best_end.x + 0.5, y = best_end.y + 0.5, direction = out_dir_str }

    -- Compress straight non-branching pipe segments (>= 5 tiles) into `pipe-to-ground` pairs, keeping ports/corners/T-junctions as regular `pipe`!
    local port_set = {}
    for _, pt in ipairs(port_tiles) do port_set[tkey(pt.x, pt.y)] = true end
    port_set[tkey(best_end.x, best_end.y)] = true

    local function tile_deg_and_axis(tx, ty)
      local n = pipe_tiles[tkey(tx, ty - 1)] ~= nil
      local s_ = pipe_tiles[tkey(tx, ty + 1)] ~= nil
      local e_ = pipe_tiles[tkey(tx + 1, ty)] ~= nil
      local w_ = pipe_tiles[tkey(tx - 1, ty)] ~= nil
      local deg = (n and 1 or 0) + (s_ and 1 or 0) + (e_ and 1 or 0) + (w_ and 1 or 0)
      local straight_h = (deg == 2 and e_ and w_)
      local straight_v = (deg == 2 and n and s_)
      return deg, straight_h, straight_v
    end

    local skip_tile = {}
    local ug_emit = {}
    local has_ug = prototypes.entity[pipe_ug_name] ~= nil
    if has_ug then
      for _, pt in ipairs(pipe_list) do
        local k = tkey(pt.x, pt.y)
        if not skip_tile[k] and not port_set[k] then
          local _, sh, sv = tile_deg_and_axis(pt.x, pt.y)
          if sh or sv then
            local dx, dy = sh and 1 or 0, sv and 1 or 0
            -- Only start a run from the smallest coordinate of the straight segment
            local pk = tkey(pt.x - dx, pt.y - dy)
            local prev_is_same = false
            if pipe_tiles[pk] and not port_set[pk] then
              local _, psh, psv = tile_deg_and_axis(pt.x - dx, pt.y - dy)
              prev_is_same = (sh and psh) or (sv and psv)
            end
            if not prev_is_same then
              local run = {}
              local rx, ry = pt.x, pt.y
              while true do
                local rk = tkey(rx, ry)
                if not pipe_tiles[rk] or port_set[rk] or skip_tile[rk] then break end
                local _, rsh, rsv = tile_deg_and_axis(rx, ry)
                if not ((sh and rsh) or (sv and rsv)) then break end
                run[#run + 1] = { x = rx, y = ry }
                rx, ry = rx + dx, ry + dy
              end
              if #run >= 4 then
                local idx = 1
                while idx + 3 <= #run do
                  local seg_end = math.min(#run, idx + 10)
                  local a, b = run[idx], run[seg_end]
                  local dir_a = sh and "west" or "north"
                  local dir_b = sh and "east" or "south"
                  ug_emit[tkey(a.x, a.y)] = { name = pipe_ug_name, x = a.x + 0.5, y = a.y + 0.5, direction = dir_a }
                  ug_emit[tkey(b.x, b.y)] = { name = pipe_ug_name, x = b.x + 0.5, y = b.y + 0.5, direction = dir_b }
                  for m = idx + 1, seg_end - 1 do
                    skip_tile[tkey(run[m].x, run[m].y)] = true
                  end
                  idx = seg_end + 1
                end
              end
            end
          end
        end
      end
    end

    for _, pt in ipairs(pipe_list) do
      local k = tkey(pt.x, pt.y)
      if ug_emit[k] then
        push_ent(ug_emit[k])
      elseif not skip_tile[k] then
        push_ent({ name = pipe_name, x = pt.x + 0.5, y = pt.y + 0.5 })
      end
    end
  end

  -- Place electric poles covering every planned pumpjack
  local supply_r = 2.5
  pcall(function() supply_r = p_proto.get_supply_area_distance() end)
  local placed_poles = {}
  for _, pj in ipairs(planned_pjs) do
    local covered = false
    for _, po in ipairs(placed_poles) do
      if math.abs(po.x - pj.x) <= supply_r + 1.0 and math.abs(po.y - pj.y) <= supply_r + 1.0 then
        covered = true
        break
      end
    end
    if not covered then
      local best_p = nil
      local fx, fy = math.floor(pj.x), math.floor(pj.y)
      for rad = 2, math.max(2, math.floor(supply_r + 1)) do
        for dy = -rad, rad do
          for dx = -rad, rad do
            if math.abs(dx) == rad or math.abs(dy) == rad then
              local tx, ty = fx + dx, fy + dy
              if not is_occ(tx, ty) and can_place(pole_name, tx + 0.5, ty + 0.5, defines.direction.north) then
                best_p = { name = pole_name, x = tx + 0.5, y = ty + 0.5 }
                mark_occ(tx, ty)
                break
              end
            end
          end
          if best_p then break end
        end
        if best_p then break end
      end
      if best_p then
        push_ent(best_p)
        placed_poles[#placed_poles + 1] = best_p
      end
    end
  end

  local total_spots = #cluster
  local covered_after = 0
  for i = 1, total_spots do if covered_spot[i] then covered_after = covered_after + 1 end end
  local exist_pct = (total_spots > 0) and MCP.round((existing_on_patch / total_spots) * 100, 1) or 0
  local cov_pct = (total_spots > 0) and MCP.round((covered_after / total_spots) * 100, 1) or 0

  if args._stream_fx and #planned_pjs > 0 then
    MCP.fx_area(
      surface, force,
      { { minx - 2, miny - 2 }, { maxx + 2, maxy + 2 } },
      string.format("[AI] 油田管网规划 (%d台 %s)", #planned_pjs, MCP.cn_name(drill_name)),
      { r = 0.25, g = 0.85, b = 1.0, a = 0.90 },
      300
    )
  end

  return {
    ok = true,
    mode = "fluid_outpost",
    resource = resource,
    drill_name = drill_name,
    fluid_spots_total = total_spots,
    patch_total_yield = total_yield,
    patch_bounds = { left_top = { x = MCP.round(minx, 1), y = MCP.round(miny, 1) }, right_bottom = { x = MCP.round(maxx, 1), y = MCP.round(maxy, 1) } },
    existing_drills_on_patch = existing_on_patch,
    existing_coverage_pct = exist_pct,
    drills_planned = #planned_pjs,
    pumpjacks_planned = #planned_pjs,
    patch_coverage_pct = cov_pct,
    output_direction = out_dir_str,
    output_pipe_end = output_pipe_end,
    entity_count = #entities,
    bom = bom,
    entities = MCP.arr(entities),
    note = "Fluid-well outpost layout ready for ai_build_blueprint(entities=...) or ai_fetch_items(items=bom).",
  }
end

-- ==================== SOLID-ORE OUTPOST MODE ====================
local ug_name = "underground-belt"
if belt_name == "fast-transport-belt" then ug_name = "fast-underground-belt"
elseif belt_name == "express-transport-belt" then ug_name = "express-underground-belt"
elseif belt_name == "turbo-transport-belt" then ug_name = "turbo-underground-belt" end

-- Find charted ore tiles in search radius and isolate the nearest contiguous patch
local res_ents = surface.find_entities_filtered({
  name = resource,
  area = { { ref_x - search_r, ref_y - search_r }, { ref_x + search_r, ref_y + search_r } },
})
local seed_e, best_d2 = nil, math.huge
local all_ore = {}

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
local patch_coords = {}
local queue = { seed_e }
local qi = 1
patch[tkey(seed_e.x, seed_e.y)] = true
local minx, miny, maxx, maxy = seed_e.x, seed_e.y, seed_e.x, seed_e.y
local patch_tiles = 0
local total_ore = 0

while qi <= #queue and patch_tiles < 1600 do
  local cur = queue[qi]; qi = qi + 1
  patch_tiles = patch_tiles + 1
  patch_coords[patch_tiles] = cur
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

-- Determine actual mining half-radius from drill prototype (e.g. 2 for 5x5 electric-mining-drill)
local drill_mine_r = 2
pcall(function()
  if type(d_proto.mining_drill_radius) == "number" and d_proto.mining_drill_radius > 0 then
    drill_mine_r = math.max(1, math.floor(d_proto.mining_drill_radius))
  end
end)

-- Scan foreign resources in patch bbox + margin for `exclude_mixed_ore_tiles`
local foreign_ore = {}
local foreign_resources_adjacent = {}
if exclude_mixed then
  local all_near_res = surface.find_entities_filtered({
    type = "resource",
    area = { { minx - drill_mine_r - 2, miny - drill_mine_r - 2 }, { maxx + drill_mine_r + 3, maxy + drill_mine_r + 3 } },
  })
  for _, re in ipairs(all_near_res) do
    if re.valid and re.name ~= resource and (not fair or MCP.is_charted(surface, force, re.position.x, re.position.y)) then
      local tx, ty = math.floor(re.position.x), math.floor(re.position.y)
      foreign_ore[tkey(tx, ty)] = re.name
      foreign_resources_adjacent[re.name] = true
    end
  end
end

-- Scan existing own-force mining drills covering this patch for incremental packing & `patch_coverage_pct`
local covered_existing = {}
local covered_all = {}
local existing_drills_on_patch = 0
local existing_covered_tiles = 0
pcall(function()
  local exist = surface.find_entities_filtered({
    force = force,
    type = "mining-drill",
    area = { { minx - 6, miny - 6 }, { maxx + 7, maxy + 7 } },
  })
  for _, dr in ipairs(exist) do
    if dr.valid and (not fair or MCP.can_see(surface, force, dr)) then
      local er = 2
      pcall(function()
        if dr.prototype and type(dr.prototype.mining_drill_radius) == "number" then
          er = math.max(1, math.floor(dr.prototype.mining_drill_radius))
        end
      end)
      local dcx, dcy = math.floor(dr.position.x), math.floor(dr.position.y)
      local touches = false
      for dy = -er, er do
        for dx = -er, er do
          local tk = tkey(dcx + dx, dcy + dy)
          if patch[tk] then
            touches = true
            if not covered_existing[tk] then
              covered_existing[tk] = true
              covered_all[tk] = true
              existing_covered_tiles = existing_covered_tiles + 1
            end
          end
        end
      end
      if touches then existing_drills_on_patch = existing_drills_on_patch + 1 end
    end
  end
end)

local incremental = (args.incremental == true) or (args.incremental ~= false and existing_drills_on_patch > 0)
local skipped_mixed_ore_count = 0
local skipped_mixed_ore_samples = {}

-- Inspect a drill footprint centered at (cx + 0.5, cy + 0.5)
local function inspect_drill_cell(cx, cy)
  local ore_cnt, uncov_cnt = 0, 0
  local has_foreign, f_name = false, nil
  for dy = -drill_mine_r, drill_mine_r do
    for dx = -drill_mine_r, drill_mine_r do
      local tk = tkey(cx + dx, cy + dy)
      if patch[tk] then
        ore_cnt = ore_cnt + 1
        if not covered_all[tk] then uncov_cnt = uncov_cnt + 1 end
      elseif exclude_mixed and foreign_ore[tk] then
        has_foreign = true
        f_name = foreign_ore[tk]
      end
    end
  end
  return ore_cnt, uncov_cnt, has_foreign, f_name
end

local new_tiles_covered = 0
local function mark_drill_covered(cx, cy)
  for dy = -drill_mine_r, drill_mine_r do
    for dx = -drill_mine_r, drill_mine_r do
      local tk = tkey(cx + dx, cy + dy)
      if patch[tk] and not covered_all[tk] then
        covered_all[tk] = true
        new_tiles_covered = new_tiles_covered + 1
      end
    end
  end
end

local function accept_drill(cx, cy, ax, ay, dir)
  local ore_cnt, uncov_cnt, has_foreign, f_name = inspect_drill_cell(cx, cy)
  if ore_cnt <= 0 then return false end
  if incremental and uncov_cnt <= 0 then return false end
  if not can_place(drill_name, ax, ay, dir) then return false end
  if exclude_mixed and has_foreign then
    skipped_mixed_ore_count = skipped_mixed_ore_count + 1
    if #skipped_mixed_ore_samples < 12 then
      skipped_mixed_ore_samples[#skipped_mixed_ore_samples + 1] = { x = ax, y = ay, foreign_resource = f_name }
    end
    return false
  end
  return true
end

local is_vertical = (out_dir_str == "north" or out_dir_str == "south")
local belt_dir = defines.direction[out_dir_str]
local d_dir_a = is_vertical and defines.direction.east or defines.direction.south
local d_dir_b = is_vertical and defines.direction.west or defines.direction.north

local entities = {}
local bom = {}
local planned_occ = {}
local function mark_planned_box(cx, cy, half)
  for dy = -half, half do
    for dx = -half, half do planned_occ[tkey(cx + dx, cy + dy)] = true end
  end
end
local function box_free(cx, cy, half)
  for dy = -half, half do
    for dx = -half, half do
      if planned_occ[tkey(cx + dx, cy + dy)] then return false end
    end
  end
  return true
end
local function push_ent(e)
  entities[#entities + 1] = e
  bom[e.name] = (bom[e.name] or 0) + 1
end

local drills_placed = 0
local output_ends = {}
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
    local ax = is_vertical and (lane_start + 0.5) or (pos_a + 0.5)
    local ay = is_vertical and (pos_a + 0.5) or (lane_start + 0.5)
    local acx, acy = math.floor(ax), math.floor(ay)
    if box_free(acx, acy, 1) and accept_drill(acx, acy, ax, ay, d_dir_a) then
      lane_drills[#lane_drills + 1] = { name = drill_name, x = ax, y = ay, direction = MCP.dir(d_dir_a) }
      mark_planned_box(acx, acy, 1)
      mark_drill_covered(acx, acy)
      drills_placed = drills_placed + 1
      if not min_along or pos_a < min_along then min_along = pos_a end
      if not max_along or pos_a > max_along then max_along = pos_a end
    end
    if drills_placed < max_drills then
      local bx_ = is_vertical and (row_b_coord + 0.5) or (pos_a + 0.5)
      local by_ = is_vertical and (pos_a + 0.5) or (row_b_coord + 0.5)
      local bcx, bcy = math.floor(bx_), math.floor(by_)
      if box_free(bcx, bcy, 1) and accept_drill(bcx, bcy, bx_, by_, d_dir_b) then
        lane_drills[#lane_drills + 1] = { name = drill_name, x = bx_, y = by_, direction = MCP.dir(d_dir_b) }
        mark_planned_box(bcx, bcy, 1)
        mark_drill_covered(bcx, bcy)
        drills_placed = drills_placed + 1
        if not min_along or pos_a < min_along then min_along = pos_a end
        if not max_along or pos_a > max_along then max_along = pos_a end
      end
    end
    pos_a = pos_a + 3
  end

  if #lane_drills > 0 and min_along and max_along then
    for _, dr in ipairs(lane_drills) do push_ent(dr) end
    local b_start = min_along - 1
    local b_end = max_along + 1
    if out_dir_str == "south" or out_dir_str == "east" then
      b_end = b_end + 2
    else
      b_start = b_start - 2
    end

    local ug_dir_forward = (out_dir_str == "south" or out_dir_str == "east")
    local pole_slots = {}
    local idx = ug_dir_forward and (min_along + 1) or (min_along - 1)
    while idx <= b_end - 1 do
      if idx >= b_start + 1 then pole_slots[idx] = true end
      idx = idx + pole_stride
    end
    if next(pole_slots) == nil then
      local fb = ug_dir_forward and (min_along + 1) or (min_along - 1)
      if fb >= b_start + 1 and fb <= b_end - 1 then pole_slots[fb] = true end
    end
    for s_c = b_start, b_end do
      local bx_ = is_vertical and (belt_coord + 0.5) or (s_c + 0.5)
      local by_ = is_vertical and (s_c + 0.5) or (belt_coord + 0.5)
      local bcx, bcy = math.floor(bx_), math.floor(by_)
      if pole_slots[s_c] then
        if not planned_occ[tkey(bcx, bcy)] and can_place(pole_name, bx_, by_, defines.direction.north) then
          push_ent({ name = pole_name, x = bx_, y = by_ })
          planned_occ[tkey(bcx, bcy)] = true
        end
      elseif pole_slots[s_c + 1] then
        local ut = ug_dir_forward and "input" or "output"
        if not planned_occ[tkey(bcx, bcy)] and can_place(ug_name, bx_, by_, belt_dir) then
          push_ent({ name = ug_name, x = bx_, y = by_, direction = MCP.dir(belt_dir), type = ut })
          planned_occ[tkey(bcx, bcy)] = true
        end
      elseif pole_slots[s_c - 1] then
        local ut = ug_dir_forward and "output" or "input"
        if not planned_occ[tkey(bcx, bcy)] and can_place(ug_name, bx_, by_, belt_dir) then
          push_ent({ name = ug_name, x = bx_, y = by_, direction = MCP.dir(belt_dir), type = ut })
          planned_occ[tkey(bcx, bcy)] = true
        end
      else
        if not planned_occ[tkey(bcx, bcy)] and can_place(belt_name, bx_, by_, belt_dir) then
          push_ent({ name = belt_name, x = bx_, y = by_, direction = MCP.dir(belt_dir) })
          planned_occ[tkey(bcx, bcy)] = true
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

-- Incremental residual pass: when partially mined starter patches block the strict 7-tile lane grid,
-- greedily pack additional drills onto remaining uncovered ore tiles with a clean drop tile & pole!
local residual_drills_planned = 0
if incremental and drills_placed < max_drills then
  local dir_candidates = {
    { dir = belt_dir, dx = (out_dir_str == "east" and 2) or (out_dir_str == "west" and -2) or 0, dy = (out_dir_str == "south" and 2) or (out_dir_str == "north" and -2) or 0 },
    { dir = d_dir_a,  dx = is_vertical and 2 or 0, dy = is_vertical and 0 or 2 },
    { dir = d_dir_b,  dx = is_vertical and -2 or 0, dy = is_vertical and 0 or -2 },
  }
  for _, tile in ipairs(patch_coords) do
    if drills_placed >= max_drills then break end
    local tk = tkey(tile.x, tile.y)
    if not covered_all[tk] then
      local cx, cy = tile.x, tile.y
      if box_free(cx, cy, 1) then
        local px, py = cx + 0.5, cy + 0.5
        for _, cand in ipairs(dir_candidates) do
          local dtx, dty = cx + cand.dx, cy + cand.dy
          if not planned_occ[tkey(dtx, dty)] and accept_drill(cx, cy, px, py, cand.dir) then
            -- Verify drop tile is either an existing belt or can hold a belt
            local drop_ok = can_place(belt_name, dtx + 0.5, dty + 0.5, belt_dir)
            if not drop_ok then
              local ex_b = surface.find_entities_filtered({ force = force, type = "transport-belt", position = { dtx + 0.5, dty + 0.5 }, radius = 0.4 })
              drop_ok = (#ex_b > 0)
            end
            if drop_ok then
              push_ent({ name = drill_name, x = px, y = py, direction = MCP.dir(cand.dir) })
              mark_planned_box(cx, cy, 1)
              mark_drill_covered(cx, cy)
              drills_placed = drills_placed + 1
              residual_drills_planned = residual_drills_planned + 1
              if can_place(belt_name, dtx + 0.5, dty + 0.5, belt_dir) then
                push_ent({ name = belt_name, x = dtx + 0.5, y = dty + 0.5, direction = MCP.dir(belt_dir) })
                planned_occ[tkey(dtx, dty)] = true
                output_ends[#output_ends + 1] = { x = dtx + 0.5, y = dty + 0.5, direction = out_dir_str }
              end
              break
            end
          end
        end
      end
    end
  end
end

local rate_per_drill = 0.5
pcall(function()
  if d_proto.mining_speed then rate_per_drill = d_proto.mining_speed end
end)

local total_covered_tiles = existing_covered_tiles + new_tiles_covered
local existing_coverage_pct = (patch_tiles > 0) and MCP.round((existing_covered_tiles / patch_tiles) * 100, 1) or 0
local patch_coverage_pct = (patch_tiles > 0) and MCP.round((total_covered_tiles / patch_tiles) * 100, 1) or 0
local adj_list = {}
for fn, _ in pairs(foreign_resources_adjacent) do adj_list[#adj_list + 1] = fn end
table.sort(adj_list)

if args._stream_fx and drills_placed > 0 then
  MCP.fx_area(
    surface, force,
    { { minx - 1, miny - 1 }, { maxx + 2, maxy + 2 } },
    string.format("[AI] 矿区布局规划 (%d台 %s · 覆盖 %.0f%%)", drills_placed, MCP.cn_name(resource), patch_coverage_pct),
    { r = 0.25, g = 0.92, b = 0.72, a = 0.90 },
    300
  )
end

return {
  ok = true,
  mode = "solid_outpost",
  resource = resource,
  drill_name = drill_name,
  patch_tiles = patch_tiles,
  patch_total_ore = total_ore,
  patch_bounds = { left_top = { x = minx, y = miny }, right_bottom = { x = maxx + 1, y = maxy + 1 } },
  incremental = incremental,
  existing_drills_on_patch = existing_drills_on_patch,
  existing_coverage_pct = existing_coverage_pct,
  new_tiles_covered = new_tiles_covered,
  patch_coverage_pct = patch_coverage_pct,
  exclude_mixed_ore_tiles = exclude_mixed,
  adjacent_foreign_resources = (#adj_list > 0) and MCP.arr(adj_list) or nil,
  skipped_mixed_ore_count = skipped_mixed_ore_count,
  skipped_mixed_ore_samples = (#skipped_mixed_ore_samples > 0) and MCP.arr(skipped_mixed_ore_samples) or nil,
  drills_planned = drills_placed,
  residual_drills_planned = (residual_drills_planned > 0) and residual_drills_planned or nil,
  estimated_ore_per_sec = MCP.round(drills_placed * rate_per_drill, 2),
  estimated_ore_per_min = MCP.round(drills_placed * rate_per_drill * 60, 1),
  output_direction = out_dir_str,
  output_belt_ends = MCP.arr(output_ends),
  entity_count = #entities,
  bom = bom,
  entities = MCP.arr(entities),
  note = "Ready to feed directly into ai_build_blueprint(entities=...), ai_fetch_items(items=bom), or blueprint_create(entities=...).",
}
