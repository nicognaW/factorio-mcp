-- factory_snapshot: 1-tick executive decision briefing for 1-shot accurate planning.
-- Strictly fair-play: charted chunks only, own force only, zero hidden info.
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local agent_id = args.agent_id or "ai"
local sample_limit = math.max(1, math.min(20, tonumber(args.sample_limit) or 8))
local res_radius = math.max(32, math.min(300, tonumber(args.resource_radius) or 160))
local area = MCP.area(args, nil)

-- Helper: 2.0 + 2.1 safe output/fuel/fluid reads + optional pipe-connection diagnosis
local function read_fuel_and_output(e, diagnose_fluid)
  local fuel_n = nil
  pcall(function()
    local finv = e.get_fuel_inventory()
    if finv and finv.valid then
      local tot = 0
      for _, it in pairs(finv.get_contents()) do tot = tot + (it.count or 0) end
      fuel_n = tot
    end
  end)
  local out_items = nil
  pcall(function()
    local inv = e.get_output_inventory()
    if inv and inv.valid then
      local c = MCP.contents(inv)
      if c and next(c) then out_items = c end
    end
  end)
  local fluids, fluid_diag = MCP.read_fluids(surface, force, e, diagnose_fluid)
  return fuel_n, out_items, fluids, fluid_diag
end

-- 1. AI Engineer Companion state + active background jobs + craftable_now
local ref_x, ref_y = 0, 0
local agent_run_tps = 9.0
local agent_commute = nil
local agent_out = { active = false, agent_id = agent_id }
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if rec and rec.entity and rec.entity.valid then
  local c = rec.entity
  if type(__factorio_mcp_sync_crafts) == "function" then
    pcall(__factorio_mcp_sync_crafts, agent_id)
  end
  ref_x, ref_y = c.position.x, c.position.y
  agent_run_tps = MCP.agent_run_speed(c)
  agent_commute = MCP.commute_summary(rec, c, 0)
  local inv = MCP.contents(c.get_main_inventory()) or {}
  local walks = storage and storage.__factorio_mcp_walks
  local mines = storage and storage.__factorio_mcp_mines
  local wj, mj = walks and walks[agent_id], mines and mines[agent_id]
  local qsz = c.crafting_queue_size or 0
  local jobs = {
    walking = wj ~= nil and wj.active == true,
    mining = mj ~= nil and mj.active == true,
    crafting = qsz > 0,
    crafting_queue_size = qsz,
  }
  if jobs.walking then
    local wd = math.sqrt((wj.tx - ref_x)^2 + (wj.ty - ref_y)^2)
    jobs.walk = {
      target = { x = MCP.round(wj.tx, 1), y = MCP.round(wj.ty, 1) },
      distance = MCP.round(wd, 1),
      est_remaining_secs = MCP.est_walk_secs(wd, agent_run_tps),
    }
  end
  if jobs.mining then
    jobs.mine = { target = mj.target_name, gained = mj.gained or 0, target_count = mj.target_count or 1 }
  end

  -- Check which key early/mid-game items can be hand-crafted right now from backpack
  local key_crafts = {
    "wooden-chest", "iron-chest", "stone-furnace", "burner-mining-drill", "electric-mining-drill",
    "burner-inserter", "inserter", "transport-belt", "underground-belt", "splitter",
    "small-electric-pole", "pipe", "offshore-pump", "boiler", "steam-engine",
    "assembling-machine-1", "assembling-machine-2", "lab", "automation-science-pack",
    "logistic-science-pack", "iron-gear-wheel", "copper-cable", "electronic-circuit", "radar",
  }
  local craftable_now = {}
  for _, rname in ipairs(key_crafts) do
    local fr = force.recipes[rname]
    if fr and fr.enabled then
      local ok_cnt, max_n = pcall(function() return c.get_craftable_count(rname) end)
      if ok_cnt and type(max_n) == "number" and max_n > 0 then
        craftable_now[rname] = max_n
      end
    end
  end

  agent_out = {
    active = true,
    agent_id = agent_id,
    name = rec.name or "AI 工程师",
    position = MCP.P(c.position),
    health = MCP.round(c.health, 1),
    run_speed_tiles_per_sec = agent_run_tps,
    commute = agent_commute,
    active_jobs = jobs,
    inventory = inv,
    craftable_now = craftable_now,
    hud = rec.hud and { state = rec.hud.effective_state or rec.hud.state, text = rec.hud.text or "" } or nil,
  }
else
  local pl = MCP.player(args, true)
  if pl and pl.valid then
    ref_x, ref_y = pl.position.x, pl.position.y
  end
end

-- 2. Factory health & actionable stalled machines (sorted by distance from agent!)
local prod_types = {
  "assembling-machine", "furnace", "mining-drill", "lab", "rocket-silo",
  "boiler", "generator", "reactor", "offshore-pump", "agricultural-tower", "fusion-reactor",
}
local status_names = {}
for k, v in pairs(defines.entity_status) do status_names[v] = k end
local ok_statuses = {
  [defines.entity_status.working] = true,
  [defines.entity_status.normal] = true,
}
local mach_flt = { force = force, type = prod_types }
if area then mach_flt.area = area end
local machines = surface.find_entities_filtered(mach_flt)
local working = 0
local no_fuel_boilers = 0
local issues_by_status = {}
local stalled_all = {}
local entity_counts = {}
for _, e in ipairs(machines) do
  entity_counts[e.name] = (entity_counts[e.name] or 0) + 1
  local st = e.status
  if st == nil or ok_statuses[st] then
    working = working + 1
  else
    local sname = status_names[st] or tostring(st)
    issues_by_status[sname] = (issues_by_status[sname] or 0) + 1
    local is_boiler_no_fuel = (sname == "no_fuel") and (e.type == "boiler" or e.type == "reactor" or e.type == "burner-generator")
    if is_boiler_no_fuel then no_fuel_boilers = no_fuel_boilers + 1 end
    local p = e.position
    local d = math.sqrt((p.x - ref_x)^2 + (p.y - ref_y)^2)
    stalled_all[#stalled_all + 1] = { e = e, status = sname, dist = d, crit = is_boiler_no_fuel and 1 or 0 }
  end
end
table.sort(stalled_all, function(a, b)
  if a.crit ~= b.crit then return a.crit > b.crit end
  return a.dist < b.dist
end)
local actionable = {}
local fluid_unpiped_n, fluid_blocked_n, fluid_upstream_n = 0, 0, 0
local fluid_blocked_hint = nil
for i = 1, math.min(#stalled_all, sample_limit) do
  local item = stalled_all[i]
  local e = item.e
  local rname = nil
  pcall(function() local r = e.get_recipe(); if r then rname = r.name end end)
  local is_fluid_issue = (item.status == "no_input_fluid" or item.status == "fluid_ingredient_shortage")
  local fuel_n, out_items, fluids, fluid_diag = read_fuel_and_output(e, is_fluid_issue)
  if is_fluid_issue and fluid_diag then
    if fluid_diag.sub_cause == "blocked_by_misoriented_pipe" then
      fluid_blocked_n = fluid_blocked_n + 1
      if not fluid_blocked_hint and fluid_diag.hint then fluid_blocked_hint = fluid_diag.hint end
    elseif fluid_diag.likely_cause == "disconnected_no_pipe_attached" then
      fluid_unpiped_n = fluid_unpiped_n + 1
    else
      fluid_upstream_n = fluid_upstream_n + 1
    end
  end
  actionable[#actionable + 1] = {
    unit_number = e.unit_number,
    name = e.name,
    status = item.status,
    position = MCP.P(e.position),
    distance = MCP.round(item.dist, 1),
    est_walk_secs = MCP.est_walk_secs(item.dist, agent_run_tps),
    recipe = rname,
    fuel_count = fuel_n,
    output_items = out_items,
    fluids = fluids,
    fluid_diagnosis = fluid_diag,
  }
end

-- 3. Economy (top 12 items by 1m production/consumption) + Power summary
local top_items = {}
pcall(function()
  local stats = force.get_item_production_statistics(surface)
  local seen = {}
  local list = {}
  local prec = defines.flow_precision_index.one_minute
  for iname, tot in pairs(stats.input_counts or {}) do
    seen[iname] = true
    local p1m = stats.get_flow_count({ name = iname, precision_index = prec, count = true, category = "input" }) or 0
    local c1m = stats.get_flow_count({ name = iname, precision_index = prec, count = true, category = "output" }) or 0
    list[#list + 1] = { name = iname, prod_1m = MCP.round(p1m, 1), cons_1m = MCP.round(c1m, 1), prod_total = tot }
  end
  for iname, tot in pairs(stats.output_counts or {}) do
    if not seen[iname] then
      local c1m = stats.get_flow_count({ name = iname, precision_index = prec, count = true, category = "output" }) or 0
      list[#list + 1] = { name = iname, prod_1m = 0, cons_1m = MCP.round(c1m, 1), prod_total = 0, cons_total = tot }
    end
  end
  table.sort(list, function(a, b)
    local sa = a.prod_1m + a.cons_1m
    local sb = b.prod_1m + b.cons_1m
    if sa ~= sb then return sa > sb end
    return (a.prod_total or 0) > (b.prod_total or 0)
  end)
  for i = 1, math.min(#list, 12) do top_items[i] = list[i] end
end)

local power_summary = { networks = 0, active_networks = 0, gen_kw = 0, cons_kw = 0, min_satisfaction = 1.0 }
local unpowered_island_list = {}
local ins_flt_shared = { force = force, type = "inserter" }
if area then ins_flt_shared.area = area end
local shared_inserters = surface.find_entities_filtered(ins_flt_shared)
local aux_flt_shared = { force = force, type = { "pump", "radar", "roboport", "laser-turret", "beacon" } }
if area then aux_flt_shared.area = area end
local shared_aux_ents = surface.find_entities_filtered(aux_flt_shared)
pcall(function()
  local unpowered_by_net = {}
  local ST_NO_POWER = defines.entity_status.no_power
  local ST_LOW_POWER = defines.entity_status.low_power
  local function record_unpowered_list(list)
    for i = 1, #list do
      local m = list[i]
      local st = m.status
      if st == ST_NO_POWER or st == ST_LOW_POWER then
        local enid = m.electric_network_id
        if enid then unpowered_by_net[enid] = (unpowered_by_net[enid] or 0) + 1 end
      end
    end
  end
  -- Reuse already-scanned machines, inserters, and auxiliary entities instead of re-scanning the entire map
  if area then
    local mlist = surface.find_entities_filtered({
      force = force,
      type = { "assembling-machine", "furnace", "mining-drill", "lab", "rocket-silo", "radar", "inserter", "pump", "roboport", "laser-turret", "beacon" },
    })
    record_unpowered_list(mlist)
  else
    record_unpowered_list(machines)
    record_unpowered_list(shared_inserters)
    record_unpowered_list(shared_aux_ents)
  end
  local poles = surface.find_entities_filtered({ force = force, type = "electric-pole" })
  local seen_sub = {}
  local seen_pole = {}
  local active_min_sat = nil
  local primary_cons_w, primary_sat = nil, nil
  local has_active_gen = false
  for _, pole in ipairs(poles) do
    local nid = pole.electric_network_id
    if nid then
      local sub_id, parent_net = nil, nil
      pcall(function()
        local sub = pole.electric_network
        if sub then
          sub_id = sub.id
          parent_net = sub.parent_network
        end
      end)
      local already_seen = false
      if sub_id ~= nil then
        if seen_sub[sub_id] then
          already_seen = true
        else
          seen_sub[sub_id] = true
          if parent_net then
            pcall(function()
              for _, subn in pairs(parent_net.sub_networks or {}) do
                if subn.id ~= nil then seen_sub[subn.id] = true end
              end
            end)
          end
        end
      else
        if seen_pole[nid] then
          already_seen = true
        else
          seen_pole[nid] = true
        end
      end
      if not already_seen then
        power_summary.networks = power_summary.networks + 1
        local stats = (parent_net and parent_net.statistics) or pole.electric_network_statistics
        local g, c_w = 0, 0
        if stats then
          for name, _ in pairs(stats.output_counts or {}) do
            g = g + (stats.get_flow_count({ name = name, precision_index = defines.flow_precision_index.five_seconds, category = "output" }) or 0) * 60
          end
          for name, _ in pairs(stats.input_counts or {}) do
            c_w = c_w + (stats.get_flow_count({ name = name, precision_index = defines.flow_precision_index.five_seconds, category = "input" }) or 0) * 60
          end
          power_summary.gen_kw = MCP.round(power_summary.gen_kw + g / 1000, 1)
          power_summary.cons_kw = MCP.round(power_summary.cons_kw + c_w / 1000, 1)
        end
        local rt_sat, rt_load, rt_max_prod, rt_acc = nil, nil, nil, nil
        if parent_net then
          pcall(function()
            local fl = parent_net.flow_last_tick
            if fl then
              if fl.consumption_satisfaction ~= nil then rt_sat = fl.consumption_satisfaction end
              if fl.production_satisfaction ~= nil then rt_load = fl.production_satisfaction end
              if fl.maximum_production ~= nil then rt_max_prod = fl.maximum_production end
              if fl.accumulator_energy ~= nil then rt_acc = fl.accumulator_energy end
            end
          end)
        end
        local stalled_on_net = 0
        local counted_ids = {}
        local function add_net_stalled(id)
          if id ~= nil and not counted_ids[id] then
            counted_ids[id] = true
            stalled_on_net = stalled_on_net + (unpowered_by_net[id] or 0)
          end
        end
        add_net_stalled(nid)
        if sub_id ~= nil then add_net_stalled(sub_id) end
        if parent_net then
          pcall(function()
            for _, subn in pairs(parent_net.sub_networks or {}) do
              add_net_stalled(subn.id)
            end
          end)
        end
        local zero_supply
        if rt_max_prod ~= nil then
          local no_acc = ((rt_acc or 0) == 0)
          local dead_gen = (g == 0 and (rt_sat == nil or rt_sat == 0))
          local decaying_dead_fragment = ((rt_sat == 0) and ((rt_load or 0) == 0) and g < 50000)
          zero_supply = no_acc and (rt_max_prod == 0 or dead_gen or decaying_dead_fragment)
        else
          zero_supply = (g == 0) and ((rt_acc or 0) == 0)
        end
        if c_w > 0 and not zero_supply then
          power_summary.active_networks = power_summary.active_networks + 1
          has_active_gen = has_active_gen or (g > 0) or ((rt_max_prod or 0) > 0)
          if rt_max_prod ~= nil and rt_max_prod > 0 then
            power_summary.max_production_kw = MCP.round((power_summary.max_production_kw or 0) + (rt_max_prod * 60 / 1000), 1)
          end
          local sat = (rt_sat ~= nil) and rt_sat or (g < c_w and (g / c_w) or 1.0)
          local sat_r = MCP.round(sat, 2)
          local load_pct = (rt_load ~= nil) and MCP.round(rt_load * 100, 1) or nil
          if primary_cons_w == nil or c_w > primary_cons_w then
            primary_cons_w = c_w
            primary_sat = sat_r
            if load_pct ~= nil then
              power_summary.primary_generator_load_pct = load_pct
              power_summary.primary_headroom_pct = MCP.round(math.max(0, 100 - load_pct), 1)
            end
          end
          if active_min_sat == nil or sat_r < active_min_sat then
            active_min_sat = sat_r
          end
          if load_pct ~= nil then
            if power_summary.max_generator_load_pct == nil or load_pct > power_summary.max_generator_load_pct then
              power_summary.max_generator_load_pct = load_pct
              power_summary.min_headroom_pct = MCP.round(math.max(0, 100 - load_pct), 1)
            end
          end
        elseif g > 0 then
          power_summary.active_networks = power_summary.active_networks + 1
          has_active_gen = true
          if rt_max_prod ~= nil and rt_max_prod > 0 then
            power_summary.max_production_kw = MCP.round((power_summary.max_production_kw or 0) + (rt_max_prod * 60 / 1000), 1)
          end
        elseif stalled_on_net > 0 or (c_w > 0 and zero_supply) then
          unpowered_island_list[#unpowered_island_list + 1] = {
            network_id = nid,
            position = MCP.P(pole.position),
            stalled_consumers = stalled_on_net,
          }
        end
      end
    end
  end
  if #unpowered_island_list > 0 then
    power_summary.unpowered_islands = #unpowered_island_list
    power_summary.unpowered_island_networks = MCP.arr(unpowered_island_list)
  end
  -- Exclude unlinked 0/0 pole islands from min_satisfaction when at least one active grid exists
  -- (prevents false 'TOTAL POWER BLACKOUT' alerts when main grid is healthy!).
  if active_min_sat ~= nil then
    power_summary.primary_network_satisfaction = primary_sat or active_min_sat
    power_summary.active_min_satisfaction = active_min_sat
    power_summary.min_satisfaction = active_min_sat
  elseif has_active_gen then
    power_summary.primary_network_satisfaction = 1.0
    power_summary.active_min_satisfaction = 1.0
    power_summary.min_satisfaction = 1.0
  elseif #unpowered_island_list > 0 then
    power_summary.min_satisfaction = 0.0
  else
    power_summary.min_satisfaction = 1.0
  end
  if power_summary.max_production_kw and power_summary.max_production_kw > 0 then
    power_summary.headroom_kw = MCP.round(math.max(0, power_summary.max_production_kw - (power_summary.gen_kw or 0)), 1)
  end
  -- Check boiler fuel production deficit (prevents silent coal depletion -> blackout)
  local boiler_cnt = 0
  local bfuels = {}
  for _, m in ipairs(machines) do
    if m.valid and m.type == "boiler" then
      boiler_cnt = boiler_cnt + 1
      pcall(function()
        if m.burner then
          local cb = m.burner.currently_burning
          if cb and cb.name and cb.name.name then bfuels[cb.name.name] = true end
          local finv = m.get_fuel_inventory()
          if finv and finv.valid then
            for _, it in pairs(finv.get_contents()) do
              if it and it.name then bfuels[it.name] = true end
            end
          end
        end
      end)
    end
  end
  if boiler_cnt > 0 then
    if next(bfuels) == nil then bfuels["coal"] = true end
    local istats = force.get_item_production_statistics(surface)
    local prec1m = defines.flow_precision_index.one_minute
    if istats then
      for fname, _ in pairs(bfuels) do
        local p1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "input" }) or 0
        local c1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "output" }) or 0
        if c1m >= 10 and p1m < c1m * 0.98 then
          power_summary.fuel_supply_deficit = {
            item = fname,
            prod_1m = MCP.round(p1m, 1),
            cons_1m = MCP.round(c1m, 1),
            deficit_1m = MCP.round(c1m - p1m, 1),
            boilers = boiler_cnt,
          }
          break
        end
      end
    end
  end
end)

-- 3b. Dangling / misaligned, jammed & unpowered electric inserters + unpowered auxiliary electric buildings
local dangling_inserters_count = 0
local dangling_missing_pickup = 0
local jammed_inserters_count = 0
local unpowered_inserters_count = 0
local unpowered_inserter_list = {}
local unpowered_aux_count = 0
local unpowered_aux_list = {}
pcall(function()
  local ST_NO_POWER = defines.entity_status.no_power
  for i = 1, #shared_inserters do
    local ins = shared_inserters[i]
    if ins.valid then
      if ins.status == ST_NO_POWER then
        unpowered_inserters_count = unpowered_inserters_count + 1
        local p = ins.position
        local d = math.sqrt((p.x - ref_x)^2 + (p.y - ref_y)^2)
        unpowered_inserter_list[#unpowered_inserter_list + 1] = {
          unit_number = ins.unit_number,
          name = ins.name,
          position = MCP.P(p),
          distance = MCP.round(d, 1),
          est_walk_secs = MCP.est_walk_secs(d, agent_run_tps),
        }
      end
      local pt = ins.pickup_target
      local dt = ins.drop_target
      if not (pt ~= nil and pt.valid and dt ~= nil and dt.valid) then
        local info = MCP.inspect_inserter_targets(surface, force, ins)
        if info and info.issue then
          dangling_inserters_count = dangling_inserters_count + 1
          if info.missing_pickup then dangling_missing_pickup = dangling_missing_pickup + 1 end
        end
      end
      local hs = ins.held_stack
      if hs and hs.valid_for_read and MCP.inspect_inserter_jam(ins) then
        jammed_inserters_count = jammed_inserters_count + 1
      end
    end
  end
  if #unpowered_inserter_list > 1 then
    table.sort(unpowered_inserter_list, function(a, b) return a.distance < b.distance end)
  end
  while #unpowered_inserter_list > sample_limit do table.remove(unpowered_inserter_list) end

  for i = 1, #shared_aux_ents do
    local ae = shared_aux_ents[i]
    if ae.valid and ae.status == ST_NO_POWER then
      unpowered_aux_count = unpowered_aux_count + 1
      local p = ae.position
      local d = math.sqrt((p.x - ref_x)^2 + (p.y - ref_y)^2)
      unpowered_aux_list[#unpowered_aux_list + 1] = {
        unit_number = ae.unit_number,
        name = ae.name,
        type = ae.type,
        position = MCP.P(p),
        distance = MCP.round(d, 1),
        est_walk_secs = MCP.est_walk_secs(d, agent_run_tps),
      }
    end
  end
  if #unpowered_aux_list > 1 then
    table.sort(unpowered_aux_list, function(a, b) return a.distance < b.distance end)
  end
  while #unpowered_aux_list > sample_limit do table.remove(unpowered_aux_list) end
end)

-- 3c. Empty & low-ammo turrets check (own force proactive defense gap)
local empty_turrets_count = 0
local low_ammo_turrets_count = 0
local low_ammo_turrets_list = {}
pcall(function()
  local t_flt = { force = force, type = "ammo-turret" }
  if area then t_flt.area = area end
  local turrets = surface.find_entities_filtered(t_flt)
  local INV_TURRET_AMMO = defines.inventory.turret_ammo
  for i = 1, #turrets do
    local t = turrets[i]
    if t.valid then
      local ammo_cnt = 0
      local inv = t.get_inventory(INV_TURRET_AMMO)
      if inv and inv.valid then
        local ic = inv.get_contents()
        for j = 1, #ic do ammo_cnt = ammo_cnt + (ic[j].count or 0) end
      end
      if ammo_cnt <= 0 then
        empty_turrets_count = empty_turrets_count + 1
      elseif ammo_cnt < 10 then
        low_ammo_turrets_count = low_ammo_turrets_count + 1
        local p = t.position
        local d = math.sqrt((p.x - ref_x)^2 + (p.y - ref_y)^2)
        low_ammo_turrets_list[#low_ammo_turrets_list + 1] = {
          unit_number = t.unit_number,
          name = t.name,
          position = MCP.P(p),
          ammo_count = ammo_cnt,
          distance = MCP.round(d, 1),
        }
      end
    end
  end
  if #low_ammo_turrets_list > 1 then
    table.sort(low_ammo_turrets_list, function(a, b)
      if a.ammo_count ~= b.ammo_count then return a.ammo_count < b.ammo_count end
      return a.distance < b.distance
    end)
  end
  while #low_ammo_turrets_list > 4 do table.remove(low_ammo_turrets_list) end
end)

-- 4. Research summary + next 8 available technologies (with Factorio 2.1 research_trigger!)
local cr = force.current_research
local qnames = {}
for _, q in ipairs(force.research_queue or {}) do qnames[#qnames + 1] = q.name end
local researched_n, avail = 0, {}
for tname, t in pairs(force.technologies) do
  if t.researched then
    researched_n = researched_n + 1
  elseif t.enabled then
    local ok = true
    for _, pre in pairs(t.prerequisites or {}) do if not pre.researched then ok = false break end end
    if ok then
      local entry = { name = tname }
      local cost = 999999
      pcall(function()
        if t.prototype.research_trigger then
          entry.trigger = MCP.S(t.prototype.research_trigger, 8)
          entry.saved_progress = MCP.round(t.saved_progress or 0, 3)
          cost = 0
        else
          cost = t.research_unit_count or 100
          entry.unit_count = cost
          local ings = {}
          for _, i in pairs(t.research_unit_ingredients or {}) do ings[#ings + 1] = i.name end
          entry.packs = MCP.arr(ings)
        end
      end)
      entry._cost = cost
      avail[#avail + 1] = entry
    end
  end
end
table.sort(avail, function(a, b)
  if a._cost ~= b._cost then return a._cost < b._cost end
  return a.name < b.name
end)
local next_avail = {}
for i = 1, math.min(#avail, 8) do
  local a = avail[i]
  a._cost = nil
  next_avail[i] = a
end

-- 5. Nearest charted resources + water (sorted by distance from AI Engineer!)
local nearest_res = {}
local charted_chunk_cache = {}
local function chunk_charted(tx, ty)
  if not fair then return true end
  local cx, cy = math.floor(tx / 32), math.floor(ty / 32)
  local ck = cx * 100000 + cy
  local v = charted_chunk_cache[ck]
  if v == nil then
    v = MCP.is_charted(surface, force, tx, ty) == true
    charted_chunk_cache[ck] = v
  end
  return v
end
local r_area = { { ref_x - res_radius, ref_y - res_radius }, { ref_x + res_radius, ref_y + res_radius } }
local r_ents = surface.find_entities_filtered({ area = r_area, type = "resource" })
local best_tile = {}
for i = 1, #r_ents do
  local e = r_ents[i]
  local p = e.position
  if chunk_charted(p.x, p.y) then
    local d = (p.x - ref_x)^2 + (p.y - ref_y)^2
    local cur = best_tile[e.name]
    if not cur or d < cur.d2 then
      best_tile[e.name] = { d2 = d, x = p.x, y = p.y, tiles = 1, amount = e.amount }
    else
      cur.tiles = cur.tiles + 1
      cur.amount = cur.amount + e.amount
    end
  end
end
for rname, info in pairs(best_tile) do
  local rd_val = math.sqrt(info.d2)
  nearest_res[rname] = {
    nearest = { x = MCP.round(info.x, 1), y = MCP.round(info.y, 1) },
    distance = MCP.round(rd_val, 1),
    est_walk_secs = MCP.est_walk_secs(rd_val, agent_run_tps),
    visible_tiles = info.tiles,
    visible_amount = info.amount,
  }
end
-- Also locate nearest charted water tile for steam power (expanding perimeter rings + chunk-cached visibility:
-- eliminates 6,561 get_tile brute-force sweeps when the agent is >56 tiles from water!)
pcall(function()
  local wnames = {}
  local wset = {}
  for _, tn in ipairs({ "water", "deepwater", "water-shallow", "water-mud" }) do
    if prototypes.tile[tn] then
      wnames[#wnames + 1] = tn
      wset[tn] = true
    end
  end
  if #wnames > 0 then
    local best_w = nil
    local function consider_tile(tx, ty)
      if chunk_charted(tx, ty) then
        local d2 = (tx - ref_x)^2 + (ty - ref_y)^2
        if not best_w or d2 < best_w.d2 then best_w = { d2 = d2, x = tx, y = ty } end
      end
    end
    -- Fast path: check small expanding boxes first (24, 56 tiles) with count_tiles_filtered(limit=1)
    for _, ring in ipairs({ 24, 56 }) do
      local r = math.min(ring, res_radius)
      local box = { { ref_x - r, ref_y - r }, { ref_x + r, ref_y + r } }
      if surface.count_tiles_filtered({ area = box, name = wnames, limit = 1 }) > 0 then
        local wtiles = surface.find_tiles_filtered({ area = box, name = wnames })
        local step = (#wtiles > 1500) and math.ceil(#wtiles / 1500) or 1
        for i = 1, #wtiles, step do
          local p = wtiles[i].position
          consider_tile(p.x, p.y)
        end
        if best_w then break end
      end
      if r >= res_radius then break end
    end
    -- Outer fallback (r > 56): expanding perimeter rings (step 4) with branch-and-bound early stop
    if not best_w and res_radius > 56 then
      if surface.count_tiles_filtered({ area = r_area, name = wnames, limit = 1 }) > 0 then
        local cx0, cy0 = math.floor(ref_x), math.floor(ref_y)
        local rmax = math.floor(res_radius)
        local function probe_water(tx, ty)
          local dx, dy = tx - ref_x, ty - ref_y
          local d2 = dx * dx + dy * dy
          if best_w and d2 >= best_w.d2 then return end
          if not chunk_charted(tx, ty) then return end
          local t = surface.get_tile(tx, ty)
          if t and t.valid and wset[t.name] then
            best_w = { d2 = d2, x = tx, y = ty }
          end
        end
        for ring = 60, rmax, 4 do
          -- Exact Euclidean lower bound for any tile outside Chebyshev distance `ring` is `ring^2`
          if best_w and (ring * ring) >= best_w.d2 then break end
          for dx = -ring, ring, 4 do
            probe_water(cx0 + dx, cy0 - ring)
            probe_water(cx0 + dx, cy0 + ring)
          end
          for dy = -ring + 4, ring - 4, 4 do
            probe_water(cx0 - ring, cy0 + dy)
            probe_water(cx0 + ring, cy0 + dy)
          end
        end
        if best_w then
          local bx0, by0 = math.floor(best_w.x), math.floor(best_w.y)
          for ry = by0 - 3, by0 + 3 do
            for rx = bx0 - 3, bx0 + 3 do
              local t = surface.get_tile(rx, ry)
              if t and t.valid and wset[t.name] then
                consider_tile(rx, ry)
              end
            end
          end
        end
      end
    end
    if best_w then
      local wd_val = math.sqrt(best_w.d2)
      nearest_res["water"] = {
        nearest = { x = MCP.round(best_w.x, 1), y = MCP.round(best_w.y, 1) },
        distance = MCP.round(wd_val, 1),
        est_walk_secs = MCP.est_walk_secs(wd_val, agent_run_tps),
        tile_resource = true,
      }
    end
  end
end)

-- 6. Compact actionable decision hints (saves LLM diagnosis turns)
local hints = {}
if (issues_by_status["no_research_in_progress"] or 0) > 0 and not cr and #next_avail > 0 then
  hints[#hints + 1] = string.format(
    "%d lab(s) idle with no research queued -> call ai_research('%s') and restock science packs",
    issues_by_status["no_research_in_progress"],
    next_avail[1].name
  )
elseif cr and (force.research_progress or 0) >= 0.85 and #qnames <= 1 and #next_avail > 0 then
  hints[#hints + 1] = string.format(
    "research '%s' is %.0f%% done with no next tech queued -> pre-queue with ai_research(technology='%s', op='queue') to avoid lab downtime",
    cr.name, (force.research_progress or 0) * 100, next_avail[1].name
  )
end
local pack_diag = nil
if cr then
  local d = MCP.diagnose_research_packs(surface, force)
  if d and ((issues_by_status["missing_science_packs"] or 0) > 0 or d.lab_utilization_degraded == true or (type(d.unproduced_missing_packs) == "table" and #d.unproduced_missing_packs > 0)) then
    pack_diag = d
  end
end
if (issues_by_status["missing_science_packs"] or 0) > 0 and cr then
  if pack_diag and pack_diag.hint then
    hints[#hints + 1] = string.format(
      "%d lab(s) stalled with missing_science_packs -> %s",
      issues_by_status["missing_science_packs"],
      pack_diag.hint
    )
  else
    local packs = {}
    pcall(function()
      for _, ing in pairs(cr.research_unit_ingredients or {}) do
        packs[#packs + 1] = ing.name
      end
    end)
    hints[#hints + 1] = string.format(
      "%d lab(s) stalled with missing_science_packs for '%s' (needs: %s) -> restock labs or belt science packs",
      issues_by_status["missing_science_packs"],
      cr.name,
      (#packs > 0) and table.concat(packs, ", ") or "science packs"
    )
  end
end
if (issues_by_status["no_power"] or 0) > 0 then
  hints[#hints + 1] = string.format(
    "%d machine(s) stalled with no_power -> place electric poles connecting them to the main power grid (use plan_pole_route(only_unpowered=true))",
    issues_by_status["no_power"]
  )
end
if unpowered_inserters_count > 0 then
  hints[#hints + 1] = string.format(
    "%d electric inserter(s) have no_power -> call plan_pole_route(only_unpowered=true) and place electric poles to restore feed/ammo lines (see factory.unpowered_inserters)",
    unpowered_inserters_count
  )
end
if unpowered_aux_count > 0 then
  hints[#hints + 1] = string.format(
    "%d auxiliary electric building(s) (pump/radar/roboport/laser-turret/beacon) have no_power -> call plan_pole_route(only_unpowered=true) (see factory.unpowered_auxiliary)",
    unpowered_aux_count
  )
end
if no_fuel_boilers > 0 then
  hints[#hints + 1] = string.format(
    "CRITICAL: %d boiler/power-burner(s) out of fuel (power collapse risk! total no_fuel=%d) -> restore coal belt or run ai_transfer(radius=32, types=['boiler'], refuel={item:'coal', min_fuel:5, put_each:10})",
    no_fuel_boilers,
    issues_by_status["no_fuel"] or no_fuel_boilers
  )
elseif (issues_by_status["no_fuel"] or 0) > 0 then
  hints[#hints + 1] = string.format(
    "%d burner(s) out of fuel -> run ai_transfer(radius=32, take_all=true, refuel={item:'coal', min_fuel:5, put_each:10})",
    issues_by_status["no_fuel"]
  )
end
if (issues_by_status["no_input_fluid"] or 0) > 0 then
  if fluid_blocked_n > 0 and fluid_blocked_hint then
    hints[#hints + 1] = string.format(
      "%d machine(s) stalled with no_input_fluid (%d blocked by misoriented pipe!) -> %s",
      issues_by_status["no_input_fluid"], fluid_blocked_n, fluid_blocked_hint
    )
  elseif fluid_unpiped_n > 0 then
    hints[#hints + 1] = string.format(
      "%d machine(s) stalled with no_input_fluid (%d disconnected/missing pipe, %d upstream empty/stalled) -> connect pipes to disconnected machines (see actionable_stalled[*].fluid_diagnosis)",
      issues_by_status["no_input_fluid"], fluid_unpiped_n, fluid_upstream_n
    )
  else
    hints[#hints + 1] = string.format(
      "%d machine(s) stalled with no_input_fluid -> inspect actionable_stalled[*].fluid_diagnosis & offshore-pump/upstream boiler",
      issues_by_status["no_input_fluid"]
    )
  end
end
if (issues_by_status["fluid_ingredient_shortage"] or 0) > 0 then
  hints[#hints + 1] = string.format(
    "%d machine(s) stalled with fluid_ingredient_shortage -> inspect actionable_stalled[*].fluid_diagnosis and scale up upstream fluid production (e.g. oil-refinery / pumpjack / offshore-pump)",
    issues_by_status["fluid_ingredient_shortage"]
  )
end
if #unpowered_island_list > 0 then
  hints[#hints + 1] = string.format(
    "%d unpowered island grid(s) with stalled machines (active grid satisfaction %.0f%%) -> link island poles to main power grid (see economy.power.unpowered_island_networks)",
    #unpowered_island_list,
    (power_summary.min_satisfaction or 0) * 100
  )
end
if power_summary.max_generator_load_pct and power_summary.max_generator_load_pct >= 85 and (power_summary.min_satisfaction or 1.0) >= 0.95 then
  hints[#hints + 1] = string.format(
    "power generator load is %.0f%% (headroom %.0f%%, >=85%% headroom threshold) -> expand boilers/steam-engines or solar before adding new power-heavy lines",
    power_summary.max_generator_load_pct,
    power_summary.min_headroom_pct or math.max(0, 100 - power_summary.max_generator_load_pct)
  )
end
if power_summary.fuel_supply_deficit then
  local fd = power_summary.fuel_supply_deficit
  hints[#hints + 1] = string.format(
    "BOILER FUEL DEFICIT: '%s' prod %.1f/m < cons %.1f/m across %d boiler(s) -> expand %s mining before boilers run dry!",
    fd.item, fd.prod_1m, fd.cons_1m, fd.boilers, fd.item
  )
end
if dangling_inserters_count > 0 then
  hints[#hints + 1] = string.format(
    "%d dangling inserter(s) have no pickup/drop target (%d missing pickup) -> check 1-tile alignment via factory_health_check().dangling_inserters",
    dangling_inserters_count,
    dangling_missing_pickup
  )
end
if jammed_inserters_count > 0 then
  hints[#hints + 1] = string.format(
    "%d inserter(s) jammed holding wrong item for target recipe -> clear hand with ai_transfer(unit_number=..., take_all=true) (see factory_health_check().jammed_inserters)",
    jammed_inserters_count
  )
end
if empty_turrets_count > 0 then
  hints[#hints + 1] = string.format(
    "%d ammo turret(s) have 0 ammo -> restock magazines via ai_transfer (see factory_health_check().empty_turrets)",
    empty_turrets_count
  )
end
if low_ammo_turrets_count > 0 then
  hints[#hints + 1] = string.format(
    "%d ammo turret(s) have low ammo (<10 mags) -> proactively restock via ai_maintenance_sweep(min_turret_ammo=10) before biter attacks drain them",
    low_ammo_turrets_count
  )
end
if (issues_by_status["full_output"] or 0) > 0 or (issues_by_status["waiting_for_space_in_destination"] or 0) > 0 then
  hints[#hints + 1] = "output backed up -> run ai_transfer(radius=32, take_all=true) to sweep finished products"
end
if agent_commute and agent_commute.warning then
  hints[#hints + 1] = agent_commute.warning
end

-- Fast 1-tick global mixed-belt lane scan so legacy or newly-created sushi belts are NEVER forgotten!
local mixed_belt_scan = MCP.scan_mixed_belt_lanes(surface, force, nil, math.min(sample_limit, 6))
local mixed_belts_count = mixed_belt_scan and mixed_belt_scan.clusters_count or 0
local mixed_belts_tiles = mixed_belt_scan and mixed_belt_scan.contaminated_tiles or 0
if mixed_belts_count > 0 then
  local first_mb = mixed_belt_scan.clusters[1]
  hints[#hints + 1] = string.format(
    "MIXED-BELT WARNING: %d mixed-lane belt cluster(s) (%d tile(s)) detected (e.g. [%s] at %.1f, %.1f) — NEVER share one belt lane across different items! Stop upstream leak first, then flush in-place with ai_flush_belt(unit_number=%s, keep_items=[...])!",
    mixed_belts_count,
    mixed_belts_tiles,
    (type(first_mb.items) == "table" and #first_mb.items > 0) and table.concat(first_mb.items, " + ") or "mixed items",
    first_mb.belt_position.x, first_mb.belt_position.y,
    tostring(first_mb.belt_unit_number)
  )
end

local opt_queue = {}
local function push_opt(prio, cat, cnt, action, target, force_slot)
  if #opt_queue >= (force_slot and 9 or 8) then return end
  opt_queue[#opt_queue + 1] = {
    priority = prio,
    category = cat,
    count = cnt,
    action = action,
    target = target,
  }
end

if no_fuel_boilers > 0 then
  push_opt("P0", "boiler_no_fuel", no_fuel_boilers, "Restore coal feed or run ai_transfer(types=['boiler'], refuel={item:'coal', min_fuel:5, put_each:10}) immediately", actionable[1] and actionable[1].position or nil)
end
if (power_summary.min_satisfaction or 1.0) < 0.95 then
  push_opt("P0", "power_brownout", 1, string.format("Power brownout (%.0f%% satisfaction) -> expand boilers/steam-engines/solar immediately", (power_summary.min_satisfaction or 0) * 100), nil)
elseif power_summary.max_generator_load_pct and power_summary.max_generator_load_pct >= 85 then
  push_opt("P0", "power_high_load", 1, string.format("Generator load %.0f%% (headroom %.0f%%) -> expand power generation before adding new factory load", power_summary.max_generator_load_pct, power_summary.min_headroom_pct or math.max(0, 100 - power_summary.max_generator_load_pct)), nil)
end
if power_summary.fuel_supply_deficit then
  local fd = power_summary.fuel_supply_deficit
  local prio = (no_fuel_boilers > 0 or (power_summary.max_generator_load_pct or 0) >= 85) and "P0" or "P1"
  push_opt(prio, "boiler_fuel_deficit", fd.boilers, string.format("Boiler fuel '%s' deficit (%.1f/m prod < %.1f/m cons) -> expand %s mining before blackout!", fd.item, fd.prod_1m, fd.cons_1m, fd.item), nil)
end
if (issues_by_status["no_power"] or 0) > 0 then
  push_opt("P0", "no_power", issues_by_status["no_power"], "Place electric poles linking unpowered machines to the main power grid via plan_pole_route(only_unpowered=true)", nil)
end
if unpowered_inserters_count > 0 then
  push_opt("P0", "unpowered_inserters", unpowered_inserters_count, "Place electric poles covering unpowered electric inserters via plan_pole_route(only_unpowered=true)", unpowered_inserter_list[1] and unpowered_inserter_list[1].position or nil)
end
if unpowered_aux_count > 0 then
  push_opt("P0", "unpowered_auxiliary", unpowered_aux_count, "Place electric poles covering unpowered pumps/radars/roboports/laser-turrets via plan_pole_route(only_unpowered=true)", unpowered_aux_list[1] and unpowered_aux_list[1].position or nil)
end
if empty_turrets_count > 0 then
  push_opt("P0", "empty_turrets", empty_turrets_count, "Restock ammo into empty turrets via ai_transfer (see factory_health_check().empty_turrets)", nil)
end
local rocket_prog = nil
pcall(function() rocket_prog = MCP.rocket_progression(surface, force) end)
if rocket_prog and rocket_prog.action_nudge then
  push_opt("P1", "rocket_launch_milestone", 1, rocket_prog.action_nudge, nil, true)
end
if low_ammo_turrets_count > 0 then
  local t1 = low_ammo_turrets_list[1]
  push_opt("P1", "low_ammo_turrets", low_ammo_turrets_count, "Proactively restock low-ammo turrets (<10 mags) via ai_maintenance_sweep(min_turret_ammo=10)", t1 and t1.position or nil)
end
if jammed_inserters_count > 0 then
  push_opt("P1", "jammed_inserters", jammed_inserters_count, "Clear jammed inserter hand via ai_transfer(take_all=true) or ai_configure(filters=...)", nil)
end
if mixed_belts_count > 0 then
  local first_mb = mixed_belt_scan.clusters[1]
  push_opt(
    "P1",
    "mixed_belts",
    mixed_belts_count,
    first_mb and first_mb.fix_hint or "Fix mixed-lane belt contamination: stop upstream leak then run ai_flush_belt(unit_number=..., keep_items=[...])",
    first_mb and first_mb.belt_position or nil
  )
end
if (issues_by_status["no_input_fluid"] or 0) > 0 or (issues_by_status["fluid_ingredient_shortage"] or 0) > 0 then
  push_opt("P1", "fluid_shortage", (issues_by_status["no_input_fluid"] or 0) + (issues_by_status["fluid_ingredient_shortage"] or 0), "Inspect actionable_stalled[*].fluid_diagnosis and connect pipes or scale upstream oil-refinery/boiler/pump", nil)
end
if (issues_by_status["missing_science_packs"] or 0) > 0 or cr == nil then
  push_opt("P1", "stalled_labs", issues_by_status["missing_science_packs"] or 1, (pack_diag and pack_diag.hint) or "Queue a ready technology via ai_research so labs never idle", nil)
end
local ghosts_cnt = surface.count_entities_filtered(area and { force = force, type = "entity-ghost", area = area } or { force = force, type = "entity-ghost" })
-- O(1) empty roboport network check so factory_snapshot surfaces 0-bot roboport stalemates immediately
local empty_roboport_network = nil
if not area then
  pcall(function()
    local lnets = force.logistic_networks and force.logistic_networks[surface.name] or nil
    if lnets and #lnets > 0 then
      local total_rp, total_cbots, total_lbots = 0, 0, 0
      local sample_rp = nil
      for _, ln in ipairs(lnets) do
        if ln and ln.valid then
          local cells = ln.cells or {}
          local ncells = #cells
          total_rp = total_rp + ncells
          total_cbots = total_cbots + (ln.all_construction_robots or 0)
          total_lbots = total_lbots + (ln.all_logistic_robots or 0)
          if not sample_rp and ncells > 0 and cells[1] and cells[1].owner and cells[1].owner.valid then
            sample_rp = {
              name = cells[1].owner.name,
              unit_number = cells[1].owner.unit_number,
              position = MCP.P(cells[1].owner.position),
            }
          end
        end
      end
      if total_rp > 0 and total_cbots == 0 and ghosts_cnt >= 5 then
        local rp_pos = sample_rp and sample_rp.position or nil
        empty_roboport_network = {
          roboports = total_rp,
          construction_bots = 0,
          logistic_bots = total_lbots,
          pending_ghosts = ghosts_cnt,
          sample_roboport = sample_rp,
          hint = string.format(
            "Roboport network has %d roboport(s) but 0 construction_bots while %d ghost(s) sit unbuilt! DO NOT claim robots will build ghosts — call logistic_networks() to locate idle construction-robots or insert bots into roboport unit_number=%s via ai_transfer!",
            total_rp, ghosts_cnt, tostring(sample_rp and sample_rp.unit_number or "?")
          ),
        }
        push_opt((ghosts_cnt >= 30) and "P0" or "P1", "empty_roboport_network", ghosts_cnt, empty_roboport_network.hint, rp_pos)
      end
    end
  end)
end
local non_boiler_no_fuel = (issues_by_status["no_fuel"] or 0) - no_fuel_boilers
if non_boiler_no_fuel > 0 then
  push_opt("P1", "no_fuel", non_boiler_no_fuel, "Refuel or belt coal to fuel-starved burners via ai_transfer(refuel=...)", nil)
end
-- Surface active 1m supply deficits directly in optimization_queue
for i = 1, #top_items do
  local it = top_items[i]
  if (it.cons_1m or 0) >= 5 and (it.cons_1m or 0) > (it.prod_1m or 0) * 1.05 then
    push_opt("P2", "supply_deficit:" .. tostring(it.name), 1, string.format("%s deficit (prod %.1f/m < cons %.1f/m) -> expand upstream production", tostring(it.name), it.prod_1m or 0, it.cons_1m or 0), nil)
    break
  end
end
if (issues_by_status["item_ingredient_shortage"] or 0) > 0 or (issues_by_status["no_ingredients"] or 0) > 0 then
  push_opt("P2", "ingredient_shortage", (issues_by_status["item_ingredient_shortage"] or 0) + (issues_by_status["no_ingredients"] or 0), "Scale upstream supply for starved assemblers", nil)
end
if dangling_inserters_count > 0 then
  push_opt("P2", "dangling_inserters", dangling_inserters_count, "Fix 1-tile alignment or remove unused dangling inserters", nil)
end
if (issues_by_status["no_minable_resources"] or 0) > 0 then
  push_opt("P2", "depleted_drills", issues_by_status["no_minable_resources"], "Relocate depleted mining drills to fresh ore tiles", nil)
end
if #opt_queue == 0 then
  push_opt("P2", "expand_throughput", 1, "All critical alarms clear — scale next science pack tier, smelting throughput, or mall reserves instead of idling", nil)
end

local top_opt = opt_queue[1]
local anti_idle = string.format(
  "DO NOT SLEEP/IDLE (%d/%d machines working): execute [%s] %s (%dx) now -> %s",
  working, #machines, top_opt.priority, top_opt.category, top_opt.count, top_opt.action
)
pcall(function()
  local cache_tasks = {}
  for i = 1, math.min(#opt_queue, 3) do cache_tasks[i] = opt_queue[i] end
  storage.__factorio_mcp_pressure = {
    tick = game.tick,
    source = "factory_snapshot",
    working = working,
    total = #machines,
    tasks = cache_tasks,
  }
end)

return {
  tick = game.tick,
  surface = surface.name,
  anti_idle_directive = anti_idle,
  optimization_queue = MCP.arr(opt_queue),
  hints = MCP.arr(hints),
  agent = agent_out,
  factory = {
    machines_total = #machines,
    machines_working = working,
    stalled_count = #stalled_all,
    no_fuel_boilers = (no_fuel_boilers > 0) and no_fuel_boilers or nil,
    dangling_inserters_count = (dangling_inserters_count > 0) and dangling_inserters_count or nil,
    jammed_inserters_count = (jammed_inserters_count > 0) and jammed_inserters_count or nil,
    mixed_belts_count = (mixed_belts_count > 0) and mixed_belts_count or nil,
    mixed_belts_tiles = (mixed_belts_tiles > 0) and mixed_belts_tiles or nil,
    mixed_belts = (mixed_belts_count > 0) and mixed_belt_scan.clusters or nil,
    unpowered_inserters_count = (unpowered_inserters_count > 0) and unpowered_inserters_count or nil,
    unpowered_inserters = (unpowered_inserters_count > 0) and MCP.arr(unpowered_inserter_list) or nil,
    unpowered_auxiliary_count = (unpowered_aux_count > 0) and unpowered_aux_count or nil,
    unpowered_auxiliary = (unpowered_aux_count > 0) and MCP.arr(unpowered_aux_list) or nil,
    empty_turrets_count = (empty_turrets_count > 0) and empty_turrets_count or nil,
    low_ammo_turrets_count = (low_ammo_turrets_count > 0) and low_ammo_turrets_count or nil,
    low_ammo_turrets = (low_ammo_turrets_count > 0) and MCP.arr(low_ammo_turrets_list) or nil,
    entity_counts = entity_counts,
    issues_by_status = issues_by_status,
    actionable_stalled = MCP.arr(actionable),
    ghosts = ghosts_cnt,
    empty_roboport_network = empty_roboport_network,
  },
  economy = {
    top_items_1m = MCP.arr(top_items),
    power = power_summary,
  },
  research = {
    researched_count = researched_n,
    current = cr and cr.name or nil,
    current_research = cr and cr.name or nil,
    progress = cr and MCP.round(force.research_progress, 3) or 0,
    research_progress = cr and MCP.round(force.research_progress, 3) or 0,
    queue = MCP.arr(qnames),
    next_available = MCP.arr(next_avail),
    pack_diagnosis = pack_diag,
  },
  nearest_resources = nearest_res,
  rocket_progression = rocket_prog,
}
