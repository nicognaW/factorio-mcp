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
      if x.probability and x.probability ~= 1 then e.probability = x.probability end
      if x.catalyst_amount and x.catalyst_amount > 0 then e.catalyst_amount = x.catalyst_amount end
      o[#o + 1] = e
    end
    return o
  end
  local cats = MCP.recipe_categories(p)
  r.recipe = { name = p.name, categories = cats, energy_seconds = p.energy, ingredients = list(p.ingredients), products = list(p.products) }
  pcall(function() r.recipe.main_product = p.main_product and p.main_product.name end)
  pcall(function() r.recipe.allow_productivity = p.allowed_effects and p.allowed_effects.productivity end)
  local force = MCP.force(args)
  pcall(function() r.recipe.enabled = force.recipes[p.name].enabled end)
  local machines = {}
  for name, e in pairs(prototypes.get_entity_filtered({ { filter = "crafting-machine" } })) do
    local ok = false
    for _, c in pairs(cats) do if e.crafting_categories and e.crafting_categories[c] then ok = true end end
    if ok and (args.hidden or not e.hidden) then
      local m = { name = name, type = e.type }
      pcall(function() m.crafting_speed = e.get_crafting_speed() end)
      machines[#machines + 1] = m
    end
  end
  table.sort(machines, function(a, b) return a.name < b.name end)
  r.machines = machines
  local unlocked_by = {}
  for tname, t in pairs(prototypes.technology) do
    for _, eff in pairs(t.effects or {}) do
      if eff.type == "unlock-recipe" and eff.recipe == p.name then unlocked_by[#unlocked_by + 1] = tname end
    end
  end
  r.unlocked_by = unlocked_by
end
if args.item then
  local produced_by, used_by = {}, {}
  local lim = args.limit or 30
  for name, p in pairs(prototypes.recipe) do
    if not p.hidden or args.hidden then
      for _, x in pairs(p.products) do if x.name == args.item and #produced_by < lim then produced_by[#produced_by + 1] = name break end end
      for _, x in pairs(p.ingredients) do if x.name == args.item and #used_by < lim then used_by[#used_by + 1] = name break end end
    end
  end
  table.sort(produced_by)
  table.sort(used_by)
  r.item = { name = args.item, produced_by = produced_by, used_by = used_by }
end
return r
