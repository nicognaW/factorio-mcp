-- One-shot factory health & bottleneck scan on a surface.
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
local max_samples = args.sample_limit or 8

-- 1. Stalled / non-working production machines
local prod_types = {
  "assembling-machine", "furnace", "mining-drill", "lab", "rocket-silo",
  "boiler", "generator", "reactor", "offshore-pump", "agricultural-tower", "fusion-reactor"
}
local status_names = {}
for k, v in pairs(defines.entity_status) do status_names[v] = k end
local ok_statuses = {
  [defines.entity_status.working] = true,
  [defines.entity_status.normal] = true,
  [defines.entity_status.full_burnt_result_output] = false,
}
if defines.entity_status.waiting_for_space_in_destination then
  ok_statuses[defines.entity_status.waiting_for_space_in_destination] = false
end

local flt = { force = f, type = prod_types }
if area then flt.area = area end
local ents = s.find_entities_filtered(flt)

local total_machines = #ents
local working = 0
local no_fuel_boilers = 0
local issues_by_status = {}
local samples_by_status = {}
local unpowered_by_net = {}
local contaminated_belts = {}
local seen_contam_belt = {}
local starved_scanned = 0
local starved_cap = (total_machines > 200) and 32 or 48
local starved_per_bucket = {}
local starved_ing_counts = {}
local starved_ing_recipes = {}
local backed_up_by_product = {}
local fx_stalled = {}
local fx_x1, fx_y1, fx_x2, fx_y2 = nil, nil, nil, nil
local charted_chunks = {}
local function is_charted_fast(px, py)
  local cx, cy = math.floor(px / 32), math.floor(py / 32)
  local ck = cx * 100000 + cy
  local v = charted_chunks[ck]
  if v == nil then
    v = MCP.is_charted(s, f, px, py) == true
    charted_chunks[ck] = v
  end
  return v
end

local STATUS_CN = {
  no_fuel = "缺燃料",
  no_ingredients = "无原料",
  no_input_fluid = "缺流体",
  full_output = "输出已满",
  waiting_for_space_in_destination = "输出堵塞",
  missing_science_packs = "缺科技包",
  no_research_in_progress = "未选科研",
  no_power = "断电",
  low_power = "电力不足",
  no_minable_resources = "矿已采尽",
  no_recipe = "未设配方",
  fluid_ingredient_shortage = "缺流体原料",
  item_ingredient_shortage = "缺物品原料",
  marked_for_deconstruction = "待拆除",
  disabled_by_control_behavior = "电路禁用",
}

local function diagnose_no_power(e)
  local power_diag = nil
  pcall(function()
    local enid = e.electric_network_id
    if enid then
      power_diag = {
        cause = "disconnected_grid_no_generator",
        electric_network_id = enid,
        hint = string.format(
          "Covered by electric pole (network #%d) with no connected power generation — bridge this pole to the main power grid.",
          enid
        ),
      }
    else
      local ep = e.position
      local nearby_poles = s.find_entities_filtered({
        position = ep,
        radius = 24,
        type = "electric-pole",
        force = f,
      })
      local best_pole, best_d2 = nil, 1e9
      for pi = 1, #nearby_poles do
        local pole = nearby_poles[pi]
        if pole.valid then
          local pp = pole.position
          local dx, dy = pp.x - ep.x, pp.y - ep.y
          local d2 = dx * dx + dy * dy
          if d2 < best_d2 then
            best_d2 = d2
            best_pole = pole
          end
        end
      end
      if best_pole then
        local pp = best_pole.position
        local dist = MCP.round(math.sqrt(best_d2), 2)
        local cheb = MCP.round(math.max(math.abs(pp.x - ep.x), math.abs(pp.y - ep.y)), 2)
        local srad = nil
        pcall(function() srad = best_pole.prototype.get_supply_area_distance() end)
        local gap = srad and MCP.round(math.max(0, cheb - srad), 2) or nil
        power_diag = {
          cause = "outside_pole_supply_area",
          nearest_pole = {
            name = best_pole.name,
            unit_number = best_pole.unit_number,
            position = MCP.P(pp),
            distance = dist,
            chebyshev_distance = cheb,
            supply_radius = srad and MCP.round(srad, 2) or nil,
            coverage_gap = gap,
          },
          hint = srad and string.format(
            "Outside electric pole coverage blind-spot (nearest %s at (%.1f, %.1f), %.1f tiles away vs %.1f supply radius) — place a pole closer to cover this entity.",
            best_pole.name, pp.x, pp.y, cheb, srad
          ) or string.format(
            "Outside electric pole coverage (nearest %s at (%.1f, %.1f), %.1f tiles away) — place a pole closer.",
            best_pole.name, pp.x, pp.y, dist
          ),
        }
      else
        power_diag = {
          cause = "no_pole_within_24_tiles",
          hint = "No electric pole within 24 tiles — extend a power pole line from the main grid.",
        }
      end
    end
  end)
  return power_diag
end

for _, e in pairs(ents) do
  if args._stream_fx and not area then
    local p = e.position
    if not fx_x1 or p.x < fx_x1 then fx_x1 = p.x end
    if not fx_y1 or p.y < fx_y1 then fx_y1 = p.y end
    if not fx_x2 or p.x > fx_x2 then fx_x2 = p.x end
    if not fx_y2 or p.y > fx_y2 then fx_y2 = p.y end
  end
  local st = e.status
  if st == nil or ok_statuses[st] then
    working = working + 1
  else
    local sname = status_names[st] or tostring(st)
    issues_by_status[sname] = (issues_by_status[sname] or 0) + 1
    if sname == "no_power" or sname == "low_power" then
      pcall(function()
        local enid = e.electric_network_id
        if enid then
          unpowered_by_net[enid] = (unpowered_by_net[enid] or 0) + 1
        end
      end)
    end
    local is_fluid_issue = (sname == "no_input_fluid" or sname == "fluid_ingredient_shortage")
    local is_boiler_no_fuel = (sname == "no_fuel") and (e.type == "boiler" or e.type == "reactor" or e.type == "burner-generator")
    if is_boiler_no_fuel then no_fuel_boilers = no_fuel_boilers + 1 end
    local arr = samples_by_status[sname]
    if not arr then arr = {}; samples_by_status[sname] = arr end
    local need_sample = (#arr < max_samples) or is_boiler_no_fuel
    local need_fx = (args._stream_fx and #fx_stalled < 128)
    local fluids, fluid_diag = nil, nil
    if need_sample or (need_fx and is_fluid_issue) then
      fluids, fluid_diag = MCP.read_fluids(s, f, e, is_fluid_issue)
    end
    if need_fx then
      local cn = STATUS_CN[sname] or sname
      local fx_status = sname
      if is_boiler_no_fuel then
        cn = "锅炉缺煤"
        fx_status = "boiler_no_fuel"
      elseif is_fluid_issue and fluid_diag and fluid_diag.likely_cause then
        if fluid_diag.sub_cause == "blocked_by_misoriented_pipe" then
          cn = "缺流体(错向管堵口)"
        elseif fluid_diag.likely_cause == "disconnected_no_pipe_attached" then
          cn = "缺流体(未接管)"
        elseif fluid_diag.likely_cause:sub(1, 17) == "upstream_stalled:" then
          cn = "缺流体(上游停机)"
        else
          cn = "缺流体(供液不足)"
        end
      end
      local p = e.position
      fx_stalled[#fx_stalled + 1] = { e = e, status = fx_status, cn = cn, x = p.x, y = p.y }
    end
    local is_starved_status = (sname == "item_ingredient_shortage" or sname == "no_ingredients" or sname == "missing_science_packs")
    local is_backed_up_status = (sname == "full_output" or sname == "not_enough_space_in_output" or sname == "waiting_for_space_in_destination")
    local starved_diag = nil
    local rec = nil
    local need_starved_scan = false
    if is_starved_status and starved_scanned < starved_cap then
      need_starved_scan = true
    end
    if need_sample or need_starved_scan or is_backed_up_status then
      local rok, r = pcall(function() return e.get_recipe() end)
      if rok and r then
        rec = r.name
        if is_backed_up_status and r.products then
          for _, pr in pairs(r.products) do
            if (pr.type or "item") == "item" and pr.name then
              local b = backed_up_by_product[pr.name]
              if not b then
                backed_up_by_product[pr.name] = { count = 1, sample = e }
              else
                b.count = b.count + 1
              end
            end
          end
        end
      end
    end
    if need_starved_scan then
      local bkey = (rec or e.name) .. ":" .. sname
      local bcnt = starved_per_bucket[bkey] or 0
      if need_sample or bcnt < 4 then
        starved_per_bucket[bkey] = bcnt + 1
        starved_scanned = starved_scanned + 1
        local do_trace = (#contaminated_belts < 4)
        starved_diag = MCP.diagnose_starved_machine(s, f, e, do_trace)
        if starved_diag then
          if not rec and starved_diag.recipe then rec = starved_diag.recipe end
          if starved_diag.missing_ingredients then
            for _, mi in ipairs(starved_diag.missing_ingredients) do
              starved_ing_counts[mi] = (starved_ing_counts[mi] or 0) + 1
              if rec then
                starved_ing_recipes[mi] = starved_ing_recipes[mi] or {}
                starved_ing_recipes[mi][rec] = true
              end
            end
          end
          if starved_diag.contaminated_belts then
            for _, cb in ipairs(starved_diag.contaminated_belts) do
              local key = cb.belt_unit_number or (tostring(cb.belt_position.x) .. "," .. tostring(cb.belt_position.y))
              if not seen_contam_belt[key] and #contaminated_belts < max_samples then
                seen_contam_belt[key] = true
                contaminated_belts[#contaminated_belts + 1] = {
                  machine = e.name,
                  machine_unit_number = e.unit_number,
                  machine_position = MCP.P(e.position),
                  recipe = rec,
                  missing_ingredients = starved_diag.missing_ingredients,
                  belt_name = cb.belt_name,
                  belt_unit_number = cb.belt_unit_number,
                  belt_position = cb.belt_position,
                  unexpected_items = cb.unexpected_items,
                  mixed_lanes = cb.mixed_lanes,
                  fuel_flooded_both_lanes = cb.fuel_flooded_both_lanes,
                  upstream_sources = cb.upstream_sources,
                }
              end
            end
          end
        end
      end
    end
    if need_sample then
      local fuel_n, out_items = nil, nil
      pcall(function()
        local finv = e.get_fuel_inventory()
        if finv and finv.valid then
          local tot = 0
          for _, it in pairs(finv.get_contents()) do tot = tot + (it.count or 0) end
          fuel_n = tot
        end
      end)
      pcall(function()
        local inv = e.get_output_inventory()
        if inv and inv.valid then
          local c = MCP.contents(inv)
          if c and next(c) then out_items = c end
        end
      end)
      local power_diag = (sname == "no_power") and diagnose_no_power(e) or nil
      local sample_entry = {
        name = e.name,
        unit_number = e.unit_number,
        position = MCP.P(e.position),
        recipe = rec,
        fuel_count = fuel_n,
        output_items = out_items,
        fluids = fluids,
        fluid_diagnosis = fluid_diag,
        power_diagnosis = power_diag,
        missing_ingredients = starved_diag and starved_diag.missing_ingredients or nil,
        input_belt_items = starved_diag and starved_diag.input_belt_items or nil,
        contaminated_belts = starved_diag and starved_diag.contaminated_belts or nil,
      }
      if is_boiler_no_fuel then
        table.insert(arr, 1, sample_entry)
        while #arr > max_samples do table.remove(arr) end
      else
        arr[#arr + 1] = sample_entry
      end
    end
  end
end

-- 2. Construction backlog (ghosts / deconstruction / upgrades)
local g_flt = { force = f, type = { "entity-ghost", "tile-ghost" } }
local d_flt = { force = f, to_be_deconstructed = true }
local u_flt = { force = f, to_be_upgraded = true }
if area then g_flt.area = area; d_flt.area = area; u_flt.area = area end
local backlog = {
  ghosts = s.count_entities_filtered(g_flt),
  to_be_deconstructed = s.count_entities_filtered(d_flt),
  to_be_upgraded = s.count_entities_filtered(u_flt),
}

-- 3. Damaged entities (< 85% HP) & destroyed building remnants (charted tiles only)
-- Fast path: single get_health_ratio() C++ call per entity instead of 2 (max_health + health).
local damaged = {}
local damaged_total = 0
local off_network_damaged_count = 0
local dmg_flt = { force = f }
if area then dmg_flt.area = area end
local dmg_list = s.find_entities_filtered(dmg_flt)
-- Pre-collect own-force roboport construction cells (O(roboports), microseconds) only if damaged entities exist
local dmg_cells = nil
for i = 1, #dmg_list do
  local e = dmg_list[i]
  local ratio = e.get_health_ratio()
  if ratio and ratio < 0.85 then
    damaged_total = damaged_total + 1
    if dmg_cells == nil then
      dmg_cells = {}
      pcall(function()
        local lnets = f.logistic_networks and f.logistic_networks[s.name] or nil
        if lnets then
          for _, ln in ipairs(lnets) do
            if ln and ln.valid and (ln.all_construction_robots or 0) > 0 then
              for _, cell in ipairs(ln.cells or {}) do
                if cell and cell.valid and cell.owner and cell.owner.valid then
                  local cr = cell.construction_radius or 0
                  if cr > 0 then
                    local cp = cell.owner.position
                    dmg_cells[#dmg_cells + 1] = { x = cp.x, y = cp.y, cr = cr }
                  end
                end
              end
            end
          end
        end
      end)
    end
    local ep = e.position
    local covered_by_bots = false
    for ci = 1, #dmg_cells do
      local c = dmg_cells[ci]
      if math.abs(ep.x - c.x) <= c.cr and math.abs(ep.y - c.y) <= c.cr then
        covered_by_bots = true
        break
      end
    end
    if not covered_by_bots then
      off_network_damaged_count = off_network_damaged_count + 1
    end
    if #damaged < max_samples then
      damaged[#damaged + 1] = {
        name = e.name,
        unit_number = e.unit_number,
        position = MCP.P(ep),
        health = MCP.round(e.health or 0, 1),
        max_health = e.max_health or 0,
        outside_roboport_coverage = (not covered_by_bots) or nil,
        manual_repair_required = (not covered_by_bots) or nil,
      }
    end
  end
end

local remnants_total = 0
local remnants_samples = {}
pcall(function()
  local rem_flt = { type = "corpse" }
  if area then rem_flt.area = area end
  for _, e in pairs(s.find_entities_filtered(rem_flt)) do
    if e.valid and type(e.name) == "string" and e.name:sub(-9) == "-remnants" then
      local ep = e.position
      if ep and (not fair or is_charted_fast(ep.x, ep.y)) then
        remnants_total = remnants_total + 1
        if #remnants_samples < max_samples then
          local guess = e.name:sub(1, #e.name - 9)
          remnants_samples[#remnants_samples + 1] = {
            name = e.name,
            entity_guess = guess,
            position = MCP.P(ep),
          }
        end
      end
    end
  end
end)

-- 4. Stalled trains
local train_issues = {}
local state_names = {}
for k, v in pairs(defines.train_state) do state_names[v] = k end
for _, tr in pairs(game.train_manager.get_trains({ force = f, surface = s })) do
  if tr.state == defines.train_state.no_path
    or tr.state == defines.train_state.destination_full
    or tr.state == defines.train_state.no_schedule
  then
    if #train_issues < max_samples then
      local front = tr.front_stock
      train_issues[#train_issues + 1] = {
        id = tr.id,
        state = state_names[tr.state] or tostring(tr.state),
        position = front and MCP.P(front.position) or nil,
      }
    end
  end
end

-- 5. Power brownout & unpowered-island check (Factorio 2.1 multi-grid + real-time flow_last_tick)
-- Pre-collect unpowered electric inserters & auxiliary electric buildings (pumps/radars/roboports/laser-turrets/beacons)
-- so unpowered pole islands serving only inserters or defense turrets are caught accurately.
local unpowered_aux_total = 0
local unpowered_aux_samples = {}
pcall(function()
  local aux_flt = { force = f, type = { "inserter", "pump", "radar", "roboport", "laser-turret", "beacon" } }
  if area then aux_flt.area = area end
  for _, ae in ipairs(s.find_entities_filtered(aux_flt)) do
    local st = ae.status
    if st == defines.entity_status.no_power or st == defines.entity_status.low_power then
      pcall(function()
        local enid = ae.electric_network_id
        if enid then unpowered_by_net[enid] = (unpowered_by_net[enid] or 0) + 1 end
      end)
      if st == defines.entity_status.no_power and ae.type ~= "inserter" then
        unpowered_aux_total = unpowered_aux_total + 1
        if #unpowered_aux_samples < max_samples then
          unpowered_aux_samples[#unpowered_aux_samples + 1] = {
            unit_number = ae.unit_number,
            name = ae.name,
            type = ae.type,
            position = MCP.P(ae.position),
            power_diagnosis = diagnose_no_power(ae),
          }
        end
        if args._stream_fx and #fx_stalled < 128 then
          local p = ae.position
          fx_stalled[#fx_stalled + 1] = { e = ae, status = "no_power", cn = "断电设施", x = p.x, y = p.y }
        end
      end
    end
  end
end)

local power_warnings = {}
local max_rt_load = 0
local seen_sub = {}
local seen_pole = {}
local poles = s.find_entities_filtered({ force = f, type = "electric-pole" })
for _, pole in pairs(poles) do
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
      local stats = (parent_net and parent_net.statistics) or pole.electric_network_statistics
      local prod, cons = 0, 0
      if stats then
        pcall(function()
          for name in pairs(stats.output_counts or {}) do
            prod = prod + stats.get_flow_count({ name = name, category = "output", precision_index = defines.flow_precision_index.five_seconds })
          end
          for name in pairs(stats.input_counts or {}) do
            cons = cons + stats.get_flow_count({ name = name, category = "input", precision_index = defines.flow_precision_index.five_seconds })
          end
        end)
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
      local no_acc = ((rt_acc or 0) == 0)
      local dead_gen = (prod == 0 and (rt_sat == nil or rt_sat == 0))
      local decaying_dead_fragment = ((rt_sat == 0) and ((rt_load or 0) == 0) and (prod * 60) < 50000)
      local zero_supply = no_acc and (((rt_max_prod or 0) == 0) or dead_gen or decaying_dead_fragment)
      if cons > 0 and not zero_supply then
        if rt_load ~= nil and rt_load > max_rt_load then max_rt_load = rt_load end
        local sat = (rt_sat ~= nil) and rt_sat or (prod / cons)
        local headroom_pct = (rt_load ~= nil) and MCP.round(math.max(0, (1 - rt_load) * 100), 1) or nil
        if sat < 0.95 then
          power_warnings[#power_warnings + 1] = {
            network_id = nid,
            reason = "brownout",
            satisfaction_pct = MCP.round(sat * 100, 1),
            generator_load_pct = (rt_load ~= nil) and MCP.round(rt_load * 100, 1) or nil,
            headroom_pct = headroom_pct,
            stalled_consumers = (stalled_on_net > 0) and stalled_on_net or nil,
            position = MCP.P(pole.position),
          }
        elseif rt_load ~= nil and rt_load >= 0.85 then
          power_warnings[#power_warnings + 1] = {
            network_id = nid,
            reason = "high_load",
            satisfaction_pct = MCP.round(sat * 100, 1),
            generator_load_pct = MCP.round(rt_load * 100, 1),
            headroom_pct = headroom_pct,
            max_production_kw = (rt_max_prod ~= nil) and MCP.round(rt_max_prod * 60 / 1000, 1) or nil,
            position = MCP.P(pole.position),
            hint = string.format(
              "Electric network #%d generator load is %.1f%% (headroom %.1f%% <= 15%%); expand power generation before adding heavy consumers.",
              nid, rt_load * 100, headroom_pct or 0
            ),
          }
        end
      elseif zero_supply and (stalled_on_net > 0 or cons > 0) then
        power_warnings[#power_warnings + 1] = {
          network_id = nid,
          reason = "unpowered_island",
          is_unpowered_fragment = (cons > 0) or nil,
          satisfaction_pct = 0.0,
          stalled_consumers = (stalled_on_net > 0) and stalled_on_net or nil,
          position = MCP.P(pole.position),
          hint = string.format(
            "Disconnected pole island #%d has 0 generators%s — bridge to main power grid via plan_pole_route(only_unpowered=true).",
            nid, stalled_on_net > 0 and string.format(" (%d unpowered consumers)", stalled_on_net) or ""
          ),
        }
      end
    end
  end
end

-- 5b. Installed vs working generator capacity collapse check (catches stalled boilers/steam-engines even when demand is low)
pcall(function()
  local ok_st = { [defines.entity_status.working] = true, [defines.entity_status.normal] = true }
  local gens = s.find_entities_filtered({ force = f, type = { "generator", "fusion-generator" } })
  local total_g, stalled_g, rated_w, working_w = 0, 0, 0, 0
  local sample_g = nil
  for _, g in ipairs(gens) do
    if g.valid then
      total_g = total_g + 1
      local cap = 0
      pcall(function()
        local pr = g.prototype
        local wt = pr.get_max_energy_production and pr.get_max_energy_production(g.quality) or pr.max_energy_production
        if type(wt) == "number" and wt > 0 then cap = wt * 60 end
      end)
      rated_w = rated_w + cap
      if g.status == nil or ok_st[g.status] then
        working_w = working_w + cap
      else
        stalled_g = stalled_g + 1
        if not sample_g then sample_g = g end
      end
    end
  end
  if stalled_g > 0 and rated_w > 0 and ((working_w / rated_w) < 0.80 or max_rt_load >= 0.75) then
    power_warnings[#power_warnings + 1] = {
      reason = "capacity_drop",
      stalled_generators = stalled_g,
      total_generators = total_g,
      rated_capacity_kw = MCP.round(rated_w / 1000, 1),
      working_capacity_kw = MCP.round(working_w / 1000, 1),
      position = sample_g and MCP.P(sample_g.position) or nil,
      hint = string.format(
        "Power capacity dropped: only %.1f kW of %.1f kW rated generator capacity is online (%d/%d generators stalled) — restore boiler coal/water or connect pipes immediately!",
        working_w / 1000, rated_w / 1000, stalled_g, total_g
      ),
    }
  end
  -- Boiler fuel supply deficit check (catches net-negative coal/solid-fuel before boilers run dry and cause blackout!)
  local boilers = s.find_entities_filtered({ force = f, type = "boiler" })
  if #boilers > 0 then
    local bfuels = {}
    for _, b in ipairs(boilers) do
      if b.valid then
        pcall(function()
          if b.burner then
            local cb = b.burner.currently_burning
            if cb and cb.name and cb.name.name then bfuels[cb.name.name] = true end
            local finv = b.get_fuel_inventory()
            if finv and finv.valid then
              for _, it in pairs(finv.get_contents()) do
                if it and it.name then bfuels[it.name] = true end
              end
            end
          end
        end)
      end
    end
    if next(bfuels) == nil then bfuels["coal"] = true end
    local istats = f.get_item_production_statistics(s)
    local prec1m = defines.flow_precision_index.one_minute
    if istats then
      for fname, _ in pairs(bfuels) do
        local p1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "input" }) or 0
        local c1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "output" }) or 0
        if c1m >= 10 and p1m < c1m * 0.98 then
          power_warnings[#power_warnings + 1] = {
            reason = "fuel_supply_deficit",
            item = fname,
            prod_1m = MCP.round(p1m, 1),
            cons_1m = MCP.round(c1m, 1),
            deficit_1m = MCP.round(c1m - p1m, 1),
            boilers = #boilers,
            position = MCP.P(boilers[1].position),
            hint = string.format(
              "Boiler fuel '%s' is in net deficit (prod %.1f/m < cons %.1f/m across %d boiler(s)) — expand %s mining/feed before boilers run dry and trigger a blackout!",
              fname, p1m, c1m, #boilers, fname
            ),
          }
          break
        end
      end
    end
  end
end)

-- 5c. Overlapping / stacked own-force entity check (catches duplicate machines stacked on the exact same tile)
local overlapping_total = 0
local overlapping_samples = {}
pcall(function()
  local by_tile = {}
  for _, e in ipairs(ents) do
    if e.valid and e.unit_number and e.position then
      local key = string.format("%d:%d", math.floor(e.position.x * 2 + 0.5), math.floor(e.position.y * 2 + 0.5))
      local grp = by_tile[key]
      if not grp then
        by_tile[key] = { e }
      else
        grp[#grp + 1] = e
      end
    end
  end
  for _, grp in pairs(by_tile) do
    if #grp >= 2 then
      overlapping_total = overlapping_total + 1
      if #overlapping_samples < max_samples then
        local list = {}
        for _, oe in ipairs(grp) do
          local rec = nil
          pcall(function() local rr = oe.get_recipe() if rr then rec = rr.name end end)
          list[#list + 1] = { unit_number = oe.unit_number, name = oe.name, recipe = rec }
        end
        overlapping_samples[#overlapping_samples + 1] = {
          position = MCP.P(grp[1].position),
          count = #grp,
          entities = MCP.arr(list),
        }
      end
    end
  end
end)

-- 6. Dangling / misaligned inserters, jammed inserters & unpowered electric inserters
local dangling_total = 0
local dangling_missing_pickup = 0
local dangling_missing_drop = 0
local dangling_samples = {}
local jammed_total = 0
local jammed_samples = {}
local unpowered_ins_total = 0
local unpowered_ins_samples = {}
local fed_turret_ids = {}
pcall(function()
  local ins_flt = { force = f, type = "inserter" }
  if area then ins_flt.area = area end
  local inserters = s.find_entities_filtered(ins_flt)
  local st_no_power = defines.entity_status.no_power
  for i = 1, #inserters do
    local ins = inserters[i]
    if ins.status == st_no_power then
      unpowered_ins_total = unpowered_ins_total + 1
      if #unpowered_ins_samples < max_samples then
        unpowered_ins_samples[#unpowered_ins_samples + 1] = {
          unit_number = ins.unit_number,
          name = ins.name,
          position = MCP.P(ins.position),
          direction = MCP.dir(ins.direction),
          power_diagnosis = diagnose_no_power(ins),
        }
      end
      if args._stream_fx and #fx_stalled < 128 then
        local p = ins.position
        fx_stalled[#fx_stalled + 1] = { e = ins, status = "no_power", cn = "断电机械臂", x = p.x, y = p.y }
      end
    end
    local pt = ins.pickup_target
    local dt = ins.drop_target
    if dt and dt.valid and dt.type == "ammo-turret" and dt.unit_number then
      fed_turret_ids[dt.unit_number] = true
    end
    local has_both_targets = (pt ~= nil and pt.valid and dt ~= nil and dt.valid)
    local info = (not has_both_targets) and MCP.inspect_inserter_targets(s, f, ins) or nil
    if info and info.issue then
      dangling_total = dangling_total + 1
      if info.missing_pickup then dangling_missing_pickup = dangling_missing_pickup + 1 end
      if info.missing_drop then dangling_missing_drop = dangling_missing_drop + 1 end
      if #dangling_samples < max_samples then
        dangling_samples[#dangling_samples + 1] = {
          unit_number = ins.unit_number,
          name = ins.name,
          position = MCP.P(ins.position),
          direction = MCP.dir(ins.direction),
          issue = info.issue,
          pickup_position = info.pickup_position,
          drop_position = info.drop_position,
          pickup_target = info.pickup_target,
          drop_target = info.drop_target,
          nearby_unreached_pickup = info.nearby_unreached_pickup,
        }
      end
      if args._stream_fx and #fx_stalled < 128 then
        local p = ins.position
        fx_stalled[#fx_stalled + 1] = { e = ins, status = "dangling_inserter", cn = "悬空机械臂", x = p.x, y = p.y }
      end
    end
    local hs = ins.held_stack
    local jam = (hs and hs.valid_for_read) and MCP.inspect_inserter_jam(ins) or nil
    if jam then
      jammed_total = jammed_total + 1
      if #jammed_samples < max_samples then
        jammed_samples[#jammed_samples + 1] = {
          unit_number = ins.unit_number,
          name = ins.name,
          position = MCP.P(ins.position),
          reason = jam.reason,
          held_item = jam.held_item,
          held_count = jam.held_count,
          pickup_target = jam.pickup_target,
          pickup_target_unit_number = jam.pickup_target_unit_number,
          drop_target = jam.drop_target,
          drop_target_unit_number = jam.drop_target_unit_number,
          target_recipe = jam.target_recipe,
          expected_items = jam.expected_items,
          blocking_belt_items = jam.blocking_belt_items,
          hint = jam.hint,
        }
      end
      if args._stream_fx and #fx_stalled < 128 then
        local p = ins.position
        fx_stalled[#fx_stalled + 1] = { e = ins, status = "jammed_inserter", cn = "机械臂卡料", x = p.x, y = p.y }
      end
    end
  end
end)

-- 7. Empty & low-ammo turrets (own force proactive defense gap detection)
local low_ammo_threshold = math.max(1, math.min(200, math.floor(tonumber(args.low_ammo_threshold) or 10)))
local empty_turrets_total = 0
local empty_turrets_samples = {}
local low_ammo_total = 0
local low_ammo_unfed_total = 0
local low_ammo_all = {}
pcall(function()
  local t_flt = { force = f, type = "ammo-turret" }
  if area then t_flt.area = area end
  local turrets = s.find_entities_filtered(t_flt)
  for _, t in ipairs(turrets) do
    local ammo_cnt = 0
    pcall(function()
      local inv = t.get_inventory(defines.inventory.turret_ammo)
      if inv and inv.valid then
        for _, it in pairs(inv.get_contents()) do
          ammo_cnt = ammo_cnt + (it.count or 0)
        end
      end
    end)
    if ammo_cnt <= 0 then
      empty_turrets_total = empty_turrets_total + 1
      if #empty_turrets_samples < max_samples then
        empty_turrets_samples[#empty_turrets_samples + 1] = {
          unit_number = t.unit_number,
          name = t.name,
          position = MCP.P(t.position),
          ammo_count = 0,
        }
      end
      if args._stream_fx and #fx_stalled < 128 then
        local p = t.position
        fx_stalled[#fx_stalled + 1] = { e = t, status = "empty_turret", cn = "缺弹药", x = p.x, y = p.y }
      end
    elseif ammo_cnt < low_ammo_threshold then
      low_ammo_total = low_ammo_total + 1
      local has_feeder = (t.unit_number ~= nil and fed_turret_ids[t.unit_number] == true)
      if not has_feeder and area then
        -- Bounded area scan edge case: inserter might sit just outside `area` feeding a turret on the border
        pcall(function()
          local tp = t.position
          local near_ins = s.find_entities_filtered({
            force = f,
            type = "inserter",
            area = { { tp.x - 3.0, tp.y - 3.0 }, { tp.x + 3.0, tp.y + 3.0 } },
          })
          for _, ins in ipairs(near_ins) do
            if ins.valid and ins.drop_target == t then
              has_feeder = true
              break
            end
          end
        end)
      end
      if not has_feeder then low_ammo_unfed_total = low_ammo_unfed_total + 1 end
      low_ammo_all[#low_ammo_all + 1] = {
        e = t,
        unit_number = t.unit_number,
        name = t.name,
        position = MCP.P(t.position),
        ammo_count = ammo_cnt,
        has_feeder_inserter = has_feeder,
      }
      if args._stream_fx and #fx_stalled < 128 then
        local p = t.position
        fx_stalled[#fx_stalled + 1] = { e = t, status = "low_ammo_turret", cn = "低弹药", x = p.x, y = p.y }
      end
    end
  end
end)
table.sort(low_ammo_all, function(a, b)
  if a.has_feeder_inserter ~= b.has_feeder_inserter then
    return not a.has_feeder_inserter
  end
  if a.ammo_count ~= b.ammo_count then return a.ammo_count < b.ammo_count end
  return (a.unit_number or 0) < (b.unit_number or 0)
end)
local low_ammo_samples = {}
for i = 1, math.min(#low_ammo_all, max_samples) do
  local row = low_ammo_all[i]
  low_ammo_samples[i] = {
    unit_number = row.unit_number,
    name = row.name,
    position = row.position,
    ammo_count = row.ammo_count,
    has_feeder_inserter = row.has_feeder_inserter,
  }
end

-- 7b. Ammo supply gap & defense spare stock check (single chest pass, zero extra surface scans!)
local ammo_supply_gap = nil
local defense_spare_shortage = nil
if empty_turrets_total > 0 or low_ammo_unfed_total > 0 or remnants_total > 0 or damaged_total > 0 then
  pcall(function()
    local mag_names = { "uranium-rounds-magazine", "piercing-rounds-magazine", "firearm-magazine" }
    local spare_names = { "gun-turret", "stone-wall", "repair-pack" }
    local chests = s.find_entities_filtered({ force = f, type = { "container", "logistic-container" } })
    local buffered_total = 0
    local by_mag = {}
    local ammo_chests = {}
    local spare_counts = { ["gun-turret"] = 0, ["stone-wall"] = 0, ["repair-pack"] = 0 }
    local need_ammo_check = (empty_turrets_total > 0 or low_ammo_unfed_total > 0)
    local need_spare_check = (remnants_total > 0 or damaged_total > 0)
    for _, ch in ipairs(chests) do
      if ch.valid and is_charted_fast(ch.position.x, ch.position.y) then
        local inv = ch.get_inventory(defines.inventory.chest)
        if inv and inv.valid then
          if need_ammo_check then
            local c_sum = 0
            local c_items = {}
            for _, mname in ipairs(mag_names) do
              local cnt = inv.get_item_count(mname)
              if cnt > 0 then
                c_sum = c_sum + cnt
                c_items[mname] = cnt
                by_mag[mname] = (by_mag[mname] or 0) + cnt
              end
            end
            if c_sum >= 20 then
              buffered_total = buffered_total + c_sum
              ammo_chests[#ammo_chests + 1] = {
                unit_number = ch.unit_number,
                name = ch.name,
                position = MCP.P(ch.position),
                total_magazines = c_sum,
                magazines = c_items,
              }
            end
          end
          if need_spare_check then
            for _, sname in ipairs(spare_names) do
              spare_counts[sname] = spare_counts[sname] + inv.get_item_count(sname)
            end
          end
        end
      end
    end
    if need_ammo_check and buffered_total >= 20 then
      table.sort(ammo_chests, function(a, b) return a.total_magazines > b.total_magazines end)
      local top_chests = {}
      for i = 1, math.min(#ammo_chests, 5) do top_chests[i] = ammo_chests[i] end
      local c0 = top_chests[1]
      ammo_supply_gap = {
        empty_turrets = empty_turrets_total,
        low_ammo_unfed_turrets = low_ammo_unfed_total,
        buffered_magazines_total = buffered_total,
        buffered_by_item = by_mag,
        source_chests = MCP.arr(top_chests),
        hint = string.format(
          "%d magazine(s) are sitting idle in base chest(s) (e.g. %s at (%.1f, %.1f)) while %d turret(s) are empty and %d unfed turret(s) are low — fetch via ai_fetch_items + ai_maintenance_sweep or belt/bot-feed the perimeter!",
          buffered_total,
          tostring(c0.name),
          c0.position.x,
          c0.position.y,
          empty_turrets_total,
          low_ammo_unfed_total
        ),
      }
    end
    if need_spare_check then
      local missing_spares = {}
      if spare_counts["gun-turret"] < 4 then missing_spares[#missing_spares + 1] = "gun-turret" end
      if spare_counts["stone-wall"] < 20 then missing_spares[#missing_spares + 1] = "stone-wall" end
      if spare_counts["repair-pack"] < 10 then missing_spares[#missing_spares + 1] = "repair-pack" end
      if #missing_spares > 0 then
        defense_spare_shortage = {
          damaged_count = damaged_total,
          destroyed_remnants_count = remnants_total,
          chest_stock = spare_counts,
          missing_spares = MCP.arr(missing_spares),
          hint = string.format(
            "Defense attrition active (damaged=%d, remnants=%d) with low/zero mall chest reserves for [%s] (turrets=%d, walls=%d, repair-packs=%d) — craft or automate mall spares BEFORE walking to empty chests!",
            damaged_total,
            remnants_total,
            table.concat(missing_spares, ", "),
            spare_counts["gun-turret"],
            spare_counts["stone-wall"],
            spare_counts["repair-pack"]
          ),
        }
      end
    end
  end)
end

-- 8. Unpaired underground belts (orphan input dead-ends/leaks or orphan output dry belts)
local unpaired_ug_total = 0
local unpaired_ug_inputs = 0
local unpaired_ug_outputs = 0
local unpaired_ug_samples = {}
pcall(function()
  local ug_flt = { force = f, type = "underground-belt" }
  if area then ug_flt.area = area end
  local ugs = s.find_entities_filtered(ug_flt)
  local dir_vec = {
    [defines.direction.north] = { 0, -1 },
    [defines.direction.east] = { 1, 0 },
    [defines.direction.south] = { 0, 1 },
    [defines.direction.west] = { -1, 0 },
  }
  for _, ug in ipairs(ugs) do
    if ug.valid and is_charted_fast(ug.position.x, ug.position.y) then
      local nb = nil
      pcall(function() nb = ug.underground_belt_neighbour end)
      if not nb or not nb.valid then
        unpaired_ug_total = unpaired_ug_total + 1
        local btg = "input"
        pcall(function() btg = ug.belt_to_ground_type or "input" end)
        if btg == "output" then
          unpaired_ug_outputs = unpaired_ug_outputs + 1
        else
          unpaired_ug_inputs = unpaired_ug_inputs + 1
        end
        local tl = MCP.read_transport_lines(ug)
        local items = (tl and tl.total_items and next(tl.total_items)) and tl.total_items or nil
        local has_items = items ~= nil
        local max_dist = nil
        pcall(function() max_dist = ug.prototype.max_underground_distance end)
        local dname = MCP.dir(ug.direction)
        local exp_type = (btg == "input") and "output" or "input"
        local entry = {
          unit_number = ug.unit_number,
          name = ug.name,
          position = MCP.P(ug.position),
          direction = dname,
          belt_to_ground_type = btg,
          expected_pair_type = exp_type,
          max_underground_distance = max_dist,
          has_items = has_items,
          items = items,
        }
        local dv = dir_vec[ug.direction]
        if dv and max_dist then
          local sign = (btg == "input") and 1 or -1
          entry.expected_pair_corridor = {
            from = { x = MCP.round(ug.position.x + dv[1] * sign, 2), y = MCP.round(ug.position.y + dv[2] * sign, 2) },
            to = { x = MCP.round(ug.position.x + dv[1] * sign * max_dist, 2), y = MCP.round(ug.position.y + dv[2] * sign * max_dist, 2) },
          }
        end
        entry.hint = string.format(
          "Unpaired %s %s (%s) at (%.1f, %.1f)%s — place matching %s facing %s within %s tiles or mine this orphan piece.",
          ug.name, btg, tostring(dname), ug.position.x, ug.position.y,
          has_items and " with items backed up" or "",
          exp_type, tostring(dname), tostring(max_dist or 5)
        )
        -- Prioritize unpaired inputs carrying items so active leaks/dead-ends are never truncated out
        if has_items and btg == "input" then
          table.insert(unpaired_ug_samples, 1, entry)
          while #unpaired_ug_samples > max_samples do table.remove(unpaired_ug_samples) end
        elseif #unpaired_ug_samples < max_samples then
          unpaired_ug_samples[#unpaired_ug_samples + 1] = entry
        end
        if args._stream_fx and #fx_stalled < 128 then
          local p = ug.position
          fx_stalled[#fx_stalled + 1] = { e = ug, status = "unpaired_underground_belt", cn = "孤立地下带", x = p.x, y = p.y }
        end
      end
    end
  end
end)

local research_diag = nil
if (issues_by_status["missing_science_packs"] or 0) > 0 then
  research_diag = MCP.diagnose_research_packs(s, f)
end

-- 9. Active ore-patch remaining reserves & depletion TTL (warns BEFORE home ore runs dry!)
local active_ore_reserves = {}
local depleting_ore_patches = {}
pcall(function()
  local drill_clusters = {}
  for _, e in ipairs(ents) do
    if e.valid and e.type == "mining-drill" and e.status ~= defines.entity_status.no_minable_resources then
      local mt = nil
      pcall(function() mt = e.mining_target end)
      if mt and mt.valid and mt.type == "resource" then
        local is_inf = false
        pcall(function() is_inf = mt.prototype.infinite_resource == true end)
        if not is_inf then
          local oname = mt.name
          local p = e.position
          local placed = false
          for ci = 1, #drill_clusters do
            local cl = drill_clusters[ci]
            local nx0 = (p.x < cl.x0) and p.x or cl.x0
            local ny0 = (p.y < cl.y0) and p.y or cl.y0
            local nx1 = (p.x > cl.x1) and p.x or cl.x1
            local ny1 = (p.y > cl.y1) and p.y or cl.y1
            if cl.ore == oname
              and p.x >= cl.x0 - 24 and p.x <= cl.x1 + 24
              and p.y >= cl.y0 - 24 and p.y <= cl.y1 + 24
              and (nx1 - nx0) <= 96 and (ny1 - ny0) <= 96
            then
              cl.drills = cl.drills + 1
              cl.x0, cl.y0, cl.x1, cl.y1 = nx0, ny0, nx1, ny1
              placed = true
              break
            end
          end
          if not placed and #drill_clusters < 12 then
            drill_clusters[#drill_clusters + 1] = {
              ore = oname,
              drills = 1,
              x0 = p.x, y0 = p.y, x1 = p.x, y1 = p.y,
            }
          end
        end
      end
    end
  end
  if #drill_clusters > 0 then
    local istats = nil
    pcall(function() istats = f.get_item_production_statistics(s) end)
    local prec1m = defines.flow_precision_index.one_minute
    local by_ore = {}
    local seen_res = {}
    for ci = 1, #drill_clusters do
      local cl = drill_clusters[ci]
      local pad_area = { { cl.x0 - 10, cl.y0 - 10 }, { cl.x1 + 10, cl.y1 + 10 } }
      local rlist = s.find_entities_filtered({ area = pad_area, type = "resource", name = cl.ore })
      local rem, tiles = 0, 0
      for ri = 1, #rlist do
        local re = rlist[ri]
        if re.valid then
          local rp = re.position
          local rkey = cl.ore .. ":" .. math.floor(rp.x) .. "," .. math.floor(rp.y)
          if not seen_res[rkey] and is_charted_fast(rp.x, rp.y) then
            seen_res[rkey] = true
            rem = rem + (re.amount or 0)
            tiles = tiles + 1
          end
        end
      end
      local agg = by_ore[cl.ore]
      if not agg then
        agg = {
          ore = cl.ore,
          patches = 0,
          active_drills = 0,
          remaining_amount = 0,
          tiles = 0,
          sample_center = { x = MCP.round((cl.x0 + cl.x1) * 0.5, 1), y = MCP.round((cl.y0 + cl.y1) * 0.5, 1) },
        }
        by_ore[cl.ore] = agg
      end
      agg.patches = agg.patches + 1
      agg.active_drills = agg.active_drills + cl.drills
      agg.remaining_amount = agg.remaining_amount + rem
      agg.tiles = agg.tiles + tiles
    end
    for oname, agg in pairs(by_ore) do
      local p1m = 0
      if istats then
        pcall(function()
          p1m = istats.get_flow_count({ name = oname, precision_index = prec1m, count = true, category = "input" }) or 0
        end)
      end
      agg.prod_1m = MCP.round(p1m, 1)
      local est_min = (p1m >= 5) and MCP.round(agg.remaining_amount / p1m, 1) or nil
      agg.est_minutes_remaining = est_min
      local low_amt = (agg.remaining_amount < 250000)
      local low_ttl = (est_min ~= nil and p1m >= 30 and est_min < 60)
      if low_amt or low_ttl then
        agg.depleting_soon = true
        depleting_ore_patches[#depleting_ore_patches + 1] = {
          ore = oname,
          patches = agg.patches,
          active_drills = agg.active_drills,
          remaining_amount = agg.remaining_amount,
          prod_1m = agg.prod_1m,
          est_minutes_remaining = est_min,
          position = agg.sample_center,
          hint = string.format(
            "Active '%s' reserves low (~%d remaining%s) — scout distant expansion patches via find_resources(name='%s', radius=320) and plan a mining/rail outpost before home ore runs dry!",
            oname, agg.remaining_amount,
            est_min and string.format(", ~%.0f min at %.0f/m", est_min, p1m) or "",
            oname
          ),
        }
      end
      active_ore_reserves[#active_ore_reserves + 1] = agg
    end
    table.sort(active_ore_reserves, function(a, b) return a.remaining_amount < b.remaining_amount end)
    table.sort(depleting_ore_patches, function(a, b)
      local ta, tb = a.est_minutes_remaining or 1e9, b.est_minutes_remaining or 1e9
      if ta ~= tb then return ta < tb end
      return a.remaining_amount < b.remaining_amount
    end)
  end
end)

-- Universal supply-delivery deadlock cross-check:
-- If producers of ANY item X are output-backed-up (full_output / waiting_for_space_in_destination)
-- while consumers of X (assemblers or labs) are simultaneously starved for X, logistics between them is broken/jammed!
local delivery_deadlocks = {}
pcall(function()
  local missing_in_labs_set = {}
  if research_diag and type(research_diag.missing_in_labs) == "table" then
    for _, pname in ipairs(research_diag.missing_in_labs) do
      missing_in_labs_set[pname] = true
    end
  end
  if research_diag and type(research_diag.bottleneck_packs) == "table" then
    local half_labs = math.max(1, math.ceil((research_diag.lab_count or 1) * 0.5))
    for _, bp in ipairs(research_diag.bottleneck_packs) do
      if (bp.labs_missing or 0) >= half_labs and bp.name then
        missing_in_labs_set[bp.name] = true
      end
    end
  end
  for prod_item, binfo in pairs(backed_up_by_product) do
    local starved_n = starved_ing_counts[prod_item] or 0
    local lab_missing = missing_in_labs_set[prod_item] == true
    if starved_n > 0 or lab_missing then
      local blk = MCP.inspect_output_blockage(s, f, binfo.sample, prod_item, 64)
      delivery_deadlocks[#delivery_deadlocks + 1] = {
        item = prod_item,
        backed_up_producers = binfo.count,
        starved_consumers = starved_n,
        missing_in_labs = lab_missing or nil,
        producer_position = MCP.P(binfo.sample.position),
        producer_unit_number = binfo.sample.unit_number,
        output_blockage = blk,
        hint = string.format(
          "Delivery deadlock for '%s': %d producer(s) are full_output/backed-up while %s starved -> call trace_item_flow(item='%s') to locate the exact logistics break/gap (note: audit_belt_network only checks belt geometry/mixed-lanes).",
          prod_item,
          binfo.count,
          lab_missing and "labs are missing it" or (tostring(starved_n) .. " downstream machine(s) are"),
          prod_item
        ),
      }
      if #delivery_deadlocks >= 6 then break end
    end
  end
  table.sort(delivery_deadlocks, function(a, b)
    if (a.missing_in_labs and 1 or 0) ~= (b.missing_in_labs and 1 or 0) then
      return a.missing_in_labs == true
    end
    return (a.backed_up_producers + a.starved_consumers) > (b.backed_up_producers + b.starved_consumers)
  end)
end)

local status_summary = {}
for k, count in pairs(issues_by_status) do
  status_summary[#status_summary + 1] = {
    status = k,
    count = count,
    samples = MCP.arr(samples_by_status[k] or {}),
  }
end
table.sort(status_summary, function(a, b) return a.count > b.count end)

if args._stream_fx then
  local fx_col = { r = 1.0, g = 0.62, b = 0.12, a = 0.96 }
  -- Cluster nearby identical-status stalled machines so dense blocks (e.g. 8 unpowered drills
  -- or 3 adjacent furnaces) emit ONE clean "[AI] 断电 ×8" label instead of overlapping text!
  MCP.fx_clear_group("health_clusters")
  local STATUS_PRIORITY = {
    no_power = 100,
    boiler_no_fuel = 98,
    low_power = 95,
    empty_turret = 92,
    low_ammo_turret = 89,
    no_input_fluid = 90,
    unpaired_underground_belt = 89,
    fluid_ingredient_shortage = 88,
    dangling_inserter = 88,
    jammed_inserter = 88,
    missing_science_packs = 85,
    no_research_in_progress = 80,
    no_fuel = 75,
    no_ingredients = 70,
    item_ingredient_shortage = 68,
    no_minable_resources = 65,
    no_recipe = 60,
    waiting_for_space_in_destination = 20,
    full_output = 20,
  }
  local clusters = {}
  for i = 1, #fx_stalled do
    local it = fx_stalled[i]
    local placed = false
    for j = 1, #clusters do
      local cl = clusters[j]
      if cl.cn == it.cn
        and it.x >= (cl.min_x - 6.5) and it.x <= (cl.max_x + 6.5)
        and it.y >= (cl.min_y - 5.0) and it.y <= (cl.max_y + 5.0)
      then
        cl.members[#cl.members + 1] = it.e
        cl.sum_x = cl.sum_x + it.x
        cl.sum_y = cl.sum_y + it.y
        if it.x < cl.min_x then cl.min_x = it.x end
        if it.x > cl.max_x then cl.max_x = it.x end
        if it.y < cl.min_y then cl.min_y = it.y end
        if it.y > cl.max_y then cl.max_y = it.y end
        placed = true
        break
      end
    end
    if not placed then
      clusters[#clusters + 1] = {
        cn = it.cn,
        prio = STATUS_PRIORITY[it.status] or 50,
        members = { it.e },
        sum_x = it.x,
        sum_y = it.y,
        min_x = it.x,
        max_x = it.x,
        min_y = it.y,
        max_y = it.y,
      }
    end
  end
  table.sort(clusters, function(a, b)
    if a.prio ~= b.prio then return a.prio > b.prio end
    return #a.members > #b.members
  end)

  local avoid_pts = {}
  local reticle_budget = 28
  for i = 1, math.min(#clusters, 12) do
    local cl = clusters[i]
    local n = #cl.members
    if n == 1 then
      if reticle_budget > 0 then
        reticle_budget = reticle_budget - 1
        MCP.fx_entity(s, f, cl.members[1], "[AI] " .. cl.cn, fx_col, 360, avoid_pts, "health_clusters")
      end
    else
      local draw_n = math.min(n, 4, reticle_budget)
      for k = 1, draw_n do
        reticle_budget = reticle_budget - 1
        MCP.fx_entity(s, f, cl.members[k], "", fx_col, 360, nil, "health_clusters")
      end
      local cx = cl.sum_x / n
      local cy = cl.min_y - 1.55
      MCP.fx_point_label(s, f, "health_clusters", { cx, cy }, string.format("[AI] %s ×%d", cl.cn, n), fx_col, 360, avoid_pts)
    end
  end

  if area then
    local lt, rb = area.left_top or area[1], area.right_bottom or area[2]
    local bw = math.abs((rb.x or rb[1]) - (lt.x or lt[1]))
    local bh = math.abs((rb.y or rb[2]) - (lt.y or lt[2]))
    if bw <= 48 and bh <= 48 then
      MCP.fx_area(s, f, area, "[AI] 工厂健康体检", { r = 1.0, g = 0.7, b = 0.18, a = 0.92 }, 240)
    end
  end
  local stalled_total = total_machines - working
  local banner_txt
  local extra_tail = ""
  local worst_brownout_pct, worst_load_pct = nil, nil
  for _, pw in ipairs(power_warnings) do
    if pw.reason == "brownout" and pw.satisfaction_pct ~= nil then
      if worst_brownout_pct == nil or pw.satisfaction_pct < worst_brownout_pct then
        worst_brownout_pct = pw.satisfaction_pct
      end
    elseif pw.reason == "high_load" and pw.generator_load_pct ~= nil then
      if worst_load_pct == nil or pw.generator_load_pct > worst_load_pct then
        worst_load_pct = pw.generator_load_pct
      end
    end
  end
  if worst_brownout_pct ~= nil then
    extra_tail = extra_tail .. string.format(" / 欠压 %.0f%%", worst_brownout_pct)
  elseif worst_load_pct ~= nil then
    extra_tail = extra_tail .. string.format(" / 电力负载 %.0f%%", worst_load_pct)
  end
  if overlapping_total > 0 then
    extra_tail = extra_tail .. string.format(" / 重叠实体 %d", overlapping_total)
  end
  if no_fuel_boilers > 0 then
    extra_tail = extra_tail .. string.format(" / 锅炉缺煤 %d", no_fuel_boilers)
  end
  if unpowered_ins_total > 0 then
    extra_tail = extra_tail .. string.format(" / 断电臂 %d", unpowered_ins_total)
  end
  if unpowered_aux_total > 0 then
    extra_tail = extra_tail .. string.format(" / 断电设施 %d", unpowered_aux_total)
  end
  if dangling_total > 0 then
    extra_tail = extra_tail .. string.format(" / 悬空臂 %d", dangling_total)
  end
  if jammed_total > 0 then
    extra_tail = extra_tail .. string.format(" / 卡料臂 %d", jammed_total)
  end
  if unpaired_ug_total > 0 then
    extra_tail = extra_tail .. string.format(" / 孤立地下带 %d", unpaired_ug_total)
  end
  if #delivery_deadlocks > 0 then
    extra_tail = extra_tail .. string.format(" / 产销堵死 %d", #delivery_deadlocks)
  end
  if empty_turrets_total > 0 then
    extra_tail = extra_tail .. string.format(" / 缺弹炮塔 %d", empty_turrets_total)
  end
  if low_ammo_total > 0 then
    extra_tail = extra_tail .. string.format(" / 低弹炮塔 %d", low_ammo_total)
  end
  if damaged_total > 0 then
    extra_tail = extra_tail .. string.format(" / 受损 %d", damaged_total)
  end
  if remnants_total > 0 then
    extra_tail = extra_tail .. string.format(" / 残骸 %d", remnants_total)
  end
  if stalled_total > 0 and #status_summary > 0 then
    -- Guarantee high-priority actionable outages (power/fluid/science/depleted drills) are never buried in "其它 N"
    local top_rows = {}
    local max_buckets = 4
    local top_k = math.min(#status_summary, max_buckets)
    for i = 1, top_k do
      top_rows[#top_rows + 1] = status_summary[i]
    end
    if #status_summary > max_buckets then
      -- Replace up to 2 passive backpressure slots (full_output / waiting_for_space_in_destination)
      -- with higher-priority actionable outages (power/fluid/science/fuel/depleted drills) so they are never buried in "其它 N".
      local crits = {}
      for i = max_buckets + 1, #status_summary do
        local row = status_summary[i]
        local p = STATUS_PRIORITY[row.status] or 0
        if p >= 65 then
          crits[#crits + 1] = { row = row, prio = p }
        end
      end
      table.sort(crits, function(a, b)
        if a.prio ~= b.prio then return a.prio > b.prio end
        return a.row.count > b.row.count
      end)
      for ci = 1, math.min(#crits, 2) do
        local best = crits[ci]
        local rep_idx = nil
        local rep_prio = best.prio
        for i = 1, max_buckets do
          local p = STATUS_PRIORITY[top_rows[i].status] or 50
          if p < rep_prio and (ci == 1 or p <= 25) then
            rep_prio = p
            rep_idx = i
          end
        end
        if rep_idx then
          top_rows[rep_idx] = best.row
        end
      end
    end
    local shown_status = {}
    local parts = {}
    local shown_sum = 0
    for i = 1, #top_rows do
      local row = top_rows[i]
      shown_status[row.status] = true
      shown_sum = shown_sum + row.count
      parts[#parts + 1] = (STATUS_CN[row.status] or row.status) .. " " .. tostring(row.count)
    end
    local depleted_n = issues_by_status["no_minable_resources"] or 0
    if depleted_n > 0 and not shown_status["no_minable_resources"] then
      extra_tail = extra_tail .. string.format(" / 矿尽 %d", depleted_n)
    end
    local rest = stalled_total - shown_sum
    if rest > 0 then
      parts[#parts + 1] = "其它 " .. tostring(rest)
    end
    banner_txt = string.format("[AI] 体检：运行 %d / 停机 %d（%s）%s", working, stalled_total, table.concat(parts, " · "), extra_tail)
  else
    banner_txt = string.format("[AI] 体检：运行 %d / 停机 0%s", working, extra_tail)
  end
  MCP.fx_banner(f, banner_txt, { r = 1.0, g = 0.78, b = 0.22, a = 0.96 }, 150)
end

local starved_ingredients = {}
for item_name, cnt in pairs(starved_ing_counts) do
  local recs = {}
  if starved_ing_recipes[item_name] then
    for rn, _ in pairs(starved_ing_recipes[item_name]) do recs[#recs + 1] = rn end
    table.sort(recs)
  end
  starved_ingredients[#starved_ingredients + 1] = {
    item = item_name,
    machines = cnt,
    recipes = (#recs > 0) and MCP.arr(recs) or nil,
  }
end
table.sort(starved_ingredients, function(a, b)
  if a.machines ~= b.machines then return a.machines > b.machines end
  return a.item < b.item
end)
if #starved_ingredients > 12 then
  local trimmed = {}
  for i = 1, 12 do trimmed[i] = starved_ingredients[i] end
  starved_ingredients = trimmed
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

if overlapping_total > 0 then
  local sample = overlapping_samples[1]
  push_opt("P0", "overlapping_entities", overlapping_total, "Remove duplicate stacked entities sharing the same tile via ai_mine(unit_number=...) — stacked entities steal inserter targets!", sample and sample.position or nil)
end
if no_fuel_boilers > 0 then
  local sample = (samples_by_status["no_fuel"] and samples_by_status["no_fuel"][1]) or nil
  push_opt("P0", "boiler_no_fuel", no_fuel_boilers, "Restore coal feed or run ai_transfer(types=['boiler'], refuel={item:'coal', min_fuel:5, put_each:10}) immediately", sample and sample.position or nil)
end
if #power_warnings > 0 then
  local pw1 = power_warnings[1]
  push_opt("P0", "power_" .. tostring(pw1.reason or "warning"), #power_warnings, tostring(pw1.hint or "Fix power brownout / expand boilers & steam-engines immediately"), pw1.position or pw1.sample_pole)
end
if (issues_by_status["no_power"] or 0) > 0 then
  local sample = (samples_by_status["no_power"] and samples_by_status["no_power"][1]) or nil
  push_opt("P0", "no_power", issues_by_status["no_power"], "Place electric poles linking unpowered machines to the main power grid", sample and sample.position or nil)
end
if unpowered_ins_total > 0 then
  local sample = unpowered_ins_samples[1]
  push_opt("P0", "unpowered_inserters", unpowered_ins_total, (sample and sample.power_diagnosis and sample.power_diagnosis.hint) or "Place electric poles covering unpowered inserters (use plan_pole_route(only_unpowered=true))", sample and sample.position or nil)
end
if unpowered_aux_total > 0 then
  local sample = unpowered_aux_samples[1]
  push_opt("P0", "unpowered_auxiliary", unpowered_aux_total, (sample and sample.power_diagnosis and sample.power_diagnosis.hint) or "Place electric poles covering unpowered pumps/radars/roboports/laser-turrets (use plan_pole_route(only_unpowered=true))", sample and sample.position or nil)
end
if empty_turrets_total > 0 then
  local sample = empty_turrets_samples[1]
  local act = ammo_supply_gap
    and string.format("Restock magazines into empty turrets (fetch from ammo chest at (%.1f, %.1f) via ai_fetch_items + ai_maintenance_sweep)", ammo_supply_gap.source_chests[1].position.x, ammo_supply_gap.source_chests[1].position.y)
    or "Restock magazines into empty turrets via ai_transfer"
  push_opt("P0", "empty_turrets", empty_turrets_total, act, sample and sample.position or nil)
end
if low_ammo_total > 0 then
  local sample = low_ammo_samples[1]
  local prio = (low_ammo_unfed_total > 0 and sample and (sample.ammo_count or 99) <= 3) and "P0" or "P1"
  local act = ammo_supply_gap
    and string.format("Proactively restock %d low-ammo turret(s) (<%d mags, %d unfed) — %d idle mags buffered at (%.1f, %.1f); run ai_fetch_items + ai_maintenance_sweep(min_turret_ammo=%d) or belt-feed turrets", low_ammo_total, low_ammo_threshold, low_ammo_unfed_total, ammo_supply_gap.buffered_magazines_total, ammo_supply_gap.source_chests[1].position.x, ammo_supply_gap.source_chests[1].position.y, low_ammo_threshold)
    or string.format("Proactively restock %d low-ammo turret(s) (<%d mags, %d unfed) via ai_maintenance_sweep(min_turret_ammo=%d) or ai_transfer before biter attacks drain them", low_ammo_total, low_ammo_threshold, low_ammo_unfed_total, low_ammo_threshold)
  push_opt(prio, "low_ammo_turrets", low_ammo_total, act, sample and sample.position or nil)
end
if damaged_total > 0 then
  local sample = damaged[1]
  for _, d in ipairs(damaged) do
    if d.outside_roboport_coverage then
      sample = d
      break
    end
  end
  local act = (off_network_damaged_count > 0)
    and string.format(
      "%d damaged building(s) (%d OUTSIDE active construction-robot coverage — bots CANNOT repair them; do NOT leave them unaddressed!) -> carry repair-pack and run ai_maintenance_sweep(repair_health_ratio=0.99) or ai_walk_to + ai_repair at (%.1f, %.1f)!",
      damaged_total, off_network_damaged_count, sample and sample.position.x or 0, sample and sample.position.y or 0
    )
    or "Repair damaged buildings via ai_repair(radius=32)"
  push_opt("P0", "damaged_buildings", damaged_total, act, sample and sample.position or nil)
end
if remnants_total > 0 then
  local sample = remnants_samples[1]
  push_opt("P1", "destroyed_remnants", remnants_total, string.format("Rebuild destroyed factory structure (%s) at remnants site and reinforce nearby turrets", tostring(sample and sample.entity_guess or "entity")), sample and sample.position or nil)
end
if defense_spare_shortage then
  push_opt("P1", "defense_spare_shortage", #defense_spare_shortage.missing_spares, defense_spare_shortage.hint, nil)
end
-- 7c. Empty roboport network check (O(1) engine logistic_networks lookup):
-- Catch roboports built with 0 construction robots while ghosts/upgrades/deconstructions/repairs are waiting!
local empty_roboport_network = nil
if not area then
  pcall(function()
    local lnets = f.logistic_networks and f.logistic_networks[s.name] or nil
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
      local pending_bot_jobs = (backlog.ghosts or 0) + (backlog.to_be_upgraded or 0) + (backlog.to_be_deconstructed or 0) + damaged_total
      if total_rp > 0 and total_cbots == 0 and pending_bot_jobs >= 5 then
        local rp_pos = sample_rp and sample_rp.position or nil
        empty_roboport_network = {
          roboports = total_rp,
          construction_bots = total_cbots,
          logistic_bots = total_lbots,
          pending_ghosts = backlog.ghosts or 0,
          pending_upgrades = backlog.to_be_upgraded or 0,
          pending_deconstructs = backlog.to_be_deconstructed or 0,
          damaged_buildings = damaged_total,
          sample_roboport = sample_rp,
          hint = string.format(
            "Roboport network has %d roboport(s) but 0 construction_bots (logistic_bots=%d) while %d ghost(s)/%d upgrade(s)/%d damaged await bots — insert construction-robot(s) into a roboport (e.g. unit_number=%s) so bots auto-build & auto-repair!",
            total_rp, total_lbots, backlog.ghosts or 0, backlog.to_be_upgraded or 0, damaged_total,
            tostring(sample_rp and sample_rp.unit_number or "?")
          ),
        }
        local prio = ((backlog.ghosts or 0) >= 30) and "P0" or "P1"
        push_opt(prio, "empty_roboport_network", pending_bot_jobs, empty_roboport_network.hint, rp_pos)
      end
    end
  end)
end
if #delivery_deadlocks > 0 then
  local dd = delivery_deadlocks[1]
  push_opt("P0", "delivery_deadlock:" .. tostring(dd.item), dd.backed_up_producers, dd.hint, dd.producer_position)
end
local rocket_prog = nil
if not area then
  pcall(function() rocket_prog = MCP.rocket_progression(s, f) end)
  if rocket_prog and rocket_prog.action_nudge then
    push_opt("P1", "rocket_launch_milestone", 1, rocket_prog.action_nudge, nil, true)
  end
end
-- Direct 1-tick belt-network scan for same-lane mixed-belt contamination ("混带"),
-- catching legacy/bus/mall mixed belts even when adjacent assemblers are full_output or not in the first 4 starved samples!
local direct_mixed_scan = MCP.scan_mixed_belt_lanes(s, f, area, max_samples)
local direct_mixed_tiles = direct_mixed_scan and direct_mixed_scan.contaminated_tiles or 0
if direct_mixed_scan and direct_mixed_scan.clusters_count and direct_mixed_scan.clusters_count > 0 and type(direct_mixed_scan.clusters) == "table" then
  for _, cl in ipairs(direct_mixed_scan.clusters) do
    local key = tostring(cl.belt_unit_number or "") .. ":" .. tostring(cl.lane or "")
    if not seen_contam_belt[key] and #contaminated_belts < max_samples then
      seen_contam_belt[key] = true
      contaminated_belts[#contaminated_belts + 1] = {
        kind = cl.kind,
        belt_unit_number = cl.belt_unit_number,
        belt_name = cl.belt_name,
        belt_position = cl.belt_position,
        lane = cl.lane,
        mixed_lanes = MCP.arr({ cl.lane }),
        items = cl.items,
        item_counts = cl.item_counts,
        tile_count = cl.tile_count,
        suspected_sources = cl.suspected_sources,
        fix_hint = cl.fix_hint,
      }
      if args._stream_fx and #fx_stalled < 128 then
        fx_stalled[#fx_stalled + 1] = {
          pos = cl.belt_position,
          label = "混带污染",
          status = "contaminated_belt",
        }
      end
    end
  end
end

if #contaminated_belts > 0 then
  local cb = contaminated_belts[1]
  local action = cb.fix_hint
  if not action then
    local bad_items = {}
    if type(cb.unexpected_items) == "table" then
      for k, _ in pairs(cb.unexpected_items) do bad_items[#bad_items + 1] = k end
    end
    action = string.format(
      "MIXED-BELT WARNING: Stop upstream leak and flush wrong belt items in-place via ai_flush_belt(unit_number=%s, keep_items=[...]) (unexpected: %s) — NEVER mix items on one belt lane or mine belts!",
      tostring(cb.belt_unit_number or "?"),
      (#bad_items > 0) and table.concat(bad_items, ", ") or "foreign items"
    )
  end
  push_opt("P1", "contaminated_belts", #contaminated_belts, action, cb.belt_position)
end
if unpaired_ug_total > 0 then
  local ug = unpaired_ug_samples[1]
  push_opt("P1", "unpaired_underground_belts", unpaired_ug_total, (ug and ug.hint) or "Place matching underground-belt exit/entry or remove orphan underground-belt to prevent belt disconnects/leaks", ug and ug.position or nil)
end
if jammed_total > 0 then
  local js = jammed_samples[1]
  push_opt("P1", "jammed_inserters", jammed_total, "Clear jammed inserter hand via ai_transfer(unit_number=..., take_all=true) or ai_configure(filters=...)", js and js.position or nil)
end
if (issues_by_status["no_input_fluid"] or 0) > 0 or (issues_by_status["fluid_ingredient_shortage"] or 0) > 0 then
  local n_fl = (issues_by_status["no_input_fluid"] or 0) + (issues_by_status["fluid_ingredient_shortage"] or 0)
  local sample = (samples_by_status["no_input_fluid"] and samples_by_status["no_input_fluid"][1]) or (samples_by_status["fluid_ingredient_shortage"] and samples_by_status["fluid_ingredient_shortage"][1]) or nil
  local fl_action = "Inspect fluid_diagnosis and connect pipes or scale upstream oil-refinery/boiler/pump"
  for _, list in ipairs({ samples_by_status["no_input_fluid"] or {}, samples_by_status["fluid_ingredient_shortage"] or {} }) do
    for _, sm in ipairs(list) do
      if sm.fluid_diagnosis and sm.fluid_diagnosis.sub_cause == "blocked_by_misoriented_pipe" and sm.fluid_diagnosis.hint then
        sample = sm
        fl_action = sm.fluid_diagnosis.hint
        break
      end
    end
  end
  push_opt("P1", "fluid_shortage", n_fl, fl_action, sample and sample.position or nil)
end
if (issues_by_status["no_research_in_progress"] or 0) > 0 or (issues_by_status["missing_science_packs"] or 0) > 0 then
  local n_res = (issues_by_status["no_research_in_progress"] or 0) + (issues_by_status["missing_science_packs"] or 0)
  push_opt("P1", "stalled_labs", n_res, (research_diag and research_diag.hint) or "Queue a ready technology via ai_research or deliver missing science packs so labs never idle", nil)
end
local non_boiler_no_fuel = (issues_by_status["no_fuel"] or 0) - no_fuel_boilers
if non_boiler_no_fuel > 0 then
  local sample = (samples_by_status["no_fuel"] and samples_by_status["no_fuel"][#samples_by_status["no_fuel"]]) or nil
  push_opt("P1", "no_fuel", non_boiler_no_fuel, "Refuel or automate coal feed for fuel-starved burners via ai_transfer(refuel=...)", sample and sample.position or nil)
end
if (issues_by_status["item_ingredient_shortage"] or 0) > 0 or (issues_by_status["no_ingredients"] or 0) > 0 then
  local n_ing = (issues_by_status["item_ingredient_shortage"] or 0) + (issues_by_status["no_ingredients"] or 0)
  local sample = (samples_by_status["item_ingredient_shortage"] and samples_by_status["item_ingredient_shortage"][1]) or (samples_by_status["no_ingredients"] and samples_by_status["no_ingredients"][1]) or nil
  local ing_action = "Scale upstream smelting/supply for starved assemblers"
  if #starved_ingredients > 0 then
    local top_parts = {}
    for i = 1, math.min(#starved_ingredients, 4) do
      top_parts[#top_parts + 1] = string.format("%s (%d)", starved_ingredients[i].item, starved_ingredients[i].machines)
    end
    ing_action = "Scale upstream supply for top starved ingredients: " .. table.concat(top_parts, ", ")
  end
  push_opt("P2", "ingredient_shortage", n_ing, ing_action, sample and sample.position or nil)
end
if dangling_total > 0 then
  local ds = dangling_samples[1]
  push_opt("P2", "dangling_inserters", dangling_total, "Fix 1-tile alignment or remove unused dangling inserters", ds and ds.position or nil)
end
if (issues_by_status["no_minable_resources"] or 0) > 0 then
  local dep_n = issues_by_status["no_minable_resources"]
  local sample = (samples_by_status["no_minable_resources"] and samples_by_status["no_minable_resources"][1]) or nil
  local has_fuel_def = false
  for _, pw in ipairs(power_warnings) do
    if pw.reason == "fuel_supply_deficit" then has_fuel_def = true break end
  end
  local no_ing_n = (issues_by_status["no_ingredients"] or 0)
  local dep_prio = (has_fuel_def or no_ing_n >= 3 or dep_n >= 5) and "P1" or "P2"
  push_opt(
    dep_prio,
    "depleted_drills",
    dep_n,
    string.format(
      "%d mining drill(s) depleted%s -> recycle via ai_order_deconstruct(only_depleted_drills=true) or ai_mine and place fresh drills via find_build_site(mode='mining_drill') / plan_mining_outpost",
      dep_n,
      no_ing_n > 0 and string.format(" (while %d machine(s) have no_ingredients)", no_ing_n) or ""
    ),
    sample and sample.position or nil
  )
end
if #depleting_ore_patches > 0 then
  local dop = depleting_ore_patches[1]
  local dop_prio = ((dop.est_minutes_remaining and dop.est_minutes_remaining < 20) or (dop.remaining_amount < 80000)) and "P1" or "P2"
  push_opt(dop_prio, "depleting_ore:" .. tostring(dop.ore), #depleting_ore_patches, dop.hint, dop.position)
end
if (issues_by_status["no_recipe"] or 0) > 0 then
  local sample = (samples_by_status["no_recipe"] and samples_by_status["no_recipe"][1]) or nil
  push_opt("P2", "no_recipe", issues_by_status["no_recipe"], "Assign recipe in-place via ai_configure", sample and sample.position or nil)
end
if #opt_queue == 0 then
  push_opt("P2", "expand_throughput", 1, "All critical alarms clear — scale next science pack tier, smelting throughput, or mall reserves instead of idling", nil)
end

local top_opt = opt_queue[1]
local anti_idle = string.format(
  "DO NOT SLEEP/IDLE (%d/%d machines working): execute [%s] %s (%dx) now -> %s",
  working, total_machines, top_opt.priority, top_opt.category, top_opt.count, top_opt.action
)
pcall(function()
  if not area then
    local cache_tasks = {}
    for i = 1, math.min(#opt_queue, 3) do cache_tasks[i] = opt_queue[i] end
    storage.__factorio_mcp_pressure = {
      tick = game.tick,
      source = "factory_health_check",
      working = working,
      total = total_machines,
      tasks = cache_tasks,
    }
  end
end)

return {
  surface = s.name,
  force = f.name,
  anti_idle_directive = anti_idle,
  optimization_queue = MCP.arr(opt_queue),
  machines = {
    total = total_machines,
    working = working,
    stalled = total_machines - working,
    no_fuel_boilers = (no_fuel_boilers > 0) and no_fuel_boilers or nil,
    by_issue = MCP.arr(status_summary),
  },
  construction_backlog = backlog,
  damaged = {
    total = damaged_total,
    off_network_total = (off_network_damaged_count > 0) and off_network_damaged_count or nil,
    samples = MCP.arr(damaged),
  },
  destroyed_remnants = (remnants_total > 0) and {
    total = remnants_total,
    samples = MCP.arr(remnants_samples),
  } or nil,
  stalled_trains = MCP.arr(train_issues),
  power_warnings = MCP.arr(power_warnings),
  dangling_inserters = {
    total = dangling_total,
    missing_pickup = dangling_missing_pickup,
    missing_drop = dangling_missing_drop,
    samples = MCP.arr(dangling_samples),
  },
  jammed_inserters = {
    total = jammed_total,
    samples = MCP.arr(jammed_samples),
  },
  unpowered_inserters = (unpowered_ins_total > 0) and {
    total = unpowered_ins_total,
    samples = MCP.arr(unpowered_ins_samples),
  } or nil,
  unpowered_auxiliary = (unpowered_aux_total > 0) and {
    total = unpowered_aux_total,
    samples = MCP.arr(unpowered_aux_samples),
  } or nil,
  contaminated_belts = {
    total = #contaminated_belts,
    contaminated_tiles = (direct_mixed_tiles > 0) and direct_mixed_tiles or nil,
    samples = MCP.arr(contaminated_belts),
  },
  delivery_deadlocks = (#delivery_deadlocks > 0) and MCP.arr(delivery_deadlocks) or nil,
  unpaired_underground_belts = (unpaired_ug_total > 0) and {
    total = unpaired_ug_total,
    unpaired_inputs = unpaired_ug_inputs,
    unpaired_outputs = unpaired_ug_outputs,
    samples = MCP.arr(unpaired_ug_samples),
  } or nil,
  starved_ingredients = (#starved_ingredients > 0) and MCP.arr(starved_ingredients) or nil,
  empty_turrets = {
    total = empty_turrets_total,
    samples = MCP.arr(empty_turrets_samples),
  },
  low_ammo_turrets = (low_ammo_total > 0) and {
    total = low_ammo_total,
    unfed_total = low_ammo_unfed_total,
    threshold = low_ammo_threshold,
    samples = MCP.arr(low_ammo_samples),
  } or nil,
  ammo_supply_gap = ammo_supply_gap,
  defense_spare_shortage = defense_spare_shortage,
  empty_roboport_network = empty_roboport_network,
  overlapping_entities = (overlapping_total > 0) and {
    total = overlapping_total,
    samples = MCP.arr(overlapping_samples),
  } or nil,
  active_ore_reserves = (#active_ore_reserves > 0) and MCP.arr(active_ore_reserves) or nil,
  depleting_ore_patches = (#depleting_ore_patches > 0) and MCP.arr(depleting_ore_patches) or nil,
  research_diagnosis = research_diag,
  rocket_progression = rocket_prog,
}
