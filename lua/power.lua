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
        entry.generator_load_pct = gload
        entry.last_tick = {
          consumption_satisfaction = MCP.round(fl.consumption_satisfaction, 3),
          production_satisfaction = MCP.round(fl.production_satisfaction, 3),
          generator_load_pct = gload,
          accumulator_energy_j = MCP.round(fl.accumulator_energy, 0),
          accumulator_capacity_j = MCP.round(fl.accumulator_capacity, 0),
        }
      end
    end)
  end
  return entry
end

local nets = {}
if surface.has_global_electric_network then
  local st = surface.global_electric_network_statistics
  local gnet
  pcall(function() gnet = surface.global_electric_network.parent_network end)
  nets[1] = summarize_stats(st, gnet, 0, nil, true)
else
  local poles = surface.find_entities_filtered({ type = "electric-pole", force = force })
  -- Factorio 2.1: LuaEntity.electric_network_id is 1-based while LuaElectricSubNetwork.id is 0-based!
  -- Keep the two ID namespaces strictly separate so consecutive network IDs never collide and drop a grid.
  local seen_sub = {}
  local seen_pole = {}
  for i = 1, #poles do
    local p = poles[i]
    local id = p.electric_network_id
    if id then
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
      else
        if seen_pole[id] then
          already_seen = true
        else
          seen_pole[id] = true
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
local stalled_boilers = {}
pcall(function()
  local ok_st = {
    [defines.entity_status.working] = true,
    [defines.entity_status.normal] = true,
  }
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
  for _, b in ipairs(boilers) do
    if b.valid then
      local st = b.status
      if st ~= nil and not ok_st[st] then
        stalled_boiler_count = stalled_boiler_count + 1
        if #stalled_boilers < 4 then
          stalled_boilers[#stalled_boilers + 1] = {
            name = b.name,
            unit_number = b.unit_number,
            position = MCP.P(b.position),
            status = MCP.status_name(b) or tostring(st),
          }
        end
      end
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
local active_min_sat = nil
local active_max_load_pct = nil
local high_load_nets = {}
for i = 1, total_nets do
  local n = nets[i]
  if n.is_unlinked_island then
    unlinked_islands = unlinked_islands + 1
  else
    active_nets = active_nets + 1
    if (n.consumption_watts or 0) > 0 then
      local sat = n.last_tick and n.last_tick.consumption_satisfaction
      if sat == nil then
        sat = math.min(1.0, (n.production_watts or 0) / n.consumption_watts)
      end
      if active_min_sat == nil or sat < active_min_sat then
        active_min_sat = MCP.round(sat, 3)
      end
      local gload = n.generator_load_pct
      if gload ~= nil then
        if active_max_load_pct == nil or gload > active_max_load_pct then
          active_max_load_pct = gload
        end
        if gload >= 85 then
          high_load_nets[#high_load_nets + 1] = {
            network_id = n.network_id,
            generator_load_pct = gload,
            consumption_satisfaction = MCP.round(sat, 3),
            sample_pole = n.sample_pole,
          }
        end
      end
    end
  end
end
local out = nets
if total_nets > net_limit then
  out = {}
  for i = 1, net_limit do out[i] = nets[i] end
end
local power_nudge = nil
if active_min_sat ~= nil and active_min_sat < 0.95 then
  power_nudge = string.format("CRITICAL BROWNOUT (satisfaction %.0f%%): Expand boilers/steam-engines/solar or restore boiler coal IMMEDIATELY — do not idle!", active_min_sat * 100)
elseif stalled_boiler_count > 0 then
  power_nudge = string.format("CRITICAL: %d boiler(s) stalled (power collapse risk) -> restore coal/water feed immediately via ai_transfer or belt fix!", stalled_boiler_count)
elseif #high_load_nets > 0 then
  power_nudge = string.format("POWER HEADROOM LOW (generator load %.0f%% >= 85%%): Expand power generation now before adding new factory load!", active_max_load_pct or 85)
elseif stalled_generator_count > 0 then
  power_nudge = string.format("POWER CAPACITY STALLED: %d generator(s) idle/starved -> inspect upstream boilers/pipes now instead of idling.", stalled_generator_count)
end
return {
  surface = surface.name,
  force = force.name,
  window = args.precision or "one_minute",
  network_count = total_nets,
  active_network_count = active_nets,
  active_min_satisfaction = active_min_sat,
  active_max_load_pct = active_max_load_pct,
  high_load_networks = (#high_load_nets > 0) and MCP.arr(high_load_nets) or nil,
  stalled_generator_count = (stalled_generator_count > 0) and stalled_generator_count or nil,
  stalled_boiler_count = (stalled_boiler_count > 0) and stalled_boiler_count or nil,
  stalled_boilers = (#stalled_boilers > 0) and MCP.arr(stalled_boilers) or nil,
  unlinked_island_count = (unlinked_islands > 0) and unlinked_islands or nil,
  action_nudge = power_nudge,
  truncated = total_nets > #out or nil,
  networks = MCP.arr(out),
}
