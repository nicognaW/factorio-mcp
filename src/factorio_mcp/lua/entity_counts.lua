-- entity_counts: count entities grouped by name (and optionally type) in an area / whole surface
local surface = MCP.surface(args)
local filter = { force = args.force or MCP.force(args).name }
local area = MCP.area(args, nil)
if area then filter.area = area end
if args.type then filter.type = args.type end
if args.name then filter.name = args.name end
local counts, types = {}, {}
local total = 0
for _, e in pairs(surface.find_entities_filtered(filter)) do
  local n = e.name
  if e.type == "entity-ghost" then n = "ghost:" .. e.ghost_name end
  counts[n] = (counts[n] or 0) + 1
  types[e.type] = (types[e.type] or 0) + 1
  total = total + 1
end
local list = {}
for n, c in pairs(counts) do list[#list + 1] = { name = n, count = c } end
table.sort(list, function(a, b) return a.count > b.count end)
return { surface = surface.name, force = filter.force, total = total, by_name = list, by_type = types }
