-- power: electric networks on a surface (incl. space platforms' global electric network)
-- Reports quality-aware average watts, accumulator storage (joules), and real-time satisfaction.
local surface = MCP.surface(args)
local force = MCP.force(args)
local pidx = defines.flow_precision_index
local precision = pidx[args.precision or "one_minute"] or pidx.one_minute
local ent_limit = args.entity_limit or 50
local net_limit = args.limit or 20

local function summarize_stats(st, net_obj, id, sample_pole, is_global)
  local prod, cons, stor = {}, {}, {}
  local ptot, ctot = 0, 0
  local function collect_watts(qcounts, category, dst)
    local tot = 0
    for q, tbl in pairs(qcounts or {}) do
      for n, _ in pairs(tbl) do
        local v = st.get_flow_count({ name = { name = n, quality = q }, category = category, precision_index = precision, count = false }) * 60
        tot = tot + v
        if v > 0 then
          local row = { name = n, watts = MCP.round(v, 0) }
          if q ~= "normal" then row.quality = q end
          dst[#dst + 1] = row
        end
      end
    end
    table.sort(dst, function(a, b) return a.watts > b.watts end)
    if #dst > ent_limit then
      local trimmed = {}
      for i = 1, ent_limit do trimmed[i] = dst[i] end
      return trimmed, tot
    end
    return dst, tot
  end
  -- electric network stats: output = production, input = consumption, storage = accumulators (Joules, NOT J/tick!)
  prod, ptot = collect_watts(st.output_quality_counts, "output", prod)
  cons, ctot = collect_watts(st.input_quality_counts, "input", cons)
  pcall(function()
    for q, tbl in pairs(st.storage_quality_counts or {}) do
      for n, _ in pairs(tbl) do
        local j = st.get_flow_count({ name = { name = n, quality = q }, category = "storage", precision_index = precision, count = false })
        if j > 0 then
          local row = { name = n, joules = MCP.round(j, 0) }
          if q ~= "normal" then row.quality = q end
          stor[#stor + 1] = row
        end
      end
    end
  end)
  table.sort(stor, function(a, b) return a.joules > b.joules end)

  local entry = {
    network_id = id,
    global_network = is_global or nil,
    sample_pole = sample_pole,
    production_watts = MCP.round(ptot, 0),
    consumption_watts = MCP.round(ctot, 0),
    is_unlinked_island = (not is_global and ptot == 0 and ctot == 0) or nil,
    producers = MCP.arr(prod),
    consumers = MCP.arr(cons),
    storage = (#stor > 0) and stor or nil,
  }
  if net_obj then
    pcall(function()
      local fl = net_obj.flow_last_tick
      if fl then
        local gload = (fl.production_satisfaction ~= nil) and MCP.round(fl.production_satisfaction * 100, 1) or nil
        local max_prod_w = (fl.maximum_production ~= nil) and MCP.round(fl.maximum_production * 60, 0) or nil
        local max_cons_w = (fl.maximum_consumption ~= nil) and MCP.round(fl.maximum_consumption * 60, 0) or nil
        local headroom_w = (max_prod_w ~= nil and max_prod_w > 0) and MCP.round(math.max(0, max_prod_w - ptot), 0) or nil
        local headroom_pct = (gload ~= nil) and MCP.round(math.max(0, 100 - gload), 1) or nil
        entry.generator_load_pct = gload
        entry.max_production_watts = max_prod_w
        entry.headroom_watts = headroom_w
        entry.headroom_pct = headroom_pct
        entry.last_tick = {
          consumption_satisfaction = MCP.round(fl.consumption_satisfaction, 3),
          production_satisfaction = MCP.round(fl.production_satisfaction, 3),
          generator_load_pct = gload,
          headroom_pct = headroom_pct,
          maximum_production_watts = max_prod_w,
          maximum_consumption_watts = max_cons_w,
          accumulator_energy_j = MCP.round(fl.accumulator_energy, 0),
          accumulator_capacity_j = MCP.round(fl.accumulator_capacity, 0),
        }
      end
    end)
  end
  if not is_global then
    local lt = entry.last_tick
    local zero_supply
    if lt ~= nil then
      local no_acc = ((lt.accumulator_energy_j or 0) == 0)
      local no_max = ((lt.maximum_production_watts or 0) == 0)
      local dead_gen = (ptot == 0 and (lt.consumption_satisfaction or 0) == 0)
      local decaying_dead_fragment = ((lt.consumption_satisfaction or 0) == 0 and (lt.production_satisfaction or 0) == 0 and ptot < 50000)
      zero_supply = no_acc and (no_max or dead_gen or decaying_dead_fragment)
    else
      zero_supply = (ptot == 0)
    end
    if zero_supply and ctot > 0 then
      entry.is_unpowered_fragment = true
    end
  end
  return entry
end

local nets = {}
local poles_by_nid = {}
local pole_counts_by_nid = {}
if surface.has_global_electric_network then
  local st = surface.global_electric_network_statistics
  local gnet
  pcall(function() gnet = surface.global_electric_network.parent_network end)
  nets[1] = summarize_stats(st, gnet, 0, nil, true)
else
  local poles = surface.find_entities_filtered({ type = "electric-pole", force = force })
  local fair_p = (args._fair_play == true)
  -- Factorio 2.1: LuaEntity.electric_network_id is 1-based while LuaElectricSubNetwork.id is 0-based!
  -- Keep the two ID namespaces strictly separate so consecutive network IDs never collide and drop a grid.
  local seen_sub = {}
  local seen_pole = {}
  for i = 1, #poles do
    local p = poles[i]
    local id = p.electric_network_id
    if id then
      pole_counts_by_nid[id] = (pole_counts_by_nid[id] or 0) + 1
      local plist = poles_by_nid[id]
      if not plist then plist = {}; poles_by_nid[id] = plist end
      if #plist < 250 and (not fair_p or MCP.can_see(surface, force, p)) then
        local mwd = 7.5
        pcall(function() mwd = p.prototype.get_max_wire_distance(p.quality) or 7.5 end)
        local pos = p.position
        plist[#plist + 1] = {
          name = p.name,
          unit_number = p.unit_number,
          x = pos.x,
          y = pos.y,
          mwd = mwd,
        }
      end
    end
    if id and not seen_pole[id] then
      seen_pole[id] = true
      local sub_id, parent_net
      pcall(function()
        local sub = p.electric_network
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
              for _, s in pairs(parent_net.sub_networks or {}) do
                if s.id ~= nil then seen_sub[s.id] = true end
              end
            end)
          end
        end
      end
      if not already_seen then
        local st = (parent_net and parent_net.statistics) or p.electric_network_statistics
        local row = summarize_stats(st, parent_net, id, { name = p.name, position = MCP.P(p.position) }, false)
        row._match_ids = { [id] = true }
        if sub_id ~= nil then row._match_ids[sub_id] = true end
        if parent_net then
          pcall(function()
            for _, s in pairs(parent_net.sub_networks or {}) do
              if s.id ~= nil then row._match_ids[s.id] = true end
            end
          end)
        end
        nets[#nets + 1] = row
      end
    end
  end
end

-- Attach per-network generator health (e.g. stalled steam-engines with no_input_fluid) and surface boiler health
local stalled_generator_count = 0
local stalled_boiler_count = 0
local no_fuel_boiler_count = 0
local low_fuel_boiler_count = 0
local boiler_total_count = 0
local boiler_working_count = 0
local boiler_fuel_items_total = 0
local min_boiler_fuel_items = nil
local stalled_boilers = {}
local low_fuel_boilers = {}
local fuel_supply_deficits = {}
pcall(function()
  local ok_st = {
    [defines.entity_status.working] = true,
    [defines.entity_status.normal] = true,
  }
  local boiler_ok_st = {
    [defines.entity_status.working] = true,
    [defines.entity_status.normal] = true,
  }
  for _, k in ipairs({ "full_output", "not_enough_space_in_output", "waiting_for_space_in_destination" }) do
    if defines.entity_status[k] ~= nil then boiler_ok_st[defines.entity_status[k]] = true end
  end
  local gen_by_net = {}
  local gens = surface.find_entities_filtered({ force = force, type = { "generator", "fusion-generator" } })
  for _, g in ipairs(gens) do
    if g.valid then
      local gnid = g.electric_network_id
      local target_net = nil
      if surface.has_global_electric_network then
        target_net = nets[1]
      elseif gnid ~= nil then
        for _, n in ipairs(nets) do
          if n._match_ids and n._match_ids[gnid] then target_net = n break end
        end
      end
      local st = g.status
      local is_ok = (st == nil or ok_st[st] == true)
      if not is_ok then stalled_generator_count = stalled_generator_count + 1 end
      local cap_w = 0
      pcall(function()
        local proto = g.prototype
        local w_tick = proto.get_max_energy_production and proto.get_max_energy_production(g.quality) or proto.max_energy_production
        if type(w_tick) == "number" and w_tick > 0 then cap_w = w_tick * 60 end
      end)
      if target_net then
        local bucket = gen_by_net[target_net]
        if not bucket then
          bucket = { total = 0, working = 0, stalled = 0, rated_w = 0, working_w = 0, stalled_by_status = {}, stalled_samples = {} }
          gen_by_net[target_net] = bucket
        end
        bucket.total = bucket.total + 1
        bucket.rated_w = bucket.rated_w + cap_w
        if is_ok then
          bucket.working = bucket.working + 1
          bucket.working_w = bucket.working_w + cap_w
        else
          bucket.stalled = bucket.stalled + 1
          local sname = MCP.status_name(g) or tostring(st)
          bucket.stalled_by_status[sname] = (bucket.stalled_by_status[sname] or 0) + 1
          if #bucket.stalled_samples < 4 then
            bucket.stalled_samples[#bucket.stalled_samples + 1] = {
              name = g.name,
              unit_number = g.unit_number,
              position = MCP.P(g.position),
              status = sname,
            }
          end
        end
      end
    end
  end
  for n, b in pairs(gen_by_net) do
    local ginfo = { total = b.total, working = b.working, stalled = b.stalled }
    if b.rated_w > 0 then
      ginfo.rated_capacity_watts = MCP.round(b.rated_w, 0)
      ginfo.working_capacity_watts = MCP.round(b.working_w, 0)
      if b.stalled > 0 then
        ginfo.stalled_capacity_watts = MCP.round(math.max(0, b.rated_w - b.working_w), 0)
      end
    end
    if b.stalled > 0 then
      ginfo.stalled_by_status = b.stalled_by_status
      ginfo.stalled_samples = MCP.arr(b.stalled_samples)
    end
    n.generators = ginfo
  end
  for _, n in ipairs(nets) do n._match_ids = nil end

  local boilers = surface.find_entities_filtered({ force = force, type = "boiler" })
  local boiler_total = #boilers
  boiler_total_count = boiler_total
  local boiler_fuel_items = {}
  for _, b in ipairs(boilers) do
    if b.valid then
      local b_fuel_cnt = 0
      local has_burner = false
      pcall(function()
        if b.burner then
          has_burner = true
          local cb = b.burner.currently_burning
          if cb and cb.name and cb.name.name then boiler_fuel_items[cb.name.name] = true end
          local finv = b.get_fuel_inventory()
          if finv and finv.valid then
            for _, it in pairs(finv.get_contents()) do
              if it and it.name then
                boiler_fuel_items[it.name] = true
                b_fuel_cnt = b_fuel_cnt + (it.count or 0)
              end
            end
          end
        end
      end)
      if has_burner then
        boiler_fuel_items_total = boiler_fuel_items_total + b_fuel_cnt
        if min_boiler_fuel_items == nil or b_fuel_cnt < min_boiler_fuel_items then
          min_boiler_fuel_items = b_fuel_cnt
        end
        if b_fuel_cnt < 5 then
          low_fuel_boiler_count = low_fuel_boiler_count + 1
          if #low_fuel_boilers < 4 then
            low_fuel_boilers[#low_fuel_boilers + 1] = {
              name = b.name,
              unit_number = b.unit_number,
              position = MCP.P(b.position),
              fuel_count = b_fuel_cnt,
              status = MCP.status_name(b) or tostring(b.status),
            }
          end
        end
      end
      local st = b.status
      if st == nil or boiler_ok_st[st] then
        boiler_working_count = boiler_working_count + 1
      else
        stalled_boiler_count = stalled_boiler_count + 1
        if st == defines.entity_status.no_fuel then
          no_fuel_boiler_count = no_fuel_boiler_count + 1
        end
        if #stalled_boilers < 4 then
          stalled_boilers[#stalled_boilers + 1] = {
            name = b.name,
            unit_number = b.unit_number,
            position = MCP.P(b.position),
            fuel_count = b_fuel_cnt,
            status = MCP.status_name(b) or tostring(st),
          }
        end
      end
    end
  end
  if boiler_total > 0 then
    if next(boiler_fuel_items) == nil then boiler_fuel_items["coal"] = true end
    local istats = force.get_item_production_statistics(surface)
    local prec1m = defines.flow_precision_index.one_minute
    if istats then
      for fname, _ in pairs(boiler_fuel_items) do
        local p1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "input" }) or 0
        local c1m = istats.get_flow_count({ name = fname, precision_index = prec1m, count = true, category = "output" }) or 0
        if c1m >= 10 and p1m < c1m * 0.98 then
          fuel_supply_deficits[#fuel_supply_deficits + 1] = {
            item = fname,
            prod_1m = MCP.round(p1m, 1),
            cons_1m = MCP.round(c1m, 1),
            deficit_1m = MCP.round(c1m - p1m, 1),
            boilers = boiler_total,
          }
        end
      end
      table.sort(fuel_supply_deficits, function(a, b) return a.deficit_1m > b.deficit_1m end)
    end
  end
end)
for _, n in ipairs(nets) do n._match_ids = nil end
table.sort(nets, function(a, b)
  if a.consumption_watts ~= b.consumption_watts then return a.consumption_watts > b.consumption_watts end
  if a.production_watts ~= b.production_watts then return a.production_watts > b.production_watts end
  return (a.network_id or 0) < (b.network_id or 0)
end)
local total_nets = #nets
local active_nets = 0
local unlinked_islands = 0
local unpowered_fragments = {}
local active_min_sat = nil
local primary_sat = nil
local primary_load_pct = nil
local primary_cons_w = nil
local fallback_unpowered_sat = nil
local active_max_load_pct = nil
local high_load_nets = {}
local primary_high_load = false
for i = 1, total_nets do
  local n = nets[i]
  if n.is_unlinked_island then
    unlinked_islands = unlinked_islands + 1
  elseif n.is_unpowered_fragment then
    unlinked_islands = unlinked_islands + 1
    if #unpowered_fragments < 8 then
      unpowered_fragments[#unpowered_fragments + 1] = {
        network_id = n.network_id,
        consumption_watts = n.consumption_watts,
        sample_pole = n.sample_pole,
      }
    end
    fallback_unpowered_sat = 0.0
  else
    active_nets = active_nets + 1
    local cw = n.consumption_watts or 0
    if cw > 0 then
      local sat = n.last_tick and n.last_tick.consumption_satisfaction
      if sat == nil then
        sat = math.min(1.0, (n.production_watts or 0) / cw)
      end
      local sat_r = MCP.round(sat, 3)
      local is_primary = (primary_sat == nil)
      if is_primary then
        primary_sat = sat_r
        primary_cons_w = cw
      end
      if active_min_sat == nil or sat_r < active_min_sat then
        active_min_sat = sat_r
      end
      local gload = n.generator_load_pct
      if gload ~= nil then
        if is_primary then
          primary_load_pct = gload
        end
        if active_max_load_pct == nil or gload > active_max_load_pct then
          active_max_load_pct = gload
        end
        if gload >= 85 then
          local is_secondary_tiny = (not is_primary) and (primary_cons_w ~= nil and primary_cons_w > 0 and cw < primary_cons_w * 0.10)
          if not is_secondary_tiny then
            primary_high_load = true
          end
          high_load_nets[#high_load_nets + 1] = {
            network_id = n.network_id,
            generator_load_pct = gload,
            consumption_watts = cw,
            consumption_satisfaction = sat_r,
            is_secondary_subnet = is_secondary_tiny or nil,
            sample_pole = n.sample_pole,
          }
        end
      end
    end
  end
end
if active_min_sat == nil and fallback_unpowered_sat ~= nil then
  active_min_sat = fallback_unpowered_sat
end
local out = nets
if total_nets > net_limit then
  out = {}
  for i = 1, net_limit do out[i] = nets[i] end
end

-- Always-on O(1)-extra-scan exact bridge finder: whenever disconnected unpowered grids exist alongside
-- powered grids, compute exact shortest pole pairs & copy-pasteable `ai_wire` / `ai_place` / `plan_pole_route`
-- commands so the agent NEVER wastes 50 inspect_entity calls hunting for ONE missing copper wire!
local disconnected_bridges = {}
if not surface.has_global_electric_network and total_nets >= 2 then
  pcall(function()
    local powered_pts = {}
    local unpowered_nets = {}
    for i = 1, total_nets do
      local n = nets[i]
      local nid = n.network_id
      local has_gen = (not n.is_unpowered_fragment)
        and ((n.production_watts or 0) > 0 or (n.max_production_watts or 0) > 0)
      local pts = nid and poles_by_nid[nid] or nil
      if has_gen and pts then
        for _, pt in ipairs(pts) do
          if #powered_pts < 600 then
            powered_pts[#powered_pts + 1] = {
              network_id = nid, name = pt.name, unit_number = pt.unit_number,
              x = pt.x, y = pt.y, mwd = pt.mwd,
            }
          end
        end
      elseif (n.is_unpowered_fragment or (n.is_unlinked_island and (pole_counts_by_nid[nid] or 0) >= 2)) and pts and #pts > 0 then
        unpowered_nets[#unpowered_nets + 1] = {
          network_id = nid,
          pole_count = pole_counts_by_nid[nid] or #pts,
          is_unpowered_fragment = n.is_unpowered_fragment == true,
          pts = pts,
        }
      end
    end
    if #powered_pts > 0 and #unpowered_nets > 0 then
      for _, un in ipairs(unpowered_nets) do
        local best_d2, best_p, best_u = 1e18, nil, nil
        for _, up in ipairs(un.pts) do
          for _, pp in ipairs(powered_pts) do
            local dx, dy = up.x - pp.x, up.y - pp.y
            local d2 = dx * dx + dy * dy
            if d2 < best_d2 then
              best_d2 = d2
              best_p, best_u = pp, up
            end
          end
        end
        if best_p and best_u then
          local dist = MCP.round(math.sqrt(best_d2), 2)
          local wire_reach = MCP.round(math.min(best_p.mwd or 7.5, best_u.mwd or 7.5), 2)
          local single_ok = (dist <= wire_reach)
          local mx = MCP.round((best_p.x + best_u.x) * 0.5, 1)
          local my = MCP.round((best_p.y + best_u.y) * 0.5, 1)
          local fix_cmd
          if single_ok and best_p.unit_number and best_u.unit_number then
            fix_cmd = string.format(
              "ai_wire(wire='copper', from_unit=%d, to_unit=%d)",
              best_p.unit_number, best_u.unit_number
            )
          elseif dist <= wire_reach * 1.95 then
            fix_cmd = string.format(
              "ai_place(name='medium-electric-pole', x=%.1f, y=%.1f)",
              mx, my
            )
          else
            fix_cmd = string.format(
              "plan_pole_route(from={x=%.1f, y=%.1f}, to={x=%.1f, y=%.1f})",
              best_p.x, best_p.y, best_u.x, best_u.y
            )
          end
          disconnected_bridges[#disconnected_bridges + 1] = {
            unpowered_network_id = un.network_id,
            unpowered_pole_count = un.pole_count,
            is_unpowered_fragment = un.is_unpowered_fragment,
            powered_pole = {
              network_id = best_p.network_id,
              name = best_p.name,
              unit_number = best_p.unit_number,
              position = MCP.P({ x = best_p.x, y = best_p.y }),
            },
            unpowered_pole = {
              network_id = un.network_id,
              name = best_u.name,
              unit_number = best_u.unit_number,
              position = MCP.P({ x = best_u.x, y = best_u.y }),
            },
            distance = dist,
            max_wire_distance = wire_reach,
            single_wire_reachable = single_ok,
            midpoint = { x = mx, y = my },
            exact_fix_cmd = fix_cmd,
          }
        end
      end
      table.sort(disconnected_bridges, function(a, b)
        if a.single_wire_reachable ~= b.single_wire_reachable then return a.single_wire_reachable end
        if a.unpowered_pole_count ~= b.unpowered_pole_count then return a.unpowered_pole_count > b.unpowered_pole_count end
        return a.distance < b.distance
      end)
      if #disconnected_bridges > 6 then
        local trimmed = {}
        for i = 1, 6 do trimmed[i] = disconnected_bridges[i] end
        disconnected_bridges = trimmed
      end
    end
  end)
end

-- Optional spatial power layout & bridge analysis (bounded by area/radius or include_layout=true)
local layout_area = MCP.area(args, nil)
local include_layout = (args.include_layout == true) or (layout_area ~= nil)
local spatial_layout = nil
if include_layout and not surface.has_global_electric_network then
  pcall(function()
    local pole_limit = math.max(8, math.min(200, math.floor(tonumber(args.pole_limit) or 64)))
    local pflt = { type = "electric-pole", force = force }
    if layout_area then pflt.area = layout_area end
    local lpoles = surface.find_entities_filtered(pflt)
    local by_nid = {}
    local net_ids = {}
    local fair = args._fair_play == true
    for i = 1, #lpoles do
      local p = lpoles[i]
      if p.valid and (not fair or MCP.can_see(surface, force, p)) then
        local nid = p.electric_network_id
        if nid then
          local grp = by_nid[nid]
          if not grp then
            grp = {
              network_id = nid,
              pole_total = 0,
              pole_counts = {},
              poles = {},
              _all_pts = {},
              x0 = nil, y0 = nil, x1 = nil, y1 = nil,
            }
            by_nid[nid] = grp
            net_ids[#net_ids + 1] = nid
          end
          local pos = p.position
          grp.pole_total = grp.pole_total + 1
          grp.pole_counts[p.name] = (grp.pole_counts[p.name] or 0) + 1
          if not grp.x0 or pos.x < grp.x0 then grp.x0 = pos.x end
          if not grp.y0 or pos.y < grp.y0 then grp.y0 = pos.y end
          if not grp.x1 or pos.x > grp.x1 then grp.x1 = pos.x end
          if not grp.y1 or pos.y > grp.y1 then grp.y1 = pos.y end
          local sr, mwd = nil, nil
          pcall(function() sr = p.prototype.get_supply_area_distance(p.quality) end)
          pcall(function() mwd = p.prototype.get_max_wire_distance(p.quality) end)
          if #grp._all_pts < 200 then
            grp._all_pts[#grp._all_pts + 1] = {
              name = p.name, unit_number = p.unit_number, x = pos.x, y = pos.y,
              mwd = mwd or 7.5,
            }
          end
          if #grp.poles < pole_limit then
            local cn = {}
            pcall(function()
              local con = p.get_wire_connector(defines.wire_connector_id.pole_copper, false)
              if con and con.connections then
                for _, c in pairs(con.connections) do
                  local ow = c.target and c.target.owner
                  if ow and ow.valid and ow.unit_number then cn[#cn + 1] = ow.unit_number end
                end
              end
            end)
            grp.poles[#grp.poles + 1] = {
              name = p.name,
              unit_number = p.unit_number,
              position = MCP.P(pos),
              supply_area_distance = sr and MCP.round(sr, 2) or nil,
              max_wire_distance = mwd and MCP.round(mwd, 2) or nil,
              copper_neighbours = (#cn > 0) and MCP.arr(cn) or nil,
            }
          end
        end
      end
    end

    -- Map active generation status onto spatial groups
    local active_by_nid = {}
    for _, n in ipairs(nets) do
      if n.network_id ~= nil then
        active_by_nid[n.network_id] = (not n.is_unlinked_island) and (not n.is_unpowered_fragment) and ((n.production_watts or 0) > 0 or (n.max_production_watts or 0) > 0)
      end
    end

    table.sort(net_ids, function(a, b)
      local ga, gb = by_nid[a], by_nid[b]
      if ga.pole_total ~= gb.pole_total then return ga.pole_total > gb.pole_total end
      return a < b
    end)

    -- Compute nearest pole bridge pairs between disconnected networks in the scanned region
    local bridges = {}
    local cap_nets = math.min(#net_ids, 12)
    for i = 1, cap_nets do
      for j = i + 1, cap_nets do
        local ga, gb = by_nid[net_ids[i]], by_nid[net_ids[j]]
        local best_d2, ba, bb = 1e18, nil, nil
        for _, pa in ipairs(ga._all_pts) do
          for _, pb in ipairs(gb._all_pts) do
            local dx, dy = pa.x - pb.x, pa.y - pb.y
            local d2 = dx * dx + dy * dy
            if d2 < best_d2 then
              best_d2 = d2
              ba, bb = pa, pb
            end
          end
        end
        if ba and bb then
          local dist = MCP.round(math.sqrt(best_d2), 2)
          local wire_reach = math.min(ba.mwd or 7.5, bb.mwd or 7.5)
          bridges[#bridges + 1] = {
            from_network_id = ga.network_id,
            to_network_id = gb.network_id,
            from_pole = { name = ba.name, unit_number = ba.unit_number, position = MCP.P({ x = ba.x, y = ba.y }) },
            to_pole = { name = bb.name, unit_number = bb.unit_number, position = MCP.P({ x = bb.x, y = bb.y }) },
            distance = dist,
            single_wire_reachable = (dist <= wire_reach),
            midpoint = { x = MCP.round((ba.x + bb.x) * 0.5, 1), y = MCP.round((ba.y + bb.y) * 0.5, 1) },
          }
        end
      end
    end
    table.sort(bridges, function(a, b) return a.distance < b.distance end)
    if #bridges > 12 then
      local t = {}
      for i = 1, 12 do t[i] = bridges[i] end
      bridges = t
    end

    -- Detect unpowered entities inside the bounded area (if area given)
    local unpowered_ents = {}
    local unpowered_total = 0
    if layout_area then
      local ulist = surface.find_entities_filtered({ area = layout_area, force = force })
      for i = 1, #ulist do
        local e = ulist[i]
        if e.valid and e.status == defines.entity_status.no_power then
          unpowered_total = unpowered_total + 1
          if #unpowered_ents < 24 then
            unpowered_ents[#unpowered_ents + 1] = {
              name = e.name,
              type = e.type,
              unit_number = e.unit_number,
              position = MCP.P(e.position),
              electric_network_id = e.electric_network_id,
            }
          end
        end
      end
    end

    local net_layouts = {}
    for i = 1, math.min(#net_ids, net_limit) do
      local g = by_nid[net_ids[i]]
      net_layouts[#net_layouts + 1] = {
        network_id = g.network_id,
        has_generation = active_by_nid[g.network_id] == true,
        pole_total = g.pole_total,
        pole_counts = g.pole_counts,
        bounding_box = g.x0 and {
          left_top = { x = MCP.round(g.x0, 1), y = MCP.round(g.y0, 1) },
          right_bottom = { x = MCP.round(g.x1, 1), y = MCP.round(g.y1, 1) },
        } or nil,
        poles_truncated = (g.pole_total > #g.poles) or nil,
        poles = MCP.arr(g.poles),
      }
    end

    spatial_layout = {
      area = layout_area and {
        left_top = { x = layout_area[1][1], y = layout_area[1][2] },
        right_bottom = { x = layout_area[2][1], y = layout_area[2][2] },
      } or nil,
      networks_in_area = #net_ids,
      network_layouts = MCP.arr(net_layouts),
      bridge_candidates = (#bridges > 0) and MCP.arr(bridges) or nil,
      unpowered_entities_total = (unpowered_total > 0) and unpowered_total or nil,
      unpowered_entities = (#unpowered_ents > 0) and MCP.arr(unpowered_ents) or nil,
    }
  end)
end
local power_nudge = nil
if active_min_sat ~= nil and active_min_sat < 0.95 then
  power_nudge = string.format("CRITICAL BROWNOUT (satisfaction %.0f%%): Expand boilers/steam-engines/solar or restore boiler coal IMMEDIATELY — do not idle!", active_min_sat * 100)
elseif stalled_boiler_count > 0 then
  power_nudge = string.format(
    "CRITICAL: %d/%d boiler(s) stalled (%d physically out of fuel, %d low <5 fuel; total stored boiler fuel=%d items — NOT statistical noise!) -> restore coal/water feed immediately via ai_transfer or belt fix!",
    stalled_boiler_count, boiler_total_count, no_fuel_boiler_count, low_fuel_boiler_count, boiler_fuel_items_total
  )
elseif #high_load_nets > 0 then
  if primary_high_load then
    local ftail = (#fuel_supply_deficits > 0) and string.format(" AND boiler fuel '%s' is in deficit (%.1f/m prod < %.1f/m cons; %d/%d boilers low <5 fuel, stored=%d)!", fuel_supply_deficits[1].item, fuel_supply_deficits[1].prod_1m, fuel_supply_deficits[1].cons_1m, low_fuel_boiler_count, boiler_total_count, boiler_fuel_items_total) or ""
    local show_load = primary_load_pct or active_max_load_pct or 85
    power_nudge = string.format("POWER HEADROOM LOW (generator load %.0f%% >= 85%%, headroom %.0f%%)%s Expand power generation now before adding new factory load!", show_load, math.max(0, 100 - show_load), ftail)
  else
    local sn = high_load_nets[1]
    local p_info = primary_load_pct and string.format(" (primary grid is healthy at %.0f%% load / %.0f%% headroom)", primary_load_pct, math.max(0, 100 - primary_load_pct)) or ""
    power_nudge = string.format("SECONDARY SUBNET HIGH LOAD: isolated network #%s is at %.0f%% load%s — bridge it into the main grid or expand its local generation.", tostring(sn.network_id), sn.generator_load_pct or 85, p_info)
  end
elseif #fuel_supply_deficits > 0 then
  local fd = fuel_supply_deficits[1]
  local phys = (low_fuel_boiler_count > 0)
    and string.format(" [PHYSICAL PROOF: %d/%d boilers already <5 fuel, min=%d, total stored=%d — NOT statistical noise!]", low_fuel_boiler_count, boiler_total_count, min_boiler_fuel_items or 0, boiler_fuel_items_total)
    or string.format(" [boilers=%d, total stored fuel=%d, min=%d]", boiler_total_count, boiler_fuel_items_total, min_boiler_fuel_items or 0)
  power_nudge = string.format("BOILER FUEL DEFICIT: '%s' prod %.1f/m < cons %.1f/m (deficit %.1f/m)%s -> expand fuel mining before boilers run dry and trigger a blackout!", fd.item, fd.prod_1m, fd.cons_1m, fd.deficit_1m, phys)
elseif low_fuel_boiler_count > 0 and boiler_total_count > 0 then
  power_nudge = string.format("BOILER FUEL LOW: %d/%d boiler(s) have <5 fuel items (min=%d, total stored=%d) -> inspect coal belt/inserters feeding boilers before capacity drops!", low_fuel_boiler_count, boiler_total_count, min_boiler_fuel_items or 0, boiler_fuel_items_total)
elseif stalled_generator_count > 0 then
  power_nudge = string.format("POWER CAPACITY STALLED: %d generator(s) idle/starved -> inspect upstream boilers/pipes now instead of idling.", stalled_generator_count)
elseif #disconnected_bridges > 0 then
  local b1 = disconnected_bridges[1]
  power_nudge = string.format(
    "DISCONNECTED POWER GRID (%d unpowered pole(s), gap %.1f tiles%s): fix in ONE call -> %s",
    b1.unpowered_pole_count or 1,
    b1.distance or 0,
    b1.single_wire_reachable and ", DIRECT COPPER WIRE REACHABLE!" or "",
    tostring(b1.exact_fix_cmd)
  )
elseif #unpowered_fragments > 0 then
  power_nudge = string.format("DISCONNECTED POWER FRAGMENT: %d isolated pole fragment(s) have 0 generators -> reconnect with plan_pole_route(only_unpowered=true).", #unpowered_fragments)
end
local boiler_health = (boiler_total_count > 0) and {
  total = boiler_total_count,
  working = boiler_working_count,
  stalled = stalled_boiler_count,
  no_fuel = no_fuel_boiler_count,
  low_fuel_lt5 = low_fuel_boiler_count,
  fuel_items_total = boiler_fuel_items_total,
  min_fuel_items = min_boiler_fuel_items,
  low_fuel_samples = (#low_fuel_boilers > 0) and MCP.arr(low_fuel_boilers) or nil,
} or nil
return {
  surface = surface.name,
  force = force.name,
  window = args.precision or "one_minute",
  network_count = total_nets,
  active_network_count = active_nets,
  primary_network_satisfaction = primary_sat,
  primary_network_load_pct = primary_load_pct,
  primary_network_headroom_pct = (primary_load_pct ~= nil) and MCP.round(math.max(0, 100 - primary_load_pct), 1) or nil,
  active_min_satisfaction = active_min_sat,
  min_satisfaction = active_min_sat,
  active_max_load_pct = active_max_load_pct,
  min_headroom_pct = (active_max_load_pct ~= nil) and MCP.round(math.max(0, 100 - active_max_load_pct), 1) or nil,
  high_load_networks = (#high_load_nets > 0) and MCP.arr(high_load_nets) or nil,
  fuel_supply_deficits = (#fuel_supply_deficits > 0) and MCP.arr(fuel_supply_deficits) or nil,
  stalled_generator_count = (stalled_generator_count > 0) and stalled_generator_count or nil,
  stalled_boiler_count = (stalled_boiler_count > 0) and stalled_boiler_count or nil,
  no_fuel_boiler_count = no_fuel_boiler_count,
  boiler_health = boiler_health,
  stalled_boilers = (#stalled_boilers > 0) and MCP.arr(stalled_boilers) or nil,
  unlinked_island_count = (unlinked_islands > 0) and unlinked_islands or nil,
  unpowered_fragments = (#unpowered_fragments > 0) and MCP.arr(unpowered_fragments) or nil,
  disconnected_bridges = (#disconnected_bridges > 0) and MCP.arr(disconnected_bridges) or nil,
  action_nudge = power_nudge,
  truncated = total_nets > #out or nil,
  networks = MCP.arr(out),
  spatial_layout = spatial_layout,
}
