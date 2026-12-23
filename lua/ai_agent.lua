-- ai_agent: Zero-mod, 100% fair-play AI Engineer character entity in the same world.
-- Real character physics: walking_state, mining_state, begin_crafting, real backpack,
-- real build_distance/reach_distance, zero teleporting, zero free item spawning.
local action = args.action
if type(action) ~= "string" or action == "" then MCP.err("ai_agent action is required") end
local agent_id = args.agent_id or "ai"

storage.__factorio_mcp_agents = storage.__factorio_mcp_agents or {}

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
    walking_state = ws,
    mining_state = ms,
    crafting_queue_size = c.crafting_queue_size or 0,
    crafting_queue = crafting_snapshot(c),
    inventory = inv_snapshot(c),
  }
end

local function destroy_fx(rec)
  if not rec then return end
  pcall(function() if rec.tag_obj and rec.tag_obj.valid then rec.tag_obj.destroy() end end)
  pcall(function() if rec.ring_obj and rec.ring_obj.valid then rec.ring_obj.destroy() end end)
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
      target = { entity = c, offset = { 0, -2.15 } },
      color = pcol,
      scale = 1.35,
      alignment = "center",
      forces = { c.force },
    })
  end)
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
  local target_pos = args.position
  if not target_pos and args.x ~= nil and args.y ~= nil then
    target_pos = { x = tonumber(args.x), y = tonumber(args.y) }
  end
  if not target_pos and pl and pl.valid and pl.surface.index == surface.index then
    target_pos = { x = pl.position.x + 2, y = pl.position.y }
  end
  if not target_pos then target_pos = { x = 0, y = 0 } end

  local safe_pos = surface.find_non_colliding_position("character", target_pos, 24, 0.5)
  if not safe_pos then MCP.err("no free space to spawn AI Engineer near requested position") end

  local c = surface.create_entity({
    name = "character",
    position = safe_pos,
    force = force,
  })
  if not c or not c.valid then MCP.err("failed to spawn AI Engineer character") end

  local col = args.color or { r = 0.2, g = 0.88, b = 1.0, a = 1.0 }
  pcall(function() c.color = col end)
  local rec = {
    entity = c,
    name = args.name or "AI 工程师",
    color = col,
  }
  storage.__factorio_mcp_agents[agent_id] = rec
  attach_fx(rec, col)
  chart_around_agent(c)
  do_handover(c)

  local out = agent_info(rec)
  out.spawned = true
  out.handed_over = handed_over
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
  return { ok = true, dismissed = true, agent_id = agent_id, returned_to_player = returned }
end

-- ==================== STATUS ====================
if action == "status" then
  local rec = get_record()
  if not rec then
    return { active = false, agent_id = agent_id }
  end
  local info = agent_info(rec)
  info.active = true
  return info
end

-- ==================== NATIVE FACTORIO PATHFINDER + 60-HZ WAYPOINT PILOT ====================
local function ensure_tick_pilot()
  if __factorio_mcp_tick_hooked then return end
  __factorio_mcp_tick_hooked = true
  local prev = script.get_event_handler(defines.events.on_tick)
  script.on_event(defines.events.on_tick, function(ev)
    if prev then pcall(prev, ev) end
    local walks = storage and storage.__factorio_mcp_walks
    if not walks or not next(walks) then return end
    for aid, job in pairs(walks) do
      local agents = storage.__factorio_mcp_agents
      local rec = agents and agents[aid]
      local c = rec and rec.entity
      if not c or not c.valid then
        walks[aid] = nil
      elseif job.active then
        if ev.tick >= (job.expire_tick or (ev.tick + 1)) then
          c.walking_state = { walking = false }
          job.active = false
          job.timed_out = true
        else
          local p = c.position
          -- Check direct arrival at final destination every single tick (60 Hz -> zero overshoot!)
          local fdx, fdy = job.tx - p.x, job.ty - p.y
          local fdist = math.sqrt(fdx * fdx + fdy * fdy)
          if fdist <= job.stop_dist then
            c.walking_state = { walking = false }
            job.active = false
            job.arrived = true
            job.final_dist = fdist
          else
            -- Advance through native waypoints cleanly
            local wps = job.waypoints
            local idx = job.wp_idx or 1
            while wps and idx < #wps do
              local wp = wps[idx]
              local wdx, wdy = wp.x - p.x, wp.y - p.y
              if (wdx * wdx + wdy * wdy) <= 1.44 then
                idx = idx + 1
              else
                break
              end
            end
            job.wp_idx = idx
            local tgt = (wps and wps[idx]) or { x = job.tx, y = job.ty }
            local dx, dy = tgt.x - p.x, tgt.y - p.y
            local dir = dir_8way(dx, dy, job.steer_offset or 0)
            c.walking_state = { walking = true, direction = dir }
            if ev.tick % 30 == 0 then
              chart_around_agent(c)
            end
          end
        end
      end
    end
  end)
end

if action == "path_request" then
  local rec, c = require_agent()
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if tx == nil or ty == nil then MCP.err("path_request requires numeric x and y") end
  local rad = math.max(1.0, tonumber(args.radius) or 1.5)

  storage.__factorio_mcp_paths = storage.__factorio_mcp_paths or {}
  if not __factorio_mcp_path_hooked then
    __factorio_mcp_path_hooked = true
    local prev = script.get_event_handler(defines.events.on_script_path_request_finished)
    script.on_event(defines.events.on_script_path_request_finished, function(ev)
      if prev then pcall(prev, ev) end
      local tbl = storage.__factorio_mcp_paths
      if not tbl or not tbl[ev.id] then return end
      local pts = {}
      if ev.path then
        local last_x, last_y = nil, nil
        for i = 1, #ev.path do
          local p = ev.path[i].position
          if i == #ev.path or not last_x or ((p.x - last_x)^2 + (p.y - last_y)^2 >= 2.25) then
            pts[#pts + 1] = { x = MCP.round(p.x, 2), y = MCP.round(p.y, 2) }
            last_x, last_y = p.x, p.y
          end
        end
      end
      tbl[ev.id] = {
        done = true,
        found = ev.path ~= nil and #pts > 0,
        try_again_later = ev.try_again_later == true,
        waypoints = pts,
      }
    end)
  end

  local proto = c.prototype
  local req_id = c.surface.request_path({
    bounding_box = proto.collision_box,
    collision_mask = proto.collision_mask,
    start = c.position,
    goal = { tx, ty },
    force = c.force,
    radius = rad,
    entity_to_ignore = c,
    pathfind_flags = {
      allow_destroy_friendly_entities = false,
      allow_paths_through_own_entities = false,
      cache = true,
      low_priority = false,
    },
  })
  storage.__factorio_mcp_paths[req_id] = { done = false }
  return { ok = true, request_id = req_id, start = MCP.P(c.position), goal = { x = tx, y = ty } }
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
  -- Draw subtle native planned path preview in-game for livestream clarity (zero fill!)
  if st.found and #wps >= 2 and args._stream_fx and rendering then
    pcall(function()
      local pcol = { r = 0.25 * 0.75, g = 0.9 * 0.75, b = 1.0 * 0.75, a = 0.75 }
      local step = math.max(1, math.floor(#wps / 40))
      local prev_p = c.position
      for i = 1, #wps, step do
        local cur = wps[i]
        rendering.draw_line({
          color = pcol,
          width = 2.5,
          from = prev_p,
          to = { cur.x, cur.y },
          surface = c.surface,
          forces = { c.force },
          time_to_live = 420,
        })
        prev_p = { cur.x, cur.y }
      end
      local last = wps[#wps]
      if prev_p[1] ~= last.x or prev_p[2] ~= last.y then
        rendering.draw_line({
          color = pcol,
          width = 2.5,
          from = prev_p,
          to = { last.x, last.y },
          surface = c.surface,
          forces = { c.force },
          time_to_live = 420,
        })
      end
    end)
  end
  return {
    done = true,
    found = st.found == true,
    try_again_later = st.try_again_later == true,
    waypoints = MCP.arr(wps),
  }
end

if action == "walk_start" then
  local rec, c = require_agent()
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if tx == nil or ty == nil then MCP.err("walk_start requires numeric x and y") end
  local stop_dist = math.max(0.4, tonumber(args.stop_distance) or 1.5)
  local max_ticks = math.max(60, math.floor((tonumber(args.timeout_secs) or 20) * 60))
  ensure_tick_pilot()
  chart_around_agent(c)
  c.mining_state = { mining = false }

  local p = c.position
  local dist = math.sqrt((tx - p.x)^2 + (ty - p.y)^2)
  if dist <= stop_dist then
    c.walking_state = { walking = false }
    if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
    return { arrived = true, position = MCP.P(p), distance = MCP.round(dist, 2) }
  end

  local wps = args.waypoints
  if type(wps) ~= "table" or #wps == 0 then wps = { { x = tx, y = ty } } end
  storage.__factorio_mcp_walks = storage.__factorio_mcp_walks or {}
  storage.__factorio_mcp_walks[agent_id] = {
    active = true,
    arrived = false,
    timed_out = false,
    tx = tx,
    ty = ty,
    stop_dist = stop_dist,
    waypoints = wps,
    wp_idx = 1,
    steer_offset = tonumber(args.steer_offset) or 0,
    expire_tick = game.tick + max_ticks,
  }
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
  return { arrived = false, position = MCP.P(p), distance = MCP.round(dist, 2), waypoints = #wps }
end

if action == "walk_poll" then
  local _, c = require_agent()
  local walks = storage.__factorio_mcp_walks or {}
  local job = walks[agent_id]
  local p = c.position
  if not job then
    return { active = false, arrived = false, position = MCP.P(p) }
  end
  if args.steer_offset ~= nil then
    job.steer_offset = tonumber(args.steer_offset) or 0
  end
  local dist = math.sqrt((job.tx - p.x)^2 + (job.ty - p.y)^2)
  if job.arrived or dist <= job.stop_dist then
    c.walking_state = { walking = false }
    walks[agent_id] = nil
    return { active = false, arrived = true, position = MCP.P(p), distance = MCP.round(dist, 2) }
  end
  if not job.active then
    walks[agent_id] = nil
    return { active = false, arrived = false, timed_out = job.timed_out == true, position = MCP.P(p), distance = MCP.round(dist, 2) }
  end
  return {
    active = true,
    arrived = false,
    position = MCP.P(p),
    distance = MCP.round(dist, 2),
    wp_idx = job.wp_idx,
  }
end

-- ==================== WALK ====================
if action == "walk_step" then
  local rec, c = require_agent()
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
  if storage.__factorio_mcp_walks then storage.__factorio_mcp_walks[agent_id] = nil end
  if not rec then return { ok = true } end
  local c = rec.entity
  c.walking_state = { walking = false }
  return { ok = true, position = MCP.P(c.position) }
end

-- ==================== MINE ====================
if action == "mine_start" then
  local rec, c = require_agent()
  local s = c.surface
  local target = nil
  if args.unit_number then
    local un = tonumber(args.unit_number)
    local near = s.find_entities_filtered({ position = c.position, radius = 32 })
    for _, e in pairs(near) do
      if e.unit_number == un then target = e break end
    end
  end
  if not target and args.x ~= nil and args.y ~= nil then
    local tx, ty = tonumber(args.x), tonumber(args.y)
    local hits = s.find_entities_filtered({ position = { tx, ty }, radius = 1.5 })
    -- Prefer matching resource/tree/rock or requested name, never the AI character itself
    for _, e in pairs(hits) do
      if e.valid and e ~= c then
        if args.name and e.name == args.name then target = e break end
        if not target then target = e end
      end
    end
  end
  if not target or not target.valid then
    return { ok = false, reason = "no_mineable_target" }
  end
  if not MCP.can_see(s, c.force, target) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > rd + 1.5 then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end
  c.walking_state = { walking = false }
  c.selected = target
  c.mining_state = { mining = true, position = target.position }
  if args._stream_fx then
    MCP.fx_entity(s, c.force, target, "[" .. (rec.name or "AI") .. "] 采集中: " .. target.name, { r = 1.0, g = 0.78, b = 0.2, a = 0.95 }, 420)
  end
  return {
    ok = true,
    target_name = target.name,
    target_type = target.type,
    target_position = MCP.P(target.position),
    inventory = inv_snapshot(c),
  }
end

if action == "mine_poll" then
  local _, c = require_agent()
  local still_mining = false
  pcall(function() still_mining = c.mining_state.mining end)
  -- Re-select target at position if mining paused between resource ticks
  if not still_mining and args.x ~= nil and args.y ~= nil then
    local tx, ty = tonumber(args.x), tonumber(args.y)
    local hits = c.surface.find_entities_filtered({ position = { tx, ty }, radius = 1.5 })
    for _, e in pairs(hits) do
      if e.valid and e ~= c and (not args.target_name or e.name == args.target_name) then
        c.selected = e
        c.mining_state = { mining = true, position = e.position }
        still_mining = true
        break
      end
    end
  end
  return {
    mining = still_mining,
    position = MCP.P(c.position),
    inventory = inv_snapshot(c),
  }
end

if action == "mine_stop" then
  local rec = get_record()
  if not rec then return { ok = true } end
  local c = rec.entity
  c.mining_state = { mining = false }
  return { ok = true, position = MCP.P(c.position), inventory = inv_snapshot(c) }
end

-- ==================== CRAFT ====================
if action == "craft" then
  local _, c = require_agent()
  local recipe = args.recipe
  local count = math.max(1, math.floor(tonumber(args.count) or 1))
  if type(recipe) ~= "string" or recipe == "" then MCP.err("recipe name is required") end
  local fr = c.force.recipes[recipe]
  if not fr then return { ok = false, reason = "unknown_recipe", recipe = recipe } end
  if not fr.enabled then return { ok = false, reason = "recipe_locked", recipe = recipe } end
  local crafted = 0
  local ok_c, err_c = pcall(function()
    crafted = c.begin_crafting({ count = count, recipe = recipe })
  end)
  if not ok_c then
    return { ok = false, reason = "cannot_hand_craft", recipe = recipe, detail = tostring(err_c) }
  end
  if crafted == 0 then
    return {
      ok = false,
      reason = "missing_ingredients_or_not_hand_craftable",
      recipe = recipe,
      requested = count,
      inventory = inv_snapshot(c),
    }
  end
  return {
    ok = true,
    recipe = recipe,
    queued = crafted,
    requested = count,
    crafting_queue_size = c.crafting_queue_size or 0,
    inventory = inv_snapshot(c),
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
  if type(name) ~= "string" or x == nil or y == nil then MCP.err("entity requires name, x, y") end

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

  local dir = defines.direction.north
  if ent.direction ~= nil then
    if type(ent.direction) == "number" then
      dir = math.floor(ent.direction) % 16
    elseif type(ent.direction) == "string" then
      local d = defines.direction[string.lower(ent.direction)]
      if d ~= nil then dir = d end
    end
  end

  local recipe = ent.recipe
  if recipe ~= nil and recipe ~= "" then
    local fr = force.recipes[recipe]
    if not fr then return { ok = false, reason = "unknown_recipe", recipe = recipe } end
    if not fr.enabled then return { ok = false, reason = "recipe_locked", recipe = recipe } end
  end

  local can_m = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.manual })
  local can_s = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.script })
  if not (can_m and can_s) then
    return { ok = false, reason = "placement_blocked", name = name, position = { x = x, y = y } }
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
  if have < chosen_count then
    return {
      ok = false,
      reason = "missing_item",
      name = name,
      item = chosen_item,
      quality = quality,
      required = chosen_count,
      available = have,
    }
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
  if quality ~= "normal" then spec.quality = quality end
  local created = surface.create_entity(spec)
  if not created or not created.valid then
    ainv.insert({ name = chosen_item, count = chosen_count, quality = quality })
    return { ok = false, reason = "create_failed", name = name }
  end

  local applied_recipe = nil
  if recipe ~= nil and recipe ~= "" then
    pcall(function() created.set_recipe(recipe); applied_recipe = recipe end)
  end
  if ent.bar ~= nil then
    pcall(function()
      local cinv = created.get_inventory(defines.inventory.chest)
      if cinv and cinv.supports_bar() then cinv.set_bar(math.floor(tonumber(ent.bar)) + 1) end
    end)
  end
  if type(ent.filters) == "table" then
    pcall(function()
      created.use_filters = true
      for idx, fname in ipairs(ent.filters) do
        if type(fname) == "string" then created.set_filter(idx, { name = fname }) end
      end
    end)
  end

  if args._stream_fx then
    MCP.fx_entity(surface, force, created, "[" .. (rec.name or "AI") .. "] 放置: " .. name, { r = 0.25, g = 0.92, b = 0.55, a = 0.96 }, 480)
  end
  return {
    ok = true,
    entity = {
      name = created.name,
      unit_number = created.unit_number,
      position = MCP.P(created.position),
      direction = MCP.dir(created.direction),
      recipe = applied_recipe,
    },
    consumed = { item = chosen_item, count = chosen_count, quality = quality },
    remaining_in_inventory = ainv.get_item_count({ name = chosen_item, quality = quality }),
  }
end

-- ==================== TRANSFER (PUT FUEL/ITEMS / TAKE OUTPUT) ====================
if action == "transfer" then
  local rec, c = require_agent()
  local s = c.surface
  local target = nil
  if args.unit_number then
    local un = tonumber(args.unit_number)
    local near = s.find_entities_filtered({ force = c.force, position = c.position, radius = 64 })
    for _, e in pairs(near) do
      if e.unit_number == un then target = e break end
    end
  elseif args.x ~= nil and args.y ~= nil then
    local hits = s.find_entities_filtered({ force = c.force, position = { tonumber(args.x), tonumber(args.y) }, radius = 1.5 })
    for _, e in pairs(hits) do
      if e.valid and e ~= c then target = e break end
    end
  end
  if not target or not target.valid then
    return { ok = false, reason = "target_entity_not_found" }
  end
  if target.force ~= c.force then
    return { ok = false, reason = "not_own_force" }
  end
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local dx, dy = target.position.x - c.position.x, target.position.y - c.position.y
  local dist = math.sqrt(dx * dx + dy * dy)
  if dist > rd + 2.0 then
    return {
      ok = false,
      reason = "out_of_reach",
      target_position = MCP.P(target.position),
      agent_position = MCP.P(c.position),
      distance = MCP.round(dist, 2),
      reach_distance = MCP.round(rd, 2),
    }
  end

  local ainv = c.get_main_inventory()
  local put_done, take_done = {}, {}

  -- Put items from AI backpack into target entity
  if type(args.put) == "table" then
    for iname, req_cnt in pairs(args.put) do
      local n = math.floor(tonumber(req_cnt) or 0)
      if n > 0 then
        local have = ainv.get_item_count(iname)
        local try_n = math.min(have, n)
        if try_n > 0 then
          local ins = target.insert({ name = iname, count = try_n })
          if ins > 0 then
            ainv.remove({ name = iname, count = ins })
            put_done[iname] = ins
          end
        end
      end
    end
  end

  -- Take output/chest items from target entity into AI backpack
  local out_invs = {}
  for _, inv_id in ipairs({
    defines.inventory.furnace_result,
    defines.inventory.assembling_machine_output,
    defines.inventory.chest,
    defines.inventory.burnt_result,
  }) do
    local ok_i, inv = pcall(function() return target.get_inventory(inv_id) end)
    if ok_i and inv and inv.valid then out_invs[#out_invs + 1] = inv end
  end

  if args.take_all == true then
    for _, tinv in ipairs(out_invs) do
      for _, it in pairs(tinv.get_contents()) do
        local ins = ainv.insert({ name = it.name, count = it.count, quality = it.quality or "normal" })
        if ins > 0 then
          tinv.remove({ name = it.name, count = ins, quality = it.quality or "normal" })
          take_done[it.name] = (take_done[it.name] or 0) + ins
        end
      end
    end
  elseif type(args.take) == "table" then
    for iname, req_cnt in pairs(args.take) do
      local rem = math.floor(tonumber(req_cnt) or 0)
      for _, tinv in ipairs(out_invs) do
        if rem <= 0 then break end
        local have = tinv.get_item_count(iname)
        local take_n = math.min(have, rem)
        if take_n > 0 then
          local ins = ainv.insert({ name = iname, count = take_n })
          if ins > 0 then
            tinv.remove({ name = iname, count = ins })
            take_done[iname] = (take_done[iname] or 0) + ins
            rem = rem - ins
          end
        end
      end
    end
  end

  if args._stream_fx then
    MCP.fx_entity(s, c.force, target, "[" .. (rec.name or "AI") .. "] 装卸物料", { r = 0.35, g = 0.9, b = 1.0, a = 0.95 }, 360)
  end
  return {
    ok = true,
    target = { name = target.name, unit_number = target.unit_number, position = MCP.P(target.position) },
    put = put_done,
    taken = take_done,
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
  local tech_name = args.technology
  if type(tech_name) ~= "string" or tech_name == "" then
    MCP.err("technology name is required")
  end
  local tech = force.technologies[tech_name]
  if not tech then
    return { ok = false, reason = "unknown_technology", technology = tech_name }
  end
  if tech.researched then
    return { ok = false, reason = "already_researched", technology = tech_name }
  end
  -- Strictly enforce prerequisite chain (never unlock locked tech for free!)
  local missing_prereqs = {}
  for pname, pre in pairs(tech.prerequisites or {}) do
    if not pre.researched then
      -- Also allow if already queued ahead of this tech when op == "queue"
      local in_queue = false
      if op == "queue" then
        for _, q in ipairs(force.research_queue or {}) do
          if q.name == pname then in_queue = true break end
        end
      end
      if not in_queue then missing_prereqs[#missing_prereqs + 1] = pname end
    end
  end
  if #missing_prereqs > 0 then
    table.sort(missing_prereqs)
    return {
      ok = false,
      reason = "prerequisites_not_met",
      technology = tech_name,
      missing_prerequisites = MCP.arr(missing_prereqs),
    }
  end
  if op == "start" then
    force.research_queue = { tech_name }
  else
    local added = force.add_research(tech_name)
    if not added then
      return { ok = false, reason = "cannot_queue_research", technology = tech_name }
    end
  end
  local qnames = {}
  for _, q in ipairs(force.research_queue or {}) do qnames[#qnames + 1] = q.name end
  if args._stream_fx then
    MCP.fx_banner(force, "[AI] 开始研发科技: " .. tech_name, { r = 0.35, g = 0.88, b = 1.0, a = 0.96 }, 420)
  end
  return {
    ok = true,
    technology = tech_name,
    current_research = force.current_research and force.current_research.name or nil,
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
  local ok_imp, res_or_err = pcall(function()
    local st = inv[1]
    local rc = st.import_stack(bp_str)
    if rc ~= 0 and rc ~= -1 then error("import_stack failed with code " .. tostring(rc)) end
    if not st.is_blueprint then error("string must be a single blueprint (not a book)") end
    -- Strictly ghosts only (build_mode.normal, NEVER instant/revive!)
    local ghosts = st.build_blueprint({
      surface = surface,
      force = force,
      position = pos,
      direction = dir,
      build_mode = defines.build_mode.normal,
    })
    return ghosts and #ghosts or 0
  end)
  inv.destroy()
  if not ok_imp then
    return { ok = false, reason = "ghost_placement_failed", detail = tostring(res_or_err) }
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
  return {
    ok = true,
    ghosts_placed = res_or_err,
    surface = surface.name,
    position = MCP.P(pos),
    note = "Ghosts only (zero free items). Construction bots or ai_place must supply real items to build them.",
  }
end

MCP.err("unknown ai_agent action: " .. tostring(action))
