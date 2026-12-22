--#include _helmod
-- helmod_edit: create / modify Helmod models. args.action selects the operation.
local action = args.action
local TIME = { second = 1, minute = 60, hour = 3600, [1] = 1, [60] = 60, [3600] = 3600 }

local function find_child(block, child_id)
  local c = block.children and block.children[child_id]
  if not c then MCP.err("no child " .. tostring(child_id) .. " in block " .. tostring(block.id)) end
  return c
end

-- locate a recipe child anywhere in the model when block_id is not given
local function find_recipe(model, block_id, recipe_id)
  if block_id then
    local b = HM.block(model, block_id)
    local c = find_child(b, recipe_id)
    if c.class ~= "Recipe" then MCP.err(tostring(recipe_id) .. " is a " .. tostring(c.class) .. ", not a Recipe") end
    return b, c
  end
  local function walk(b)
    local c = b.children and b.children[recipe_id]
    if c then
      if c.class ~= "Recipe" then MCP.err(tostring(recipe_id) .. " is a " .. tostring(c.class) .. ", not a Recipe") end
      return b, c
    end
    for _, ch in pairs(b.children or {}) do
      if ch.class == "Block" then local bb, rr = walk(ch) if rr then return bb, rr end end
    end
  end
  local b, r = walk(model.block_root)
  if not r then MCP.err("recipe id " .. tostring(recipe_id) .. " not found in model " .. model.id) end
  return b, r
end

local function build_module_prio(modules)
  local prio = {}
  for _, md in pairs(modules) do
    if not prototypes.item[md.name] then MCP.err("unknown module " .. tostring(md.name)) end
    local cnt = md.count or md.amount or md.value or 1
    -- Helmod 2.4.3 appendModuleModel reads .amount (not just .value) for 2nd+ module!
    prio[#prio + 1] = { name = md.name, quality = md.quality or "normal", amount = cnt, value = cnt }
  end
  return prio
end

local function apply_factory(recipe, a)
  local has_factory_change = (a.factory ~= nil) or (a.factory_quality ~= nil) or (a.fuel_quality ~= nil)
  if has_factory_change then
    local fname = a.factory or (recipe.factory and recipe.factory.name)
    if not fname then MCP.err("recipe " .. tostring(recipe.name) .. " does not support a factory") end
    if not prototypes.entity[fname] then MCP.err("unknown machine " .. fname) end
    local prev = recipe.factory
    local fq = a.factory_quality or (prev and prev.quality) or "normal"
    local fuel = a.fuel
    if fuel == nil and prev then fuel = prev.fuel end
    local fuel_q = a.fuel_quality or (prev and prev.fuel_quality)
    Model.setFactory(recipe, fname, fq, fuel, fuel_q)
    -- Model.setFactory clears factory.modules when slots shrink -> re-apply priority if caller didn't pass new modules
    if a.modules == nil and recipe.factory and recipe.factory.module_priority then
      pcall(ModelBuilder.applyFactoryModulePriority, recipe)
    end
  elseif a.fuel ~= nil then
    if not recipe.factory then MCP.err("recipe " .. tostring(recipe.name) .. " has no factory") end
    ModelBuilder.updateFuelFactory(recipe, a.fuel)
  end
  if a.modules ~= nil then
    if not recipe.factory then MCP.err("recipe " .. tostring(recipe.name) .. " has no factory") end
    local prio = build_module_prio(a.modules)
    ModelBuilder.setFactoryModulePriority(recipe, (#prio > 0) and prio or nil)
  end
  if a.machine_count ~= nil then
    if not recipe.factory then MCP.err("recipe " .. tostring(recipe.name) .. " has no factory") end
    ModelBuilder.updateFactoryNumber(recipe, a.machine_count)
  end
  if a.machine_limit ~= nil then
    if not recipe.factory then MCP.err("recipe " .. tostring(recipe.name) .. " has no factory") end
    ModelBuilder.updateFactoryLimit(recipe, a.machine_limit)
  end
end

local function find_element_key(block, product)
  local list = (block.by_product == false) and (block.ingredients or {}) or (block.products or {})
  if list[product] then return product, true end
  for key, el in pairs(list) do if el.name == product then return key, true end end
  return product, false
end

local function summary(model, extra)
  local r = { model_id = model.id, owner = model.owner, time_unit = HM.time_label(model.time or 1) }
  r.root = HM.child(model.block_root, 3, { with_flows = false })
  for k, v in pairs(extra or {}) do r[k] = v end
  return r
end

-- raw resources of a planet: products of the resource entities it autoplaces + fluids of its tiles
-- (falls back to every resource in the game). Tile fluids are marked "tile".
local function raw_items(planet)
  local raw = {}
  pcall(function()
    local mg = prototypes.space_location[planet or "nauvis"].map_gen_settings
    for n, _ in pairs(mg.autoplace_settings.entity.settings or {}) do
      local e = prototypes.entity[n]
      if e and e.type == "resource" then
        for _, p in pairs(e.mineable_properties.products or {}) do raw[p.name] = e.name end
      end
    end
    for n, _ in pairs(mg.autoplace_settings.tile.settings or {}) do
      local t = prototypes.tile[n]
      if t and t.fluid then raw[t.fluid.name] = raw[t.fluid.name] or "tile" end
    end
  end)
  if next(raw) == nil then
    for _, e in pairs(prototypes.get_entity_filtered({ { filter = "type", type = "resource" } })) do
      pcall(function() for _, p in pairs(e.mineable_properties.products or {}) do raw[p.name] = e.name end end)
    end
    pcall(function() for _, t in pairs(prototypes.tile) do if t.fluid then raw[t.fluid.name] = raw[t.fluid.name] or "tile" end end end)
  end
  return raw
end

-- sensible vanilla defaults for multi-product chains (overridable with args.prefer)
local DEFAULT_PREFER = { ["petroleum-gas"] = "basic-oil-processing", ["heavy-oil"] = "advanced-oil-processing", ["light-oil"] = "advanced-oil-processing" }
local function pick_recipe(item, force, prefer)
  if prefer and prefer[item] then return prefer[item] end
  local d = DEFAULT_PREFER[item]
  if d and force.recipes[d] and force.recipes[d].enabled then return d end
  local recs = force.recipes
  local direct = recs[item]
  if direct and direct.enabled and not direct.hidden then return item end
  local best, fallback
  for name, r in pairs(recs) do
    if r.enabled and not r.hidden then
      local p = r.prototype
      local cats = MCP.recipe_categories(p)
      local bad = false
      for _, c in pairs(cats) do if c:find("recycl") or c:find("barrel") or c:find("void") then bad = true end end
      if not bad then
        local is_main = false
        pcall(function() if p.main_product and p.main_product.name == item then is_main = true end end)
        local produces = false
        for _, pr in pairs(p.products) do
          if pr.name == item then
            produces = true
            if #p.products == 1 then is_main = true end
            break
          end
        end
        if is_main and (not best or #name < #best) then best = name
        elseif produces and (not fallback or #name < #fallback) then fallback = name end
      end
    end
  end
  if best then return best end
  if fallback then return fallback end
  -- not unlocked yet: fall back to any (hidden=false) recipe prototype with that product
  local p = prototypes.recipe[item]
  if p and not p.hidden then return item end
  return nil
end

-- reorder a block's children so consumers come before producers (or reversed for by_product=false)
local function reorder_block(block)
  local nodes = HM.sorted_children(block)
  local prods, ings = {}, {}
  local objective_keys = {}
  for k, _ in pairs(block.objectives or {}) do objective_keys[k] = true end
  local is_obj = {}
  for i, c in ipairs(nodes) do
    prods[i], ings[i] = {}, {}
    pcall(function()
      if c.class == "Recipe" then
        local rp = RecipePrototype(c)
        for _, p in pairs(rp:getQualityProducts(c) or {}) do
          local key = Product(p):getTableKey()
          prods[i][key] = true
          if objective_keys[key] then is_obj[i] = true end
        end
        for _, p in pairs(rp:getQualityIngredients(c) or {}) do
          ings[i][Product(p):getTableKey()] = true
        end
      elseif not c.unlinked then
        for k, p in pairs(c.products or {}) do
          if math.abs(p.amount or 0) > 1e-9 then
            prods[i][k] = true
            if objective_keys[k] then is_obj[i] = true end
          end
        end
        for k, p in pairs(c.ingredients or {}) do
          if math.abs(p.amount or 0) > 1e-9 then ings[i][k] = true end
        end
      end
    end)
  end
  -- edge consumer -> producer ; indegree counts consumers that must come first
  local indeg, out = {}, {}
  for i = 1, #nodes do indeg[i] = 0 out[i] = {} end
  for c = 1, #nodes do
    for p = 1, #nodes do
      if c ~= p then
        for key in pairs(ings[c]) do
          if prods[p][key] then out[c][#out[c] + 1] = p indeg[p] = indeg[p] + 1 break end
        end
      end
    end
  end
  local order, used = {}, {}
  while #order < #nodes do
    local pick
    for i = 1, #nodes do if not used[i] and indeg[i] == 0 and is_obj[i] then pick = i break end end
    if not pick then for i = 1, #nodes do if not used[i] and indeg[i] == 0 then pick = i break end end end
    -- cycle: break preferring objective-producing node, else lowest original index
    if not pick then for i = 1, #nodes do if not used[i] and is_obj[i] then pick = i break end end end
    if not pick then for i = 1, #nodes do if not used[i] then pick = i break end end end
    used[pick] = true
    order[#order + 1] = pick
    for _, p in ipairs(out[pick]) do indeg[p] = indeg[p] - 1 end
  end
  -- Helmod solves by_product=false blocks in reverse order (producers first)
  if block.by_product == false then
    for i = 1, math.floor(#order / 2) do
      order[i], order[#order - i + 1] = order[#order - i + 1], order[i]
    end
  end
  local changed = false
  for newi, oldi in ipairs(order) do
    if nodes[oldi].index ~= newi - 1 then changed = true end
    nodes[oldi].index = newi - 1
  end
  if changed then pcall(ModelBuilder.blockUpdateIcon, block) end
  return changed
end

local function safe_add_recipe(model, block, rname, rtype, index)
  local ok, b, rec = pcall(ModelBuilder.addRecipeIntoProductionBlock, model, block, rname, rtype, index)
  if not ok then MCP.err("helmod failed to add recipe " .. tostring(rname) .. " (type " .. tostring(rtype) .. "): " .. tostring(b)) end
  if not rec then MCP.err("helmod could not add recipe " .. tostring(rname) .. " (type " .. tostring(rtype) .. ") - check the name with search_prototypes") end
  return b, rec
end

return HM.run(args, function(owner)
  if action == "create_model" then
    local model = Model.newModel()
    if args.time then model.time = TIME[args.time] or MCP.err("time must be second|minute|hour") end
    local added = {}
    for _, rn in pairs(args.recipes or {}) do
      local rname, rtype, rqual = rn, "recipe", nil
      if type(rn) == "table" then rname, rtype, rqual = rn.name, rn.type or "recipe", rn.quality end
      local _, rec = safe_add_recipe(model, model.block_root, rname, rtype)
      if rqual then rec.quality = rqual end
      added[#added + 1] = rec.id
      ModelCompute.update(model)
    end
    if args.objective then
      local key = find_element_key(model.block_root, args.objective.product)
      ModelBuilder.updateProduct(model.block_root, key, args.objective.amount)
    end
    ModelCompute.update(model)
    return summary(model, { added_recipe_ids = MCP.arr(added), owner_used = owner })

  elseif action == "add_recipe" then
    local model = HM.model(args)
    local block = HM.block(model, args.block_id)
    local rtype = args.recipe_type or "recipe"
    local _, rec = safe_add_recipe(model, block, args.recipe, rtype, args.index)
    if args.recipe_quality then rec.quality = args.recipe_quality end
    apply_factory(rec, args)
    local new_block_id
    if args.new_block then
      ModelBuilder.updateTreeChildUp(model, block, rec, false)
      new_block_id = rec.parent_id
    end
    ModelCompute.update(model)
    return summary(model, { recipe_id = rec.id, block_id = new_block_id or block.id })

  elseif action == "set_objective" then
    local model = HM.model(args)
    local block = HM.block(model, args.block_id)
    local key, present = find_element_key(block, args.product)
    ModelBuilder.updateProduct(block, key, args.amount)
    ModelCompute.update(model)
    local side = (block.by_product == false) and "ingredient" or "product"
    return summary(model, {
      objective_key = key,
      warning = (not present) and ("'" .. tostring(args.product) .. "' is not an active " .. side .. " of this block - objective ignored") or nil,
    })

  elseif action == "set_factory" then
    local model = HM.model(args)
    if args.recipe_id == "all" then
      -- apply to every recipe of the block (recursively) that Helmod allows this machine on
      local changed, skipped = {}, {}
      if args.factory and not prototypes.entity[args.factory] then MCP.err("unknown machine " .. args.factory) end
      local function walk(b)
        for _, c in pairs(b.children or {}) do
          if c.class == "Block" then walk(c)
          elseif c.class == "Recipe" then
            local ok = c.factory ~= nil
            if ok and args.factory then
              ok = false
              pcall(function()
                local rp = RecipePrototype(c)
                if rp:isSupportFactory() then
                  local allowed = rp:getAllowedMachines()
                  for _, m in pairs(allowed or {}) do
                    if m and m.name == args.factory then ok = true break end
                  end
                end
              end)
            end
            if ok then
              local a = {
                factory = args.factory, factory_quality = args.factory_quality,
                fuel = args.fuel, fuel_quality = args.fuel_quality,
                modules = args.modules, machine_count = args.machine_count, machine_limit = args.machine_limit,
              }
              local done = pcall(apply_factory, c, a)
              if done then changed[#changed + 1] = c.id .. " " .. c.name else skipped[#skipped + 1] = c.id .. " " .. c.name end
            else
              skipped[#skipped + 1] = c.id .. " " .. c.name
            end
          end
        end
      end
      walk(HM.block(model, args.block_id))
      ModelCompute.update(model)
      return summary(model, { changed = MCP.arr(changed), skipped_incompatible = MCP.arr(skipped) })
    end
    local _, rec = find_recipe(model, args.block_id, args.recipe_id)
    apply_factory(rec, args)
    ModelCompute.update(model)
    return summary(model, { recipe = HM.child(rec, 0, { with_flows = true }) })

  elseif action == "set_beacon" then
    local model = HM.model(args)
    local _, rec = find_recipe(model, args.block_id, args.recipe_id)
    if args.clear then rec.beacons = {} end
    if args.beacon then
      if not prototypes.entity[args.beacon] then MCP.err("unknown beacon " .. args.beacon) end
      local beacon = Model.addBeacon(rec, args.beacon, args.quality or "normal", args.combo or 1, args.per_factory or 0.125, args.per_factory_constant or 0)
      if not beacon then MCP.err("could not add beacon") end
      if args.modules then
        local prio = build_module_prio(args.modules)
        ModelBuilder.setBeaconModulePriority(beacon, rec, (#prio > 0) and prio or nil)
      end
    end
    ModelCompute.update(model)
    return summary(model, { recipe = HM.child(rec, 0, { with_flows = true }) })

  elseif action == "set_time" then
    local model = HM.model(args)
    model.time = TIME[args.time] or MCP.err("time must be second|minute|hour")
    ModelCompute.update(model)
    return summary(model)

  elseif action == "set_block_option" then
    local model = HM.model(args)
    local block = HM.block(model, args.block_id)
    local allowed = { by_product = true, by_factory = true, by_limit = true, unlinked = true, solver = true }
    if not allowed[args.option] then MCP.err("option must be by_product|by_factory|by_limit|unlinked|solver") end
    ModelBuilder.updateProductionBlockOption(block, args.option, args.value)
    ModelCompute.update(model)
    return summary(model)

  elseif action == "remove_child" then
    local model = HM.model(args)
    local block = HM.block(model, args.block_id)
    local child = find_child(block, args.child_id)
    ModelBuilder.blockChildRemove(model, block, child)
    ModelCompute.update(model)
    return summary(model)

  elseif action == "remove_model" then
    local model = HM.model(args)
    ModelBuilder.removeModel(model.id)
    return { removed = args.model_id }

  elseif action == "build_chain" then
    -- repeatedly add producer recipes for block ingredients until only raw/excluded items remain
    local model = HM.model(args)
    local block = HM.block(model, args.block_id)
    local force = MCP.force(args)
    local raw = raw_items(args.planet)
    for _, n in pairs(args.craft or {}) do raw[n] = nil end
    local exclude = {}
    for _, n in pairs(args.exclude or {}) do exclude[n] = true end
    local added, skipped = {}, {}
    local max_steps = args.max_steps or 30
    for _ = 1, max_steps do
      ModelCompute.update(model)
      local produced = {}
      for _, c in pairs(block.children or {}) do
        if c.class == "Recipe" then
          pcall(function()
            for _, p in pairs(RecipePrototype(c):getQualityProducts(c) or {}) do
              produced[Product(p):getTableKey()] = true
              produced[p.name] = true
            end
          end)
        elseif c.class == "Block" and not c.unlinked then
          for k, p in pairs(c.products or {}) do
            if math.abs(p.amount or 0) > 1e-9 then produced[k] = true produced[p.name] = true end
          end
        end
      end
      local todo
      for key, el in pairs(block.ingredients or {}) do
        local n = el.name
        if (el.amount or 0) > 1e-9 and not exclude[n] and not exclude[key] and not produced[key] and not produced[n] and not skipped[n] then
          if raw[n] then
            if args.include_mining then
              if raw[n] == "tile" then todo = { item = n, recipe = n, type = "fluid", quality = el.quality } break
              else todo = { item = n, recipe = raw[n], type = "resource", quality = el.quality } break end
            end
            skipped[n] = "raw resource"
          else
            todo = { item = n, quality = el.quality }
            break
          end
        end
      end
      if not todo then break end
      if not todo.recipe then
        todo.recipe = pick_recipe(todo.item, force, args.prefer)
        todo.type = "recipe"
      end
      if not todo.recipe then
        skipped[todo.item] = "no recipe found"
      else
        local ok_a, _, rec = pcall(ModelBuilder.addRecipeIntoProductionBlock, model, block, todo.recipe, todo.type)
        if ok_a and rec then
          if todo.quality and todo.quality ~= "normal" then rec.quality = todo.quality end
          added[#added + 1] = { item = todo.item, recipe = todo.recipe, type = todo.type, recipe_id = rec.id }
          if args.factories and args.factories[todo.recipe] then apply_factory(rec, { factory = args.factories[todo.recipe] }) end
        else
          skipped[todo.item] = "helmod rejected recipe " .. todo.recipe
        end
      end
    end
    local reordered = false
    if args.reorder ~= false then reordered = reorder_block(block) end
    if args.solver ~= nil then ModelBuilder.updateProductionBlockOption(block, "solver", args.solver) end
    ModelCompute.update(model)
    return summary(model, { added = MCP.arr(added), left_as_inputs = skipped, reordered = reordered or nil })

  elseif action == "export" then
    local model = HM.model(args)
    return { model_id = model.id, helmod_string = Converter.write(model) }

  elseif action == "import" then
    local text = args.text or (args.upload_key and MCP.take_upload(args.upload_key))
    if not text then MCP.err("helmod export string missing") end
    local ok_r, data = pcall(Converter.read, text)
    if not ok_r or type(data) ~= "table" then MCP.err("not a valid Helmod export string") end
    local model = Model.newModel()
    model.time = data.time or 1
    ModelBuilder.pastModel(model, model.block_root, data)
    ModelCompute.update(model)
    return summary(model)

  elseif action == "reorder" then
    local model = HM.model(args)
    local changed = reorder_block(HM.block(model, args.block_id))
    ModelCompute.update(model)
    return summary(model, { reordered = changed })

  elseif action == "recompute" then
    local model = HM.model(args)
    ModelCompute.update(model)
    return summary(model)
  end
  MCP.err("unknown action " .. tostring(action))
end)
