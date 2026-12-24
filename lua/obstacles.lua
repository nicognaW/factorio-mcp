-- obstacles: Fair-play widened obstacle scanner (`scan_area_obstacles`) and hybrid
-- batch-clearing planner (`ai_clear_area` -> robot Alt+D deconstruction inside
-- construction roboport coverage + TSP manual walk+mine queue outside).
-- Strictly zero-cheat: enforces fog-of-war (`MCP.is_charted` / `MCP.can_see`) and NEVER
-- destroys entities instantaneously!
local action = args.action or "scan"
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local raw_area = MCP.area(args, tonumber(args.radius) or 16)
if not raw_area then
  MCP.err("provide `area` ({left_top:{x,y}, right_bottom:{x,y}}) or `position`+`radius`")
end

local padding = tonumber(args.padding)
if padding == nil then padding = 6 end
padding = math.max(0, math.min(24, padding))

local minx = math.min(raw_area[1][1], raw_area[2][1]) - padding
local miny = math.min(raw_area[1][2], raw_area[2][2]) - padding
local maxx = math.max(raw_area[1][1], raw_area[2][1]) + padding
local maxy = math.max(raw_area[1][2], raw_area[2][2]) + padding
local area_w = maxx - minx
local area_h = maxy - miny
if area_w > 160 or area_h > 160 then
  MCP.err(string.format("padded area %.0fx%.0f too large (max 160x160 tiles)", area_w, area_h))
end
local padded_area = { { minx, miny }, { maxx, maxy } }
local center_x, center_y = (minx + maxx) * 0.5, (miny + maxy) * 0.5

-- Parse `include` filter
local inc_tree, inc_rock, inc_cliff, inc_water = false, false, false, false
if type(args.include) == "table" and #args.include > 0 then
  for _, v in ipairs(args.include) do
    local k = string.lower(tostring(v))
    if k == "tree" or k == "trees" then inc_tree = true
    elseif k == "rock" or k == "rocks" or k == "simple-entity" then inc_rock = true
    elseif k == "cliff" or k == "cliffs" then inc_cliff = true
    elseif k == "water" or k == "water_tiles" then inc_water = true
    end
  end
else
  inc_tree = true
  inc_rock = true
  if action == "scan" then
    inc_cliff = true
    inc_water = true
  end
end

-- Locate AI Engineer (if spawned) for TSP origin & backpack free-slots check
local agent_id = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
local agent_c = (rec and rec.entity and rec.entity.valid) and rec.entity or nil

local start_x, start_y = center_x, center_y
if type(args.start_pos) == "table" then
  local sx = tonumber(args.start_pos.x or args.start_pos[1])
  local sy = tonumber(args.start_pos.y or args.start_pos[2])
  if sx and sy then start_x, start_y = sx, sy end
elseif agent_c and agent_c.surface == surface then
  start_x, start_y = agent_c.position.x, agent_c.position.y
end

-- Pre-collect construction roboport cells on this surface for fast O(cells) coverage tests
local cov_cells = {}
local total_bots_on_surface = 0
pcall(function()
  for _, net in pairs(force.logistic_networks[surface.name] or {}) do
    if net and net.valid then
      local nbots = net.all_construction_robots or 0
      total_bots_on_surface = total_bots_on_surface + nbots
      for _, cell in ipairs(net.cells or {}) do
        if cell and cell.valid then
          cov_cells[#cov_cells + 1] = { cell = cell, bots = nbots }
        end
      end
    end
  end
end)

local function check_pos_coverage(pos)
  local best_bots = 0
  local covered = false
  for i = 1, #cov_cells do
    local entry = cov_cells[i]
    local ok_in, inside = pcall(function() return entry.cell.is_in_construction_range(pos) end)
    if ok_in and inside then
      covered = true
      if entry.bots > best_bots then best_bots = entry.bots end
    end
  end
  return covered, best_bots
end

-- Build entity types list to query in 1 engine call
local ent_types = {}
if inc_tree then ent_types[#ent_types + 1] = "tree" end
if inc_rock then ent_types[#ent_types + 1] = "simple-entity" end
if inc_cliff or action == "clear_plan" then ent_types[#ent_types + 1] = "cliff" end

local raw_ents = {}
if #ent_types > 0 then
  raw_ents = surface.find_entities_filtered({ area = padded_area, type = ent_types })
end

local minable_list = {}
local cliff_list = {}
local tree_count, rock_count, cliff_count = 0, 0, 0
local covered_minable, uncovered_minable = 0, 0

for _, e in ipairs(raw_ents) do
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    if e.type == "cliff" then
      cliff_count = cliff_count + 1
      if #cliff_list < 64 then
        cliff_list[#cliff_list + 1] = {
          name = e.name,
          x = MCP.round(e.position.x, 2),
          y = MCP.round(e.position.y, 2),
        }
      end
    elseif e.type == "tree" or e.type == "simple-entity" then
      -- Exclude own-force buildings (only natural minable trees & rocks)
      local is_natural = (e.force ~= force)
      local is_minable = false
      pcall(function()
        local mp = e.prototype and e.prototype.mineable_properties
        is_minable = (mp ~= nil and mp.minable == true)
      end)
      if is_natural and is_minable then
        local kind = (e.type == "tree") and "tree" or "rock"
        if (kind == "tree" and inc_tree) or (kind == "rock" and inc_rock) then
          if kind == "tree" then tree_count = tree_count + 1 else rock_count = rock_count + 1 end
          local cov, nbots = check_pos_coverage(e.position)
          if cov then covered_minable = covered_minable + 1 else uncovered_minable = uncovered_minable + 1 end
          minable_list[#minable_list + 1] = {
            e = e,
            kind = kind,
            name = e.name,
            unit_number = e.unit_number,
            x = MCP.round(e.position.x, 2),
            y = MCP.round(e.position.y, 2),
            in_construction_coverage = cov,
            construction_robots = nbots,
          }
        end
      end
    end
  end
end

-- Water tiles scan (fast, fog-of-war checked)
local water_tiles = 0
local water_samples = {}
if inc_water then
  local ok_wt, wts = pcall(function()
    return surface.find_tiles_filtered({ area = padded_area, collision_mask = "water_tile" })
  end)
  if not ok_wt or type(wts) ~= "table" then
    ok_wt, wts = pcall(function()
      return surface.find_tiles_filtered({
        area = padded_area,
        name = { "water", "deepwater", "water-green", "deepwater-green", "water-shallow", "water-mud", "oil-ocean-shallow", "oil-ocean-deep", "lava" },
      })
    end)
  end
  if ok_wt and type(wts) == "table" then
    local step = math.max(1, math.floor(#wts / 24))
    for i, t in ipairs(wts) do
      if t.valid then
        local p = t.position
        if not fair or MCP.is_charted(surface, force, p.x, p.y) then
          water_tiles = water_tiles + 1
          if #water_samples < 24 and ((i - 1) % step == 0) then
            water_samples[#water_samples + 1] = { x = p.x, y = p.y, name = t.name }
          end
        end
      end
    end
  end
end

-- Nearest-neighbor TSP ordering for minable items
local function tsp_order(items, sx, sy, max_n)
  local n = #items
  if n == 0 then return {}, 0 end
  local cap = math.min(n, max_n)
  local used = {}
  local ordered = {}
  local cx, cy = sx, sy
  local est_tiles = 0
  for _ = 1, cap do
    local best_i, best_d2 = nil, math.huge
    for i = 1, n do
      if not used[i] then
        local dx = items[i].x - cx
        local dy = items[i].y - cy
        local d2 = dx * dx + dy * dy
        if d2 < best_d2 then
          best_d2 = d2
          best_i = i
        end
      end
    end
    if not best_i then break end
    used[best_i] = true
    local pick = items[best_i]
    local d = math.sqrt(best_d2)
    if d > 5.0 then
      est_tiles = est_tiles + (d - 4.0)
    end
    cx, cy = pick.x, pick.y
    ordered[#ordered + 1] = pick
  end
  return ordered, est_tiles
end

local run_tps = MCP.agent_run_speed(agent_c)
local padded_out = {
  left_top = { x = MCP.round(minx, 2), y = MCP.round(miny, 2) },
  right_bottom = { x = MCP.round(maxx, 2), y = MCP.round(maxy, 2) },
  width = MCP.round(area_w, 2),
  height = MCP.round(area_h, 2),
}

-- ==================== READ-ONLY SCAN ====================
if action == "scan" then
  local limit = math.max(1, math.min(500, math.floor(tonumber(args.limit) or 200)))
  local ordered, est_tiles = tsp_order(minable_list, start_x, start_y, limit)
  local out_obs = {}
  for i = 1, #ordered do
    local o = ordered[i]
    out_obs[i] = {
      kind = o.kind,
      name = o.name,
      x = o.x,
      y = o.y,
      in_construction_coverage = o.in_construction_coverage,
    }
  end

  if args._stream_fx and (#minable_list > 0 or cliff_count > 0) then
    MCP.fx_area(
      surface,
      force,
      padded_area,
      string.format("[AI] 障碍勘察: 树%d 石%d 崖%d", tree_count, rock_count, cliff_count),
      { r = 0.95, g = 0.78, b = 0.25, a = 0.85 },
      180
    )
  end

  return {
    ok = true,
    surface = surface.name,
    padding = padding,
    padded_area = padded_out,
    counts = {
      tree = tree_count,
      rock = rock_count,
      cliff = cliff_count,
      water_tiles = water_tiles,
      total_minable = #minable_list,
    },
    cliff_count = cliff_count,
    cliff_explosives_needed = cliff_count,
    water_tiles = water_tiles,
    water_samples = MCP.arr(water_samples),
    cliffs = MCP.arr(cliff_list),
    obstacles = MCP.arr(out_obs),
    truncated = (#minable_list > #out_obs),
    construction_coverage = {
      fully_covered = (#minable_list > 0 and uncovered_minable == 0) or (check_pos_coverage({ x = center_x, y = center_y }) and uncovered_minable == 0),
      any_covered = (covered_minable > 0) or check_pos_coverage({ x = center_x, y = center_y }),
      covered_minable_count = covered_minable,
      uncovered_minable_count = uncovered_minable,
      construction_robots = total_bots_on_surface,
      roboport_cells = #cov_cells,
    },
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, run_tps),
  }
end

-- ==================== FAIR-PLAY HYBRID CLEAR PLAN ====================
if action == "clear_plan" then
  local use_robots = (args.use_robots ~= false)
  local order_even_without_bots = (args.order_even_without_bots == true)
  local max_entities = math.max(1, math.min(300, math.floor(tonumber(args.max_entities) or 120)))

  local robot_marked = 0
  local already_marked = 0
  local manual_cands = {}

  for i = 1, #minable_list do
    local o = minable_list[i]
    local e = o.e
    if e and e.valid then
      local can_robot = use_robots and o.in_construction_coverage and (o.construction_robots > 0 or order_even_without_bots)
      if can_robot then
        local is_decon = false
        pcall(function() is_decon = (e.to_be_deconstructed() == true) end)
        if is_decon then
          already_marked = already_marked + 1
        else
          local ok_o, res_o = pcall(function() return e.order_deconstruction(force) end)
          if ok_o and res_o ~= false then
            robot_marked = robot_marked + 1
          else
            manual_cands[#manual_cands + 1] = o
          end
        end
      else
        manual_cands[#manual_cands + 1] = o
      end
    end
  end

  local ordered, est_tiles = tsp_order(manual_cands, start_x, start_y, max_entities)
  local manual_targets = {}
  for i = 1, #ordered do
    local o = ordered[i]
    manual_targets[i] = {
      kind = o.kind,
      name = o.name,
      x = o.x,
      y = o.y,
    }
  end

  local free_slots = nil
  if agent_c then
    pcall(function()
      local ainv = agent_c.get_main_inventory()
      if ainv and ainv.valid then free_slots = ainv.count_empty_stacks() end
    end)
  end

  if args._stream_fx and (robot_marked > 0 or #manual_targets > 0) then
    local fx_label
    if robot_marked > 0 and #manual_targets > 0 then
      fx_label = string.format("[AI] 批量清障: 机拆%d 手砍%d", robot_marked, #manual_targets)
    elseif robot_marked > 0 then
      fx_label = string.format("[AI] 批量清障: 机拆%d", robot_marked)
    else
      fx_label = string.format("[AI] 批量清障: 手砍%d", #manual_targets)
    end
    MCP.fx_area(
      surface,
      force,
      padded_area,
      fx_label,
      { r = 1.0, g = 0.58, b = 0.22, a = 0.90 },
      260
    )
  end

  return {
    ok = true,
    surface = surface.name,
    padding = padding,
    padded_area = padded_out,
    scanned_total = #minable_list,
    tree_count = tree_count,
    rock_count = rock_count,
    cliff_count = cliff_count,
    cliff_explosives_needed = cliff_count,
    robot_marked_count = robot_marked,
    already_marked_count = already_marked,
    manual_total = #manual_cands,
    manual_targets = MCP.arr(manual_targets),
    truncated = (#manual_cands > #manual_targets),
    agent_active = (agent_c ~= nil),
    player_free_slots = free_slots,
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, run_tps),
  }
end

MCP.err("unknown obstacles action: " .. tostring(action))
