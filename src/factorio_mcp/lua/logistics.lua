-- logistics: logistic networks (robots, storage contents) for a force
local force = MCP.force(args)
local r = {}
for sname, nets in pairs(force.logistic_networks) do
  if not args.surface or sname == args.surface then
    for _, net in pairs(nets) do
      local e = {
        surface = sname, network_id = net.network_id,
        robots = { total = net.all_logistic_robots, available = net.available_logistic_robots, construction_total = net.all_construction_robots, construction_available = net.available_construction_robots },
        roboports = #net.cells,
      }
      pcall(function()
        local c = {}
        local list = {}
        for _, it in pairs(net.get_contents()) do list[#list + 1] = it end
        table.sort(list, function(a, b) return a.count > b.count end)
        for i = 1, math.min(#list, args.limit or 50) do
          local it = list[i]
          c[#c + 1] = { name = it.name, quality = it.quality ~= "normal" and it.quality or nil, count = it.count }
        end
        e.contents = c
        e.distinct_items = #list
      end)
      pcall(function() if net.cells[1] then e.sample_position = MCP.P(net.cells[1].owner.position) end end)
      r[#r + 1] = e
    end
  end
end
return { force = force.name, networks = r }
