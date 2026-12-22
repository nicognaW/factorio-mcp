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
    producers = MCP.arr(prod),
    consumers = MCP.arr(cons),
    storage = (#stor > 0) and stor or nil,
  }
  if net_obj then
    pcall(function()
      local fl = net_obj.flow_last_tick
      if fl then
        entry.last_tick = {
          consumption_satisfaction = MCP.round(fl.consumption_satisfaction, 3),
          production_satisfaction = MCP.round(fl.production_satisfaction, 3),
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
  local seen_sub = {}
  for i = 1, #poles do
    local p = poles[i]
    local id = p.electric_network_id
    if id and not seen_sub[id] then
      seen_sub[id] = true
      local parent_net
      pcall(function()
        local sub = p.electric_network
        if sub and sub.parent_network then
          parent_net = sub.parent_network
          for _, s in pairs(parent_net.sub_networks or {}) do seen_sub[s.id] = true end
        end
      end)
      local st = (parent_net and parent_net.statistics) or p.electric_network_statistics
      nets[#nets + 1] = summarize_stats(st, parent_net, id, { name = p.name, position = MCP.P(p.position) }, false)
    end
  end
end
table.sort(nets, function(a, b) return a.consumption_watts > b.consumption_watts end)
local total_nets = #nets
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
  truncated = total_nets > #out or nil,
  networks = MCP.arr(out),
}
