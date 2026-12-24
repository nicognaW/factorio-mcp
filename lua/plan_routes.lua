-- plan_routes: Fair-play read-only geometric routing compilers on charted tiles.
-- Modes:
--   - "belt": bounded A* belt router with automatic underground-belt jumps across orthogonal belts/pipes/buildings.
--   - "pipe": bounded A* pipe router preferring long pipe-to-ground spans (up to 9 underground tiles).
--   - "pole": greedy minimal electric-pole cover for target coordinates or unpowered machines + main-grid bridge chain.
-- Strictly zero-cheat: reads only charted chunks / own-force entities; outputs ready-to-build entity lists & BOM.
local mode = args.mode
if type(mode) ~= "string" or mode == "" then MCP.err("plan_routes mode is required ('belt', 'pipe', or 'pole')") end

local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local function extract_pt(obj, xk, yk)
  if type(obj) == "table" then
    local x = tonumber(obj.x or obj[1])
    local y = tonumber(obj.y or obj[2])
    if x and y then return x, y end
  end
  if xk and yk and args[xk] ~= nil and args[yk] ~= nil then
    return tonumber(args[xk]), tonumber(args[yk])
  end
  return nil, nil
end

local function dir_from_delta(dx, dy)
  if dx == 1 and dy == 0 then return defines.direction.east end
  if dx == -1 and dy == 0 then return defines.direction.west end
  if dx == 0 and dy == 1 then return defines.direction.south end
  if dx == 0 and dy == -1 then return defines.direction.north end
  return defines.direction.east
end

local function opp_dir(d)
  return (d + 8) % 16
end

local WATER_TILES = {
  water = true, deepwater = true, ["water-green"] = true, ["deepwater-green"] = true,
  ["water-shallow"] = true, ["water-mud"] = true, ["out-of-map"] = true, ["empty-space"] = true,
  lava = true, ["lava-hot"] = true, ["oil-ocean-shallow"] = true, ["oil-ocean-deep"] = true,
  ["ammoniacal-ocean"] = true, ["ammoniacal-ocean-2"] = true,
}

local function build_tile_grid(x0, y0, x1, y1, allow_clear_trees)
  local blocked = {}
  local impassable_ug = {}
  local obstacle_at = {}
  local function tkey(tx, ty) return tx * 100000 + ty end

  -- Check charted + water/void tiles
  local tiles = surface.find_tiles_filtered({ area = { { x0, y0 }, { x1 + 1, y1 + 1 } } })
  for _, t in ipairs(tiles) do
    local tx, ty = math.floor(t.position.x), math.floor(t.position.y)
    local k = tkey(tx, ty)
    local unch = fair and not MCP.is_charted(surface, force, tx + 0.5, ty + 0.5)
    if unch or t.name == "out-of-map" or t.name == "empty-space" then
      blocked[k] = "water_or_fog"
      impassable_ug[k] = true
    elseif WATER_TILES[t.name] then
      blocked[k] = "water_or_fog"
    end
  end

  local ignore_types = {
    resource = true, corpse = true, ["character-corpse"] = true, ["item-entity"] = true,
    ["particle-source"] = true, ["smoke-with-trigger"] = true, ["highlight-box"] = true,
    ["flying-text"] = true, ["speech-bubble"] = true, ["deconstructible-tile-proxy"] = true,
    ["item-request-proxy"] = true, ["tile-ghost"] = true, character = true, fish = true,
    ["construction-robot"] = true, ["logistic-robot"] = true, ["combat-robot"] = true,
  }
  local ents = surface.find_entities_filtered({ area = { { x0, y0 }, { x1 + 1, y1 + 1 } } })
  for _, e in ipairs(ents) do
    if e.valid and not ignore_types[e.type] then
      local is_clearable = (e.type == "tree" or e.type == "simple-entity")
        and e.prototype and e.prototype.mineable_properties and e.prototype.mineable_properties.minable
      local bb = e.bounding_box
      local bx0, by0 = math.floor(bb.left_top.x + 0.02), math.floor(bb.left_top.y + 0.02)
      local bx1, by1 = math.ceil(bb.right_bottom.x - 0.02) - 1, math.ceil(bb.right_bottom.y - 0.02) - 1
      if bx1 < bx0 then bx1 = bx0 end
      if by1 < by0 then by1 = by0 end
      for ty = by0, by1 do
        for tx = bx0, bx1 do
          local k = tkey(tx, ty)
          if is_clearable and allow_clear_trees then
            if not blocked[k] then
              obstacle_at[k] = { name = e.name, x = MCP.round(e.position.x, 2), y = MCP.round(e.position.y, 2) }
            end
          else
            blocked[k] = e.name
          end
        end
      end
    end
  end
  return blocked, obstacle_at, tkey, impassable_ug
end

-- Min-heap for fast bounded A* in Lua
local function heap_push(h, node)
  h[#h + 1] = node
  local i = #h
  while i > 1 do
    local p = math.floor(i / 2)
    if h[p].f <= h[i].f then break end
    h[p], h[i] = h[i], h[p]
    i = p
  end
end

local function heap_pop(h)
  local n = #h
  if n == 0 then return nil end
  local top = h[1]
  h[1] = h[n]
  h[n] = nil
  n = n - 1
  local i = 1
  while true do
    local l, r = i * 2, i * 2 + 1
    local best = i
    if l <= n and h[l].f < h[best].f then best = l end
    if r <= n and h[r].f < h[best].f then best = r end
    if best == i then break end
    h[i], h[best] = h[best], h[i]
    i = best
  end
  return top
end

-- ==================== MODE: BELT / PIPE A* ROUTER ====================
if mode == "belt" or mode == "pipe" then
  local fx, fy = extract_pt(args.from, "from_x", "from_y")
  local tx, ty = extract_pt(args.to, "to_x", "to_y")
  if not (fx and fy and tx and ty) then
    MCP.err("plan_" .. mode .. "_route requires from:{x,y} and to:{x,y}")
  end
  local sx, sy = math.floor(fx), math.floor(fy)
  local gx, gy = math.floor(tx), math.floor(ty)
  local manh = math.abs(gx - sx) + math.abs(gy - sy)
  if manh > 220 then
    return { ok = false, reason = "route_too_long", manhattan_distance = manh, max_distance = 220 }
  end
  if fair and (not MCP.is_charted(surface, force, sx + 0.5, sy + 0.5) or not MCP.is_charted(surface, force, gx + 0.5, gy + 0.5)) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end

  local belt_name = args.belt_name or "transport-belt"
  local ug_name = args.underground_name
  local max_ug_span = 5 -- distance between entry tile and exit tile (yellow belt max_distance=5 -> 4 gap tiles)
  if mode == "belt" then
    if not prototypes.entity[belt_name] then return { ok = false, reason = "unknown_entity", name = belt_name } end
    if not ug_name then
      if belt_name == "fast-transport-belt" then ug_name = "fast-underground-belt"
      elseif belt_name == "express-transport-belt" then ug_name = "express-underground-belt"
      elseif belt_name == "turbo-transport-belt" then ug_name = "turbo-underground-belt"
      else ug_name = "underground-belt" end
    end
    local ugp = prototypes.entity[ug_name]
    if ugp and ugp.max_underground_distance then
      max_ug_span = ugp.max_underground_distance
    end
  else
    belt_name = args.pipe_name or "pipe"
    ug_name = args.underground_name or "pipe-to-ground"
    if not prototypes.entity[belt_name] then return { ok = false, reason = "unknown_entity", name = belt_name } end
    local ugp = prototypes.entity[ug_name]
    if ugp and ugp.max_underground_distance then
      max_ug_span = ugp.max_underground_distance
    else
      max_ug_span = 10
    end
  end

  local allow_ug = (args.allow_underground ~= false) and (prototypes.entity[ug_name] ~= nil)
  local allow_trees = (args.avoid_trees ~= true)
  local margin = math.max(10, math.min(24, math.floor(tonumber(args.margin) or 14)))
  local x0, y0 = math.min(sx, gx) - margin, math.min(sy, gy) - margin
  local x1, y1 = math.max(sx, gx) + margin, math.max(sy, gy) + margin
  local blocked, obstacle_at, tkey, impassable_ug = build_tile_grid(x0, y0, x1, y1, allow_trees)

  -- Endpoints may already contain a target belt/pipe/connector, allow stepping onto start/goal if requested
  if args.allow_occupied_endpoints ~= false then
    if blocked[tkey(sx, sy)] ~= "water_or_fog" then blocked[tkey(sx, sy)] = nil end
    if blocked[tkey(gx, gy)] ~= "water_or_fog" then blocked[tkey(gx, gy)] = nil end
  end
  if blocked[tkey(sx, sy)] then
    return { ok = false, reason = "start_blocked", blocker = blocked[tkey(sx, sy)], start = { x = sx + 0.5, y = sy + 0.5 } }
  end
  if blocked[tkey(gx, gy)] then
    return { ok = false, reason = "goal_blocked", blocker = blocked[tkey(gx, gy)], goal = { x = gx + 0.5, y = gy + 0.5 } }
  end

  local max_nodes = math.max(500, math.min(12000, math.floor(tonumber(args.max_nodes) or 6000)))
  local DIRS = { { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }

  -- State key encodes (tx, ty, prev_dir_idx 0..4) for slight turn penalty -> crisp L-shaped/straight lines!
  local function skey(x, y, di) return ((x - x0) * 1000 + (y - y0)) * 5 + di end

  local open = {}
  local g_score = {}
  local parent = {}
  local start_k = skey(sx, sy, 0)
  g_score[start_k] = 0
  heap_push(open, { k = start_k, x = sx, y = sy, di = 0, g = 0, f = manh })

  local goal_k = nil
  local expanded = 0

  while #open > 0 and expanded < max_nodes do
    local cur = heap_pop(open)
    if cur.g <= (g_score[cur.k] or math.huge) then
      if cur.x == gx and cur.y == gy then
        goal_k = cur.k
        break
      end
      expanded = expanded + 1

      local prev_is_ug = (parent[cur.k] ~= nil and parent[cur.k].kind == "ug")
      for di = 1, 4 do
        -- After landing from an underground pipe-to-ground, the exit port ONLY connects straight ahead in cur.di!
        if not (mode == "pipe" and prev_is_ug and di ~= cur.di) then
          local ddx, ddy = DIRS[di][1], DIRS[di][2]
          local nx, ny = cur.x + ddx, cur.y + ddy
          local turn_pen = (cur.di ~= 0 and cur.di ~= di) and 0.6 or 0
          if nx >= x0 and nx <= x1 and ny >= y0 and ny <= y1 then
            local tk = tkey(nx, ny)
            if not blocked[tk] then
              local step_cost = 1.0 + turn_pen + (obstacle_at[tk] and 1.2 or 0)
              local ng = cur.g + step_cost
              local nk = skey(nx, ny, di)
              if ng < (g_score[nk] or math.huge) then
                g_score[nk] = ng
                parent[nk] = { pk = cur.k, kind = "step", x = nx, y = ny, dx = ddx, dy = ddy }
                local h = math.abs(gx - nx) + math.abs(gy - ny)
                heap_push(open, { k = nk, x = nx, y = ny, di = di, g = ng, f = ng + h })
              end
            elseif allow_ug then
              -- Try underground jump from cur (entry at cur.x, cur.y) -> exit at cur + span*dir
              -- For pipe mode, entry pipe-to-ground only connects straight behind, so require straight approach (cur.di == 0 or cur.di == di).
              local can_jump_from = (not prev_is_ug) and (mode ~= "pipe" or cur.di == 0 or cur.di == di)
              if can_jump_from then
                local mid_ok = true
                for span = 2, max_ug_span do
                  local mx, my = cur.x + ddx * (span - 1), cur.y + ddy * (span - 1)
                  if impassable_ug[tkey(mx, my)] then
                    mid_ok = false
                    break
                  end
                  local ex, ey = cur.x + ddx * span, cur.y + ddy * span
                  if ex < x0 or ex > x1 or ey < y0 or ey > y1 then break end
                  local etk = tkey(ex, ey)
                  if not blocked[etk] then
                    if mid_ok then
                      local ug_cost = span * 1.05 + 2.2 + turn_pen + (obstacle_at[etk] and 1.2 or 0)
                      local ng = cur.g + ug_cost
                      local nk = skey(ex, ey, di)
                      if ng < (g_score[nk] or math.huge) then
                        g_score[nk] = ng
                        parent[nk] = { pk = cur.k, kind = "ug", fx = cur.x, fy = cur.y, x = ex, y = ey, dx = ddx, dy = ddy, span = span }
                        local h = math.abs(gx - ex) + math.abs(gy - ey)
                        heap_push(open, { k = nk, x = ex, y = ey, di = di, g = ng, f = ng + h })
                      end
                    end
                    break -- land on the first clear tile past the obstacle
                  end
                end
              end
            end
          end
        end
      end
    end
  end

  if not goal_k then
    return {
      ok = false,
      reason = "no_route_found",
      expanded_nodes = expanded,
      from = { x = sx + 0.5, y = sy + 0.5 },
      to = { x = gx + 0.5, y = gy + 0.5 },
      hint = "No valid route within search window; try increasing margin/max_nodes or routing in two segments.",
    }
  end

  -- Reconstruct path edges
  local edges = {}
  local k = goal_k
  while parent[k] do
    edges[#edges + 1] = parent[k]
    k = parent[k].pk
  end
  -- Reverse to forward order
  local fwd = {}
  for i = #edges, 1, -1 do fwd[#fwd + 1] = edges[i] end

  local entities = {}
  local bom = {}
  local ug_pairs = 0
  local obstacles = {}
  local seen_obs = {}
  local function record_obs(tx_, ty_)
    local o = obstacle_at[tkey(tx_, ty_)]
    if o then
      local ok_ = string.format("%.1f:%.1f", o.x, o.y)
      if not seen_obs[ok_] then
        seen_obs[ok_] = true
        obstacles[#obstacles + 1] = o
      end
    end
  end
  local function add_ent(e)
    entities[#entities + 1] = e
    bom[e.name] = (bom[e.name] or 0) + 1
  end

  if mode == "belt" then
    -- Build ordered tiles/underground segments so every tile gets exact outgoing direction
    local pos_kind = {}
    local function set_tile(tx_, ty_, rec_)
      pos_kind[tkey(tx_, ty_)] = rec_
    end
    local ordered_coords = { { x = sx, y = sy } }
    for _, ed in ipairs(fwd) do
      if ed.kind == "ug" then
        local d = dir_from_delta(ed.dx, ed.dy)
        set_tile(ed.fx, ed.fy, { name = ug_name, x = ed.fx + 0.5, y = ed.fy + 0.5, direction = MCP.dir(d), type = "input" })
        set_tile(ed.x, ed.y, { name = ug_name, x = ed.x + 0.5, y = ed.y + 0.5, direction = MCP.dir(d), type = "output" })
        ordered_coords[#ordered_coords + 1] = { x = ed.x, y = ed.y }
        ug_pairs = ug_pairs + 1
      else
        ordered_coords[#ordered_coords + 1] = { x = ed.x, y = ed.y }
      end
    end
    for i = 1, #ordered_coords do
      local pt = ordered_coords[i]
      record_obs(pt.x, pt.y)
      local existing = pos_kind[tkey(pt.x, pt.y)]
      if existing then
        add_ent(existing)
      else
        local nxt = ordered_coords[i + 1]
        local prv = ordered_coords[i - 1]
        local d
        if nxt then
          local ddx = (nxt.x > pt.x and 1) or (nxt.x < pt.x and -1) or 0
          local ddy = (nxt.y > pt.y and 1) or (nxt.y < pt.y and -1) or 0
          d = dir_from_delta(ddx, ddy)
        elseif prv then
          local ddx = (pt.x > prv.x and 1) or (pt.x < prv.x and -1) or 0
          local ddy = (pt.y > prv.y and 1) or (pt.y < prv.y and -1) or 0
          d = dir_from_delta(ddx, ddy)
        else
          d = defines.direction.east
        end
        add_ent({ name = belt_name, x = pt.x + 0.5, y = pt.y + 0.5, direction = MCP.dir(d) })
      end
    end
    -- Optional walkable underground-belt gaps on long straight runs (prevents creating uncrossable belt walls!)
    local gap_every = math.floor(tonumber(args.walkway_gap_every) or 0)
    if gap_every >= 8 and allow_ug and #entities >= gap_every + 4 then
      local out_ents = {}
      local new_bom = {}
      local run_len = 0
      local i = 1
      while i <= #entities do
        local e = entities[i]
        if e.name == belt_name and i + 3 <= #entities
          and entities[i + 1].name == belt_name and entities[i + 1].direction == e.direction
          and entities[i + 2].name == belt_name and entities[i + 2].direction == e.direction
          and entities[i + 3].name == belt_name and entities[i + 3].direction == e.direction
        then
          run_len = run_len + 1
          if run_len >= gap_every and i > 1 and i + 4 <= #entities then
            local u_in = { name = ug_name, x = e.x, y = e.y, direction = e.direction, type = "input" }
            local u_out = { name = ug_name, x = entities[i + 3].x, y = entities[i + 3].y, direction = e.direction, type = "output" }
            out_ents[#out_ents + 1] = u_in
            out_ents[#out_ents + 1] = u_out
            new_bom[ug_name] = (new_bom[ug_name] or 0) + 2
            ug_pairs = ug_pairs + 1
            run_len = 0
            i = i + 4
          else
            out_ents[#out_ents + 1] = e
            new_bom[e.name] = (new_bom[e.name] or 0) + 1
            i = i + 1
          end
        else
          run_len = 0
          out_ents[#out_ents + 1] = e
          new_bom[e.name] = (new_bom[e.name] or 0) + 1
          i = i + 1
        end
      end
      entities = out_ents
      bom = new_bom
    end
  else
    -- Mode == "pipe": compress straight runs >= 3 tiles into pipe-to-ground pairs (saves fluidboxes & keeps walkable!)
    local pts = { { x = sx, y = sy, kind = "node" } }
    for _, ed in ipairs(fwd) do
      if ed.kind == "ug" then
        pts[#pts].ug_out = { dx = ed.dx, dy = ed.dy }
        pts[#pts + 1] = { x = ed.x, y = ed.y, kind = "ug_land", dx = ed.dx, dy = ed.dy }
        ug_pairs = ug_pairs + 1
      else
        pts[#pts + 1] = { x = ed.x, y = ed.y, kind = "step", dx = ed.dx, dy = ed.dy }
      end
    end

    local i = 1
    while i <= #pts do
      local cur = pts[i]
      record_obs(cur.x, cur.y)
      if cur.ug_out then
        -- Jump edge from A*: pipe-to-ground direction points toward ABOVE-GROUND port (opposite of underground tunnel)
        local tunnel_dir = dir_from_delta(cur.ug_out.dx, cur.ug_out.dy)
        add_ent({ name = ug_name, x = cur.x + 0.5, y = cur.y + 0.5, direction = MCP.dir(opp_dir(tunnel_dir)) })
        local nxt = pts[i + 1]
        record_obs(nxt.x, nxt.y)
        add_ent({ name = ug_name, x = nxt.x + 0.5, y = nxt.y + 0.5, direction = MCP.dir(tunnel_dir) })
        i = i + 2
      elseif allow_ug and args.compress_straight_pipes ~= false and i + 3 <= #pts and pts[i + 1].kind == "step" then
        -- Measure maximal collinear straight run of simple steps along (rdx, rdy)
        local rdx, rdy = pts[i + 1].dx, pts[i + 1].dy
        -- Keep normal `pipe` at route start (i == 1) and at any 90-degree incoming turn so all ports connect!
        local cur_is_corner_or_start = (i == 1) or (cur.dx ~= rdx or cur.dy ~= rdy)
        if cur_is_corner_or_start then
          add_ent({ name = belt_name, x = cur.x + 0.5, y = cur.y + 0.5 })
          i = i + 1
        else
          local j = i + 1
          while j < #pts and pts[j + 1].kind == "step" and not pts[j].ug_out
            and pts[j + 1].dx == rdx and pts[j + 1].dy == rdy and (j + 1 - i) <= max_ug_span do
            j = j + 1
          end
          -- Keep normal `pipe` at route end (j == #pts), before an A* ug_out, or at any 90-degree outgoing turn!
          local end_is_corner_or_goal = (j == #pts) or (pts[j].ug_out ~= nil)
            or (pts[j + 1] ~= nil and (pts[j + 1].dx ~= rdx or pts[j + 1].dy ~= rdy))
          local ug_end = end_is_corner_or_goal and (j - 1) or j
          local span = ug_end - i
          if span >= 3 then
            local tunnel_dir = dir_from_delta(rdx, rdy)
            add_ent({ name = ug_name, x = cur.x + 0.5, y = cur.y + 0.5, direction = MCP.dir(opp_dir(tunnel_dir)) })
            record_obs(pts[ug_end].x, pts[ug_end].y)
            add_ent({ name = ug_name, x = pts[ug_end].x + 0.5, y = pts[ug_end].y + 0.5, direction = MCP.dir(tunnel_dir) })
            ug_pairs = ug_pairs + 1
            i = ug_end + 1
          else
            add_ent({ name = belt_name, x = cur.x + 0.5, y = cur.y + 0.5 })
            i = i + 1
          end
        end
      else
        add_ent({ name = belt_name, x = cur.x + 0.5, y = cur.y + 0.5 })
        i = i + 1
      end
    end
  end

  if args._stream_fx and #entities > 0 then
    pcall(function()
      local col = (mode == "belt") and { r = 1.0, g = 0.82, b = 0.22, a = 0.85 } or { r = 0.30, g = 0.88, b = 1.0, a = 0.85 }
      for idx = 1, #entities - 1 do
        local a, b = entities[idx], entities[idx + 1]
        rendering.draw_line({
          color = col, width = 2.2, draw_on_ground = true,
          from = { a.x, a.y }, to = { b.x, b.y },
          surface = surface, forces = { force }, time_to_live = 240,
        })
      end
    end)
  end

  return {
    ok = true,
    mode = mode,
    from = { x = sx + 0.5, y = sy + 0.5 },
    to = { x = gx + 0.5, y = gy + 0.5 },
    entity_count = #entities,
    underground_pairs = ug_pairs,
    expanded_nodes = expanded,
    bom = bom,
    obstacles_to_clear = MCP.arr(obstacles),
    entities = MCP.arr(entities),
    note = "Ready to pass directly to ai_place(entities=...), ai_build_blueprint(entities=...), or blueprint_create(entities=...).",
  }
end

-- ==================== MODE: ELECTRIC POLE COVERAGE & MAIN-GRID BRIDGE PLANNER ====================
if mode == "pole" then
  local pole_name = args.pole_name or args.pole or "small-electric-pole"
  local proto = prototypes.entity[pole_name]
  if not proto or proto.type ~= "electric-pole" then
    return { ok = false, reason = "unknown_electric_pole", name = pole_name }
  end
  local supply_r = 2.5
  local wire_r = 7.5
  pcall(function()
    local sr = proto.get_supply_area_distance and proto.get_supply_area_distance() or proto.supply_area_distance
    if type(sr) == "number" and sr > 0 then supply_r = sr end
  end)
  pcall(function()
    local wr = proto.get_max_wire_distance and proto.get_max_wire_distance() or proto.max_wire_distance
    if type(wr) == "number" and wr > 0 then wire_r = wr end
  end)

  local targets = {}
  if type(args.targets) == "table" and #args.targets > 0 then
    for _, t in ipairs(args.targets) do
      local tx, ty = extract_pt(t)
      if tx and ty then
        if not fair or MCP.is_charted(surface, force, tx, ty) then
          targets[#targets + 1] = { x = tx, y = ty }
        end
      end
    end
  else
    -- Auto-discover all unpowered own-force machines/inserters in area (or whole charted factory!)
    local area = MCP.area(args, args.radius or 64)
    local flt = {
      force = force,
      type = { "assembling-machine", "furnace", "mining-drill", "lab", "inserter", "radar", "beacon", "pump", "roboport", "laser-turret" },
    }
    if area then flt.area = area end
    local ents = surface.find_entities_filtered(flt)
    for _, e in ipairs(ents) do
      if e.valid and (not fair or MCP.can_see(surface, force, e)) then
        -- Skip purely burner/fuel entities (stone-furnace, burner-inserter, burner-mining-drill) which never use electric power!
        local uses_electric = false
        pcall(function() uses_electric = e.prototype.electric_energy_source_prototype ~= nil end)
        if uses_electric then
          local needs_p = (args.only_unpowered == false)
            or (e.electric_network_id == nil)
            or (e.status == defines.entity_status.no_power)
          if needs_p then
            local hw, hh = 0.4, 0.4
            pcall(function()
              local bb = e.bounding_box
              if bb then
                hw = math.max(0.25, (bb.right_bottom.x - bb.left_top.x) * 0.5)
                hh = math.max(0.25, (bb.right_bottom.y - bb.left_top.y) * 0.5)
              end
            end)
            targets[#targets + 1] = {
              x = MCP.round(e.position.x, 2),
              y = MCP.round(e.position.y, 2),
              name = e.name,
              unit_number = e.unit_number,
              half_w = MCP.round(hw, 2),
              half_h = MCP.round(hh, 2),
            }
            if #targets >= 120 then break end
          end
        end
      end
    end
  end

  if #targets == 0 then
    return { ok = true, mode = "pole", pole_name = pole_name, entity_count = 0, covered_count = 0, entities = MCP.arr({}), bom = {}, note = "No unpowered targets found in area." }
  end

  local planned = {}
  local planned_keys = {}
  local function add_pole(px, py, role)
    local sx = math.floor(px) + 0.5
    local sy = math.floor(py) + 0.5
    local k = string.format("%.1f:%.1f", sx, sy)
    if planned_keys[k] then return false end
    planned_keys[k] = true
    planned[#planned + 1] = { name = pole_name, x = sx, y = sy, role = role }
    return true
  end

  local function can_place_pole(px, py)
    local sx, sy = math.floor(px) + 0.5, math.floor(py) + 0.5
    if fair and not MCP.is_charted(surface, force, sx, sy) then return false end
    if planned_keys[string.format("%.1f:%.1f", sx, sy)] then return false end
    return surface.can_place_entity({ name = pole_name, position = { sx, sy }, force = force, build_check_type = defines.build_check_type.manual })
  end

  local covered = {}
  local covered_count = 0
  local uncovered = {}
  local sr_eff = math.max(1.5, supply_r - 0.15)
  local function covers_target(px, py, tgt)
    local ex = sr_eff + (tgt.half_w or 0.35) - 0.35
    local ey = sr_eff + (tgt.half_h or 0.35) - 0.35
    return math.abs(px - tgt.x) <= math.max(sr_eff, ex) and math.abs(py - tgt.y) <= math.max(sr_eff, ey)
  end

  -- Greedy set-cover: pick each uncovered target, evaluate candidate tiles within supply_r around it, pick tile covering most uncovered targets!
  for ti = 1, #targets do
    if not covered[ti] then
      local t = targets[ti]
      local best_x, best_y, best_cov = nil, nil, 0
      local r_int = math.ceil(supply_r + math.max(t.half_w or 0, t.half_h or 0))
      for dy = -r_int, r_int do
        for dx = -r_int, r_int do
          local cx = math.floor(t.x) + dx + 0.5
          local cy = math.floor(t.y) + dy + 0.5
          if covers_target(cx, cy, t) and can_place_pole(cx, cy) then
            local cnt = 0
            for j = 1, #targets do
              if not covered[j] and covers_target(cx, cy, targets[j]) then
                cnt = cnt + 1
              end
            end
            if cnt > best_cov then
              best_cov = cnt
              best_x, best_y = cx, cy
            end
          end
        end
      end
      if best_x then
        add_pole(best_x, best_y, "coverage")
        for j = 1, #targets do
          if not covered[j] and covers_target(best_x, best_y, targets[j]) then
            covered[j] = true
            covered_count = covered_count + 1
          end
        end
      else
        uncovered[#uncovered + 1] = t
      end
    end
  end

  -- Optionally chain bridge poles from planned poles to the nearest powered main-grid pole!
  local bridge_target = nil
  if args.connect_to_main_grid ~= false and #planned > 0 then
    pcall(function()
      -- Find active powered poles (on a network with generators/solar)
      local gens = surface.find_entities_filtered({ force = force, type = { "generator", "solar-panel", "fusion-generator", "accumulator" } })
      local powered_nets = {}
      for _, g in ipairs(gens) do
        if g.valid and g.electric_network_id then powered_nets[g.electric_network_id] = true end
      end
      local poles = surface.find_entities_filtered({ force = force, type = "electric-pole" })
      local powered_poles = {}
      local cid = defines.wire_connector_id and defines.wire_connector_id.pole_copper
      for _, pe in ipairs(poles) do
        if pe.valid and pe.electric_network_id and powered_nets[pe.electric_network_id] then
          local conns = 0
          if cid then
            pcall(function()
              local wc = pe.get_wire_connector(cid, false)
              if wc then conns = wc.connection_count or 0 end
            end)
          end
          if conns < 5 then
            powered_poles[#powered_poles + 1] = pe
          end
        end
      end
      if #powered_poles > 0 then
        -- Find closest pair (planned pole <-> powered pole)
        local best_p, best_src, best_d = nil, nil, math.huge
        for _, pl in ipairs(planned) do
          for _, pe in ipairs(powered_poles) do
            local d = math.sqrt((pl.x - pe.position.x)^2 + (pl.y - pe.position.y)^2)
            if d < best_d then
              best_d = d
              best_p = pe
              best_src = pl
            end
          end
        end
        if best_p and best_src then
          bridge_target = { name = best_p.name, position = MCP.P(best_p.position), distance = MCP.round(best_d, 2) }
          local b_wire = wire_r
          pcall(function()
            local r = best_p.prototype.get_max_wire_distance(best_p.quality)
            if type(r) == "number" and r > 0 then b_wire = math.min(wire_r, r) end
          end)
          if best_d > b_wire - 0.25 then
            local step_len = math.max(2.0, wire_r - 0.8)
            local n_steps = math.min(20, math.ceil(best_d / step_len) - 1)
            for s_idx = 1, n_steps do
              local frac = s_idx / (n_steps + 1)
              local ix = best_src.x + (best_p.position.x - best_src.x) * frac
              local iy = best_src.y + (best_p.position.y - best_src.y) * frac
              local np = surface.find_non_colliding_position(pole_name, { ix, iy }, 4, 1)
              if np and can_place_pole(np.x, np.y) then
                add_pole(np.x, np.y, "bridge")
              end
            end
          end
        end
      end
    end)
  end

  local bom = {}
  if #planned > 0 then bom[pole_name] = #planned end

  local uncovered_hint = nil
  if #uncovered > 0 then
    local alt = nil
    for _, cand in ipairs({ "medium-electric-pole", "substation" }) do
      local cp = prototypes.entity[cand]
      if cp and cand ~= pole_name then
        local cr = 0
        pcall(function() cr = cp.get_supply_area_distance() or 0 end)
        if cr > supply_r + 0.25 then
          alt = { name = cand, supply_r = cr }
          break
        end
      end
    end
    if alt then
      uncovered_hint = string.format(
        "%d target(s) are surrounded by belts/entities beyond %s supply radius (%.1f) -> retry plan_pole_route(pole_name='%s', only_unpowered=true) (supply radius %.1f) to bridge across belts!",
        #uncovered, pole_name, supply_r, alt.name, alt.supply_r
      )
    end
  end

  return {
    ok = true,
    mode = "pole",
    pole_name = pole_name,
    supply_area_distance = supply_r,
    max_wire_distance = wire_r,
    target_count = #targets,
    covered_count = covered_count,
    uncovered_targets = (#uncovered > 0) and MCP.arr(uncovered) or nil,
    hint = uncovered_hint,
    bridge_to_pole = bridge_target,
    entity_count = #planned,
    bom = bom,
    entities = MCP.arr(planned),
  }
end

MCP.err("unknown plan_routes mode: " .. tostring(mode))
