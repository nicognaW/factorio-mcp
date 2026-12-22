-- power: electric networks on a surface (production/consumption by entity over a time window)
local surface = MCP.surface(args)
local force = MCP.force(args)
local pidx = defines.flow_precision_index
local precision = pidx[args.precision or "one_minute"] or pidx.one_minute
local poles = surface.find_entities_filtered({ type = "electric-pole", force = force })
local seen = {}
local nets = {}
for _, p in pairs(poles) do
  local id = p.electric_network_id
  if id and not seen[id] then
    seen[id] = true
    local st = p.electric_network_statistics
    local prod, cons, stor = {}, {}, {}
    local ptot, ctot = 0, 0
    -- electric network stats: input = consumption, output = production, storage = accumulators.
    -- get_flow_count(count=false) returns energy per tick (J/tick) averaged over the window -> *60 = W
    for n, _ in pairs(st.output_counts) do
      local v = st.get_flow_count({ name = n, category = "output", precision_index = precision, count = false }) * 60
      prod[#prod + 1] = { name = n, watts = MCP.round(v, 0) }
      ptot = ptot + v
    end
    for n, _ in pairs(st.input_counts) do
      local v = st.get_flow_count({ name = n, category = "input", precision_index = precision, count = false }) * 60
      cons[#cons + 1] = { name = n, watts = MCP.round(v, 0) }
      ctot = ctot + v
    end
    pcall(function()
      for n, _ in pairs(st.storage_counts) do
        local v = st.get_flow_count({ name = n, category = "storage", precision_index = precision, count = false }) * 60
        stor[#stor + 1] = { name = n, watts = MCP.round(v, 0) }
      end
    end)
    table.sort(prod, function(a, b) return a.watts > b.watts end)
    table.sort(cons, function(a, b) return a.watts > b.watts end)
    nets[#nets + 1] = { network_id = id, sample_pole = { name = p.name, position = MCP.P(p.position) }, production_watts = MCP.round(ptot, 0), consumption_watts = MCP.round(ctot, 0), producers = prod, consumers = cons, storage = (#stor > 0) and stor or nil }
  end
end
table.sort(nets, function(a, b) return a.consumption_watts > b.consumption_watts end)
return { surface = surface.name, force = force.name, window = args.precision or "one_minute", network_count = #nets, networks = nets }
