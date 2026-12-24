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
        nets[#nets + 1] = summarize_stats(st, parent_net, id, { name = p.name, position = MCP.P(p.position) }, false)
      end
    end
  end
end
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
return {
  surface = surface.name,
  force = force.name,
  window = args.precision or "one_minute",
  network_count = total_nets,
  active_network_count = active_nets,
  active_min_satisfaction = active_min_sat,
  active_max_load_pct = active_max_load_pct,
  high_load_networks = (#high_load_nets > 0) and MCP.arr(high_load_nets) or nil,
  unlinked_island_count = (unlinked_islands > 0) and unlinked_islands or nil,
  truncated = total_nets > #out or nil,
  networks = MCP.arr(out),
}
