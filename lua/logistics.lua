-- logistics: logistic networks (robots, storage contents) for a force
local force = MCP.force(args)
local target_surface = args.surface and MCP.surface(args).name or nil
local item_limit = args.limit or 50
local net_limit = args.network_limit or 25
local all_nets = {}
for sname, nets in pairs(force.logistic_networks) do
  if not target_surface or sname == target_surface then
    for _, net in pairs(nets) do
      local robots_total = (net.all_logistic_robots or 0) + (net.all_construction_robots or 0)
      local e = {
        surface = sname, network_id = net.network_id,
        robots = { total = net.all_logistic_robots, available = net.available_logistic_robots, construction_total = net.all_construction_robots, construction_available = net.available_construction_robots },
        roboports = #net.cells,
        _score = robots_total * 1000 + #net.cells,
      }
      pcall(function()
        local c = {}
        local list = {}
        for _, it in pairs(net.get_contents()) do list[#list + 1] = it end
        table.sort(list, function(a, b) return a.count > b.count end)
        for i = 1, math.min(#list, item_limit) do
          local it = list[i]
          c[#c + 1] = { name = it.name, quality = it.quality ~= "normal" and it.quality or nil, count = it.count }
        end
        e.contents = MCP.arr(c)
        e.distinct_items = #list
      end)
      pcall(function() if net.cells[1] then e.sample_position = MCP.P(net.cells[1].owner.position) end end)
      all_nets[#all_nets + 1] = e
    end
  end
end
table.sort(all_nets, function(a, b) return a._score > b._score end)
local out = {}
for i = 1, math.min(#all_nets, net_limit) do
  all_nets[i]._score = nil
  out[i] = all_nets[i]
end
return {
  force = force.name,
  network_count = #all_nets,
  truncated = #all_nets > #out or nil,
  networks = MCP.arr(out),
}
