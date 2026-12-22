-- find_entities: filtered entity search in an area (or whole surface)
local surface = MCP.surface(args)
local filter = {}
local area = MCP.area(args, nil)
if area then filter.area = area end
if args.name then filter.name = args.name end
if args.type then filter.type = args.type end
if args.force then filter.force = args.force end
if args.ghost_name then filter.ghost_name = args.ghost_name end
if args.exclude_resources ~= false and not args.type and not args.name then
  filter.type = { "resource", "tree", "simple-entity", "fish", "cliff", "character-corpse", "corpse", "item-entity", "decorative", "highlight-box", "smoke-with-trigger", "fire", "particle-source", "deconstructible-tile-proxy", "entity-ghost", "tile-ghost", "item-request-proxy", "sticker", "projectile", "stream", "beam", "flying-text", "speech-bubble", "explosion", "arrow", "artillery-flare", "rail-remnants", "simple-entity-with-owner", "simple-entity-with-force", "lightning", "asteroid", "asteroid-chunk", "plant", "segment", "segmented-unit", "temporary-container", "unit", "unit-spawner", "spider-unit", "turret" }
  filter.invert = true
  local present = {}
  for _, p in pairs(prototypes.entity) do present[p.type] = true end
  for i = #filter.type, 1, -1 do
    if not present[filter.type[i]] then table.remove(filter.type, i) end
  end
  if args.include_enemies then
    for i = #filter.type, 1, -1 do
      local t = filter.type[i]
      if t == "unit" or t == "unit-spawner" or t == "turret" or t == "spider-unit" or t == "segmented-unit" then table.remove(filter.type, i) end
    end
  end
end
local limit = args.limit or 200
local total = surface.count_entities_filtered(filter)
filter.limit = limit
local ents = surface.find_entities_filtered(filter)
local out = {}
local summary = {}
for _, e in pairs(ents) do
  local r = { name = e.name, type = e.type, position = MCP.P(e.position) }
  if e.unit_number then r.unit_number = e.unit_number end
  if e.supports_direction and e.direction ~= 0 then r.direction = MCP.dir(e.direction) end
  if e.force and e.force.name ~= "player" then r.force = e.force.name end
  if e.type == "entity-ghost" then r.ghost_name = e.ghost_name end
  if args.details then
    pcall(function() local rec = e.get_recipe and e.get_recipe() if rec then r.recipe = rec.name end end)
    r.status = MCP.status_name(e)
    pcall(function() if e.type == "resource" then r.amount = e.amount end end)
    pcall(function() if e.backer_name then r.backer_name = e.backer_name end end)
    pcall(function() if e.health and e.max_health and e.health < e.max_health then r.health = MCP.round(e.health, 1) end end)
  end
  out[#out + 1] = r
  summary[e.name] = (summary[e.name] or 0) + 1
end
return { surface = surface.name, total = total, returned = #out, truncated = total > #out, counts_in_returned = summary, entities = out }
