-- Order or cancel upgrades of entities in an explicit area.
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
if not area then MCP.err("area or position+radius required") end
local n = 0
if args.cancel then
  local flt = { area = area, force = f, to_be_upgraded = true }
  if args.from_name then flt.name = args.from_name end
  for _, e in pairs(s.find_entities_filtered(flt)) do
    if e.cancel_upgrade(f) then n = n + 1 end
  end
  return { surface = s.name, affected = n, cancelled = true }
end
if args.to_name and not prototypes.entity[args.to_name] then MCP.err("unknown target entity " .. args.to_name) end
local flt = { area = area, force = f }
if args.from_name then flt.name = args.from_name end
for _, e in pairs(s.find_entities_filtered(flt)) do
  local target = { name = args.to_name or e.name, quality = args.to_quality or (e.quality and e.quality.name) or "normal" }
  local ok, done = pcall(function() return e.order_upgrade({ force = f, target = target }) end)
  if ok and done then n = n + 1 end
end
return { surface = s.name, affected = n, target = { name = args.to_name, quality = args.to_quality } }
