-- recipe_info: full recipe details + compatible machines + item usage (supports single & batch)
local force = MCP.force(args)
local lim = args.limit or 30

local function format_list(t)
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

local _cat_machines_cache = {}
local function machines_for_cat(c)
  if _cat_machines_cache[c] then return _cat_machines_cache[c] end
  local out = {}
  for name, e in pairs(prototypes.get_entity_filtered({ { filter = "crafting-category", crafting_category = c } })) do
    if args.hidden or not e.hidden then
      local m = { name = name, type = e.type }
      pcall(function() m.crafting_speed = e.get_crafting_speed() end)
      out[#out + 1] = m
    end
  end
  _cat_machines_cache[c] = out
  return out
end

local _unlock_index = nil
local function get_unlock_index()
  if _unlock_index then return _unlock_index end
  _unlock_index = {}
  for tname, t in pairs(prototypes.technology) do
    for _, eff in pairs(t.effects or {}) do
      if eff.type == "unlock-recipe" and eff.recipe then
        local arr = _unlock_index[eff.recipe]
        if not arr then arr = {}; _unlock_index[eff.recipe] = arr end
        arr[#arr + 1] = tname
      end
    end
  end
  for _, arr in pairs(_unlock_index) do table.sort(arr) end
  return _unlock_index
end

local _belt_rates_cache = nil
local function get_belt_rates_per_min()
  if _belt_rates_cache then return _belt_rates_cache end
  local out = {}
  for _, bname in ipairs({ "transport-belt", "fast-transport-belt", "express-transport-belt", "turbo-transport-belt" }) do
    local bp = prototypes.entity and prototypes.entity[bname]
    if bp and bp.belt_speed and bp.belt_speed > 0 then
      -- Factorio 2.x: belt_speed is tiles/tick; 8 items/tile across 2 lanes * 60 ticks/sec = 480 * belt_speed items/s
      local per_sec = bp.belt_speed * 480.0
      out[#out + 1] = {
        belt = bname,
        full_per_min = MCP.round(per_sec * 60.0, 1),
        half_lane_per_min = MCP.round(per_sec * 30.0, 1),
      }
    end
  end
  _belt_rates_cache = out
  return out
end

local function compute_machine_rates(p, speed)
  if not p or not p.energy or p.energy <= 0 or not speed or speed <= 0 then return nil end
  local cycles_per_min = (speed / p.energy) * 60.0
  local in_rates = {}
  local out_rates = {}
  local max_item_flow = 0
  for _, x in pairs(p.ingredients or {}) do
    if x and x.name then
      local amt = tonumber(x.amount) or 0
      if amt > 0 then
        local r = MCP.round(amt * cycles_per_min, 2)
        in_rates[x.name] = r
        if x.type ~= "fluid" and r > max_item_flow then max_item_flow = r end
      end
    end
  end
  for _, x in pairs(p.products or {}) do
    if x and x.name then
      local amt = tonumber(x.amount)
      if not amt and x.amount_min and x.amount_max then amt = (x.amount_min + x.amount_max) * 0.5 end
      amt = (amt or 0) * (tonumber(x.probability) or 1.0)
      if amt > 0 then
        local r = MCP.round(amt * cycles_per_min, 2)
        out_rates[x.name] = r
        if x.type ~= "fluid" and r > max_item_flow then max_item_flow = r end
      end
    end
  end
  local belt_limits = nil
  if max_item_flow > 0 then
    belt_limits = {}
    for _, br in ipairs(get_belt_rates_per_min()) do
      belt_limits[br.belt] = {
        full_belt_max_machines = MCP.round(br.full_per_min / max_item_flow, 1),
        half_lane_max_machines = MCP.round(br.half_lane_per_min / max_item_flow, 1),
      }
    end
  end
  return {
    input_per_min = next(in_rates) and in_rates or nil,
    output_per_min = next(out_rates) and out_rates or nil,
    belt_limits = belt_limits,
  }
end

local REMOVED_2X_RECIPES = {
  ["filter-inserter"] = "Removed in Factorio 2.0/2.1: ALL inserters now have native filters! Use 'fast-inserter' (or 'inserter') and set filters via ai_configure(filters=[...]).",
  ["stack-filter-inserter"] = "Removed in Factorio 2.0/2.1: use 'bulk-inserter' with ai_configure(filters=[...]).",
  ["rocket-control-unit"] = "Removed in Factorio 2.0/2.1: 'rocket-part' now uses processing-unit + low-density-structure + rocket-fuel directly.",
}

local function inspect_recipe(rname)
  local p = prototypes.recipe[rname]
  if not p then
    local hint = REMOVED_2X_RECIPES[tostring(rname)]
    if hint then
      return nil, "unknown recipe '" .. tostring(rname) .. "' — " .. hint
    end
    return nil, "unknown recipe " .. tostring(rname)
  end
  local cats = MCP.recipe_categories(p)
  local rec = { name = p.name, categories = cats, energy_seconds = p.energy, ingredients = format_list(p.ingredients), products = format_list(p.products) }
  pcall(function() rec.main_product = p.main_product and p.main_product.name end)
  pcall(function() rec.allow_productivity = p.allowed_effects and p.allowed_effects.productivity end)
  pcall(function() rec.enabled = force.recipes[p.name].enabled end)
  local seen_m, machines = {}, {}
  for _, c in ipairs(cats) do
    for _, m in ipairs(machines_for_cat(c)) do
      if not seen_m[m.name] then
        seen_m[m.name] = true
        local mcopy = { name = m.name, type = m.type, crafting_speed = m.crafting_speed }
        pcall(function()
          local rates = compute_machine_rates(p, m.crafting_speed)
          if rates then
            mcopy.input_per_min = rates.input_per_min
            mcopy.output_per_min = rates.output_per_min
            mcopy.belt_limits = rates.belt_limits
          end
        end)
        machines[#machines + 1] = mcopy
      end
    end
  end
  table.sort(machines, function(a, b) return a.name < b.name end)
  local uidx = get_unlock_index()
  return {
    recipe = rec,
    machines = MCP.arr(machines),
    unlocked_by = MCP.arr(uidx[p.name] or {}),
  }
end

local function inspect_item(iname)
  local produced_by, used_by = {}, {}
  for name, p in pairs(prototypes.recipe) do
    if not p.hidden or args.hidden then
      for _, x in pairs(p.products) do if x.name == iname then produced_by[#produced_by + 1] = name break end end
      for _, x in pairs(p.ingredients) do if x.name == iname then used_by[#used_by + 1] = name break end end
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
  return {
    name = iname,
    produced_by = pb, produced_by_count = pbc, produced_by_truncated = pbt,
    used_by = ub, used_by_count = ubc, used_by_truncated = ubt,
  }
end

local r = {}
if args.recipe then
  local res, err_msg = inspect_recipe(args.recipe)
  if not res then MCP.err(err_msg) end
  r.recipe = res.recipe
  r.machines = res.machines
  r.unlocked_by = res.unlocked_by
end
if type(args.recipes) == "table" and #args.recipes > 0 then
  local batch = {}
  local missing = {}
  for i = 1, math.min(#args.recipes, 32) do
    local rname = args.recipes[i]
    local res = inspect_recipe(rname)
    if res then batch[rname] = res else missing[#missing + 1] = rname end
  end
  r.recipes = batch
  if #missing > 0 then r.unknown_recipes = MCP.arr(missing) end
end
if args.item then
  r.item = inspect_item(args.item)
end
if type(args.items) == "table" and #args.items > 0 then
  local ibatch = {}
  for i = 1, math.min(#args.items, 32) do
    local iname = args.items[i]
    ibatch[iname] = inspect_item(iname)
  end
  r.items = ibatch
end
if type(args.lookup) == "string" and args.lookup ~= "" then
  local res = inspect_recipe(args.lookup)
  if res then
    r.recipe = res.recipe
    r.machines = res.machines
    r.unlocked_by = res.unlocked_by
  end
  local ires = inspect_item(args.lookup)
  if not res or (ires.produced_by_count or 0) > 0 or (ires.used_by_count or 0) > 0 then
    r.item = ires
  end
  if not res and (ires.produced_by_count or 0) == 0 and (ires.used_by_count or 0) == 0 then
    MCP.err("unknown recipe or item: " .. tostring(args.lookup))
  end
end
if type(args.lookups) == "table" and #args.lookups > 0 then
  local rbatch, ibatch, missing = {}, {}, {}
  for i = 1, math.min(#args.lookups, 32) do
    local nm = args.lookups[i]
    local res = inspect_recipe(nm)
    if res then
      rbatch[nm] = res
    else
      local ires = inspect_item(nm)
      if (ires.produced_by_count or 0) > 0 or (ires.used_by_count or 0) > 0 then
        ibatch[nm] = ires
      else
        missing[#missing + 1] = nm
      end
    end
  end
  if next(rbatch) then r.recipes = rbatch end
  if next(ibatch) then r.items = ibatch end
  if #missing > 0 then r.unknown = MCP.arr(missing) end
end
return r
