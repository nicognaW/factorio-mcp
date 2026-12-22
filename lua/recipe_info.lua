-- recipe_info: full recipe details + which machines can craft it + which recipes make/use an item
local r = {}
if args.recipe then
  local p = prototypes.recipe[args.recipe]
  if not p then MCP.err("unknown recipe " .. args.recipe) end
  local function list(t)
    local o = {}
    for _, x in pairs(t or {}) do
      local e = { type = x.type, name = x.name, amount = x.amount }
      if x.amount_min then e.amount_min, e.amount_max = x.amount_min, x.amount_max end
      if type(x.independent_probability) == "number" and x.independent_probability < 1 then e.probability = x.independent_probability end
      if x.shared_probability then e.shared_probability = MCP.S(x.shared_probability) end
      if x.extra_count_fraction and x.extra_count_fraction > 0 then e.extra_count_fraction = x.extra_count_fraction end
      if x.ignored_by_productivity and x.ignored_by_productivity > 0 then e.ignored_by_productivity = x.ignored_by_productivity end
      if x.ignored_by_stats and x.ignored_by_stats > 0 then e.ignored_by_stats = x.ignored_by_stats end
      if x.temperature then e.temperature = x.temperature end
      if x.minimum_temperature then e.minimum_temperature = x.minimum_temperature end
      if x.maximum_temperature then e.maximum_temperature = x.maximum_temperature end
      o[#o + 1] = e
    end
    return MCP.arr(o)
  end
  local cats = MCP.recipe_categories(p)
  r.recipe = { name = p.name, categories = cats, energy_seconds = p.energy, ingredients = list(p.ingredients), products = list(p.products) }
  pcall(function() r.recipe.main_product = p.main_product and p.main_product.name end)
  pcall(function() r.recipe.allow_productivity = p.allowed_effects and p.allowed_effects.productivity end)
  local force = MCP.force(args)
  pcall(function() r.recipe.enabled = force.recipes[p.name].enabled end)
  local seen_m, machines = {}, {}
  for _, c in ipairs(cats) do
    for name, e in pairs(prototypes.get_entity_filtered({ { filter = "crafting-category", crafting_category = c } })) do
      if not seen_m[name] and (args.hidden or not e.hidden) then
        seen_m[name] = true
        local m = { name = name, type = e.type }
        pcall(function() m.crafting_speed = e.get_crafting_speed() end)
        machines[#machines + 1] = m
      end
    end
  end
  table.sort(machines, function(a, b) return a.name < b.name end)
  r.machines = MCP.arr(machines)
  local unlocked_by = {}
  for tname, t in pairs(prototypes.technology) do
    for _, eff in pairs(t.effects or {}) do
      if eff.type == "unlock-recipe" and eff.recipe == p.name then unlocked_by[#unlocked_by + 1] = tname end
    end
  end
  table.sort(unlocked_by)
  r.unlocked_by = MCP.arr(unlocked_by)
end
if args.item then
  local produced_by, used_by = {}, {}
  local lim = args.limit or 30
  for name, p in pairs(prototypes.recipe) do
    if not p.hidden or args.hidden then
      for _, x in pairs(p.products) do if x.name == args.item then produced_by[#produced_by + 1] = name break end end
      for _, x in pairs(p.ingredients) do if x.name == args.item then used_by[#used_by + 1] = name break end end
    end
  end
  table.sort(produced_by)
  table.sort(used_by)
  local function trim(t)
    local total = #t
    if total <= lim then return MCP.arr(t), total, nil end
    local o = {}
    for i = 1, lim do o[i] = t[i] end
    return o, total, true
  end
  local pb, pbc, pbt = trim(produced_by)
  local ub, ubc, ubt = trim(used_by)
  r.item = {
    name = args.item,
    produced_by = pb, produced_by_count = pbc, produced_by_truncated = pbt,
    used_by = ub, used_by_count = ubc, used_by_truncated = ubt,
  }
end
return r
