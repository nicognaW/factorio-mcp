-- prototypes: search game prototypes (items, fluids, recipes, entities, technologies, tiles, qualities)
local kind = args.kind or "item"
local src = ({ item = prototypes.item, fluid = prototypes.fluid, recipe = prototypes.recipe, entity = prototypes.entity, technology = prototypes.technology, tile = prototypes.tile, quality = prototypes.quality, module_category = prototypes.module_category, recipe_category = prototypes.recipe_category, space_location = prototypes.space_location })[kind]
if not src then MCP.err("unknown kind " .. tostring(kind)) end
local q = args.query and string.lower(args.query) or nil
local limit = args.limit or 100
local force = (kind == "recipe" and args.details) and MCP.force(args) or nil

local function prods(list)
  local r = {}
  for _, p in pairs(list or {}) do
    local e = { type = p.type, name = p.name }
    if p.amount then e.amount = p.amount end
    if p.amount_min then e.amount_min, e.amount_max = p.amount_min, p.amount_max end
    if type(p.independent_probability) == "number" and p.independent_probability < 1 then e.probability = p.independent_probability end
    if p.shared_probability then e.shared_probability = MCP.S(p.shared_probability) end
    if p.extra_count_fraction and p.extra_count_fraction > 0 then e.extra_count_fraction = p.extra_count_fraction end
    if p.ignored_by_productivity and p.ignored_by_productivity > 0 then e.ignored_by_productivity = p.ignored_by_productivity end
    if p.ignored_by_stats and p.ignored_by_stats > 0 then e.ignored_by_stats = p.ignored_by_stats end
    if p.temperature then e.temperature = p.temperature end
    if p.minimum_temperature then e.minimum_temperature = p.minimum_temperature end
    if p.maximum_temperature then e.maximum_temperature = p.maximum_temperature end
    r[#r + 1] = e
  end
  return MCP.arr(r)
end

local skip_entity_types = { corpse = true, explosion = true, ["rail-remnants"] = true, ["particle-source"] = true, ["smoke-with-trigger"] = true }
local matched_names = {}
for name, p in pairs(src) do
  local ok = true
  if q and not string.find(string.lower(name), q, 1, true) then ok = false end
  if ok and args.type then
    local ok_t, pt = pcall(function() return p.type end)
    if not ok_t or pt ~= args.type then ok = false end
  end
  if ok and kind == "entity" and not args.type and skip_entity_types[p.type] then ok = false end
  if ok and args.hidden ~= true and p.hidden then ok = false end
  if ok then matched_names[#matched_names + 1] = name end
end
table.sort(matched_names)

local out = {}
local count = math.min(#matched_names, limit)
for i = 1, count do
  local name = matched_names[i]
  local p = src[name]
  local e = { name = name }
  pcall(function() e.type = p.type end)
  if args.details then
    if kind == "recipe" then
      e.categories = MCP.recipe_categories(p)
      e.energy = p.energy
      e.ingredients = prods(p.ingredients)
      e.products = prods(p.products)
      pcall(function() e.main_product = p.main_product and p.main_product.name end)
      pcall(function() e.enabled_for_force = force.recipes[name].enabled end)
    elseif kind == "entity" then
      e.size = { p.tile_width, p.tile_height }
      pcall(function() e.crafting_speed = p.get_crafting_speed() end)
      pcall(function() if p.crafting_categories then local c = {} for k, _ in pairs(p.crafting_categories) do c[#c + 1] = k end e.crafting_categories = c end end)
      pcall(function() e.mining_speed = p.mining_speed end)
      pcall(function() if p.items_to_place_this then local it = {} for _, itm in pairs(p.items_to_place_this) do it[#it + 1] = itm.name end e.items_to_place_this = it end end)
      pcall(function() e.max_energy_usage = p.get_max_energy_usage() * 60 end)
      pcall(function() e.module_slots = p.module_inventory_size end)
    elseif kind == "item" then
      e.stack_size = p.stack_size
      pcall(function() e.place_result = p.place_result and p.place_result.name end)
      pcall(function() e.fuel_value = p.fuel_value > 0 and p.fuel_value or nil end)
      pcall(function() if p.module_effects then e.module_effects = p.module_effects end end)
    elseif kind == "technology" then
      pcall(function() e.unit_count = p.research_unit_count end)
      pcall(function() local pre = {} for k, _ in pairs(p.prerequisites) do pre[#pre + 1] = k end e.prerequisites = MCP.arr(pre) end)
    end
  end
  out[i] = e
end
return { kind = kind, matched = #matched_names, returned = #out, truncated = #matched_names > #out, results = MCP.arr(out) }
