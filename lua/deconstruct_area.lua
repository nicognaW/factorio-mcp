-- Order or cancel deconstruction in an explicit area.
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
if not area then MCP.err("area or position+radius required") end
local n, ghosts_removed = 0, 0
if args.name or args.type then
  for _, e in pairs(s.find_entities_filtered({ area = area, name = args.name, type = args.type })) do
    local is_ghost = (e.type == "entity-ghost" or e.type == "tile-ghost")
    if args.cancel then
      local was = e.to_be_deconstructed()
      e.cancel_deconstruction(f)
      if e.valid and was and not e.to_be_deconstructed() then n = n + 1 end
    else
      if e.order_deconstruction(f) then
        n = n + 1
        if is_ghost then ghosts_removed = ghosts_removed + 1 end
      end
    end
  end
else
  local before = s.count_entities_filtered({ area = area, to_be_deconstructed = true })
  local g_before = s.count_entities_filtered({ area = area, type = { "entity-ghost", "tile-ghost" }, force = f })
  if args.cancel then s.cancel_deconstruct_area({ area = area, force = f }) else s.deconstruct_area({ area = area, force = f }) end
  local after = s.count_entities_filtered({ area = area, to_be_deconstructed = true })
  local g_after = s.count_entities_filtered({ area = area, type = { "entity-ghost", "tile-ghost" }, force = f })
  ghosts_removed = math.max(0, g_before - g_after)
  n = math.abs(after - before) + ghosts_removed
end
return { surface = s.name, affected = n, ghosts_removed = (ghosts_removed > 0) and ghosts_removed or nil, cancelled = args.cancel or nil }
