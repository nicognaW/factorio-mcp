-- entity_counts: count entities grouped by name and type in an area or whole surface
local force = MCP.force(args)
local area = MCP.area(args, nil)
local counts, types = {}, {}
local total = 0
local surface_label

-- O(1) fast path using force.get_entity_count when counting the whole force (single surface or surface='all')
local nsurf = 0
for _ in pairs(game.surfaces) do nsurf = nsurf + 1 end
if not area and not args.name and not args.type and (args.surface == "all" or nsurf == 1) then
  surface_label = (args.surface == "all") and "all" or MCP.surface(args).name
  for name, p in pairs(prototypes.entity) do
    if name ~= "entity-ghost" then
      local c = force.get_entity_count(name)
      if c > 0 then
        counts[name] = c
        types[p.type] = (types[p.type] or 0) + c
        total = total + c
      end
    end
  end
  if force.get_entity_count("entity-ghost") > 0 then
    local surfaces = (args.surface == "all") and game.surfaces or { MCP.surface(args) }
    for _, s in pairs(surfaces) do
      local ghosts = s.find_entities_filtered({ force = force, type = "entity-ghost" })
      for i = 1, #ghosts do
        local g = ghosts[i]
        local k = "ghost:" .. g.ghost_name
        counts[k] = (counts[k] or 0) + 1
        types["entity-ghost"] = (types["entity-ghost"] or 0) + 1
        total = total + 1
      end
    end
  end
else
  local surfaces = (args.surface == "all") and game.surfaces or { MCP.surface(args) }
  surface_label = (args.surface == "all") and "all" or MCP.surface(args).name
  local filter = { force = force }
  if area then filter.area = area end
  if args.type then filter.type = args.type end
  if args.name then
    if type(args.name) == "string" and not prototypes.entity[args.name] then
      return {
        surface = surface_label,
        force = force.name,
        total = 0,
        by_name = MCP.arr({}),
        by_type = {},
        note = "not a placeable entity prototype: " .. args.name .. " (use production_stats or ai_status for items)",
      }
    end
    filter.name = args.name
  end
  for _, surface in pairs(surfaces) do
    local ents = surface.find_entities_filtered(filter)
    for i = 1, #ents do
      local e = ents[i]
      local et = e.type
      local n = (et == "entity-ghost") and ("ghost:" .. e.ghost_name) or e.name
      counts[n] = (counts[n] or 0) + 1
      types[et] = (types[et] or 0) + 1
      total = total + 1
    end
  end
end

local list = {}
for n, c in pairs(counts) do list[#list + 1] = { name = n, count = c } end
table.sort(list, function(a, b) return a.count > b.count end)
return { surface = surface_label, force = force.name, total = total, by_name = MCP.arr(list), by_type = types }
