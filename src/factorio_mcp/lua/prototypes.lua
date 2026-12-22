-- prototypes: search game prototypes (items, fluids, recipes, entities, technologies, tiles, qualities)
local kind = args.kind or "item"
local src = ({ item = prototypes.item, fluid = prototypes.fluid, recipe = prototypes.recipe, entity = prototypes.entity, technology = prototypes.technology, tile = prototypes.tile, quality = prototypes.quality, module_category = prototypes.module_category, recipe_category = prototypes.recipe_category, space_location = prototypes.space_location })[kind]
if not src then MCP.err("unknown kind " .. tostring(kind)) end
local q = args.query and string.lower(args.query) or nil
local limit = args.limit or 100
local out, n = {}, 0
local function prods(list)
  local r = {}
  for _, p in pairs(list or {}) do
    local e = { type = p.type, name = p.name }
    if p.amount then e.amount = p.amount end
    if p.amount_min then e.amount_min, e.amount_max = p.amount_min, p.amount_max end
    if p.probability and p.probability ~= 1 then e.probability = p.probability end
    r[#r + 1] = e
  end
  return r
end
for name, p in pairs(src) do
  local ok = true
  if q and not string.find(string.lower(name), q, 1, true) then ok = false end
  if ok and args.type and p.type ~= args.type then ok = false end
  if ok and kind == "entity" and not args.type and (p.type == "corpse" or p.type == "explosion" or p.type == "rail-remnants" or p.type == "particle-source" or p.type == "smoke-with-trigger") then ok = false end
  if ok and args.hidden ~= true then pcall(function() if p.hidden then ok = false end end) end
  if ok then
    n = n + 1
    if n <= limit then
      local e = { name = name }
      pcall(function() e.type = p.type end)
      if args.details then
        if kind == "recipe" then
          e.categories = MCP.recipe_categories(p)
          e.energy = p.energy
          e.ingredients = prods(p.ingredients)
          e.products = prods(p.products)
          pcall(function() e.main_product = p.main_product and p.main_product.name end)
          pcall(function() e.enabled_for_force = game.forces.player.recipes[name].enabled end)
        elseif kind == "entity" then
          e.size = { p.tile_width, p.tile_height }
          pcall(function() e.crafting_speed = p.get_crafting_speed() end)
          pcall(function() if p.crafting_categories then local c = {} for k, _ in pairs(p.crafting_categories) do c[#c + 1] = k end e.crafting_categories = c end end)
          pcall(function() e.mining_speed = p.mining_speed end)
          pcall(function() if p.items_to_place_this then local it = {} for _, i in pairs(p.items_to_place_this) do it[#it + 1] = i.name end e.items_to_place_this = it end end)
          pcall(function() e.max_energy_usage = p.get_max_energy_usage() * 60 end)
          pcall(function() e.module_slots = p.module_inventory_size end)
        elseif kind == "item" then
          e.stack_size = p.stack_size
          pcall(function() e.place_result = p.place_result and p.place_result.name end)
          pcall(function() e.fuel_value = p.fuel_value > 0 and p.fuel_value or nil end)
          pcall(function() if p.module_effects then e.module_effects = p.module_effects end end)
        elseif kind == "technology" then
          pcall(function() e.unit_count = p.research_unit_count end)
          pcall(function() local pre = {} for k, _ in pairs(p.prerequisites) do pre[#pre + 1] = k end e.prerequisites = pre end)
        end
      end
      out[#out + 1] = e
    end
  end
end
table.sort(out, function(a, b) return a.name < b.name end)
return { kind = kind, matched = n, returned = #out, truncated = n > #out, results = out }
