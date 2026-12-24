-- prototypes: Factoriopedia-grade live prototype inspector (items, fluids, recipes, entities,
-- technologies, tiles, qualities, space_locations, recipe/module categories). Works with any mod set.
local kind = args.kind or "item"
local src = ({
  item = prototypes.item,
  fluid = prototypes.fluid,
  recipe = prototypes.recipe,
  entity = prototypes.entity,
  technology = prototypes.technology,
  tile = prototypes.tile,
  quality = prototypes.quality,
  module_category = prototypes.module_category,
  recipe_category = prototypes.recipe_category,
  space_location = prototypes.space_location,
})[kind]
if not src then MCP.err("unknown kind " .. tostring(kind)) end
local q = args.query and string.lower(args.query) or nil
local limit = math.max(1, math.min(200, math.floor(tonumber(args.limit) or 100)))
local force = ((kind == "recipe" or kind == "technology") and args.details) and MCP.force(args) or nil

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

local function bbox_tbl(box)
  if not box or not box.left_top or not box.right_bottom then return nil end
  return {
    left_top = { x = MCP.round(box.left_top.x, 3), y = MCP.round(box.left_top.y, 3) },
    right_bottom = { x = MCP.round(box.right_bottom.x, 3), y = MCP.round(box.right_bottom.y, 3) },
  }
end

local function extract_fluid_boxes(proto)
  local out = {}
  pcall(function()
    local fbs = proto.fluidbox_prototypes
    if not fbs or #fbs == 0 then return end
    for idx = 1, #fbs do
      local fb = fbs[idx]
      local row = { index = idx }
      pcall(function() row.production_type = fb.production_type end)
      pcall(function() row.volume = fb.volume end)
      pcall(function() if fb.filter then row.filter = fb.filter.name end end)
      local conns = {}
      pcall(function()
        for _, pc in ipairs(fb.pipe_connections or {}) do
          local c = {}
          pcall(function() c.flow_direction = pc.flow_direction end)
          pcall(function() c.connection_type = pc.connection_type end)
          pcall(function() if pc.direction ~= nil then c.direction = MCP.dir(pc.direction) end end)
          pcall(function()
            if pc.positions and #pc.positions > 0 then
              local ps = {}
              for i = 1, #pc.positions do
                local pt = pc.positions[i]
                if pt then ps[#ps + 1] = { x = MCP.round(pt.x, 2), y = MCP.round(pt.y, 2) } end
              end
              if #ps > 0 then c.positions = MCP.arr(ps) end
            elseif pc.position then
              c.position = { x = MCP.round(pc.position.x, 2), y = MCP.round(pc.position.y, 2) }
            end
          end)
          pcall(function()
            if pc.max_underground_distance and pc.max_underground_distance > 0 then
              c.max_underground_distance = pc.max_underground_distance
            end
          end)
          conns[#conns + 1] = c
        end
      end)
      if #conns > 0 then row.pipe_connections = MCP.arr(conns) end
      out[#out + 1] = row
    end
  end)
  return (#out > 0) and MCP.arr(out) or nil
end

local skip_entity_types = { corpse = true, explosion = true, ["rail-remnants"] = true, ["particle-source"] = true, ["smoke-with-trigger"] = true }
local matched_names = {}
local missing_names = {}

if type(args.names) == "table" and #args.names > 0 then
  local seen = {}
  for i = 1, math.min(#args.names, 32) do
    local nm = tostring(args.names[i])
    if not seen[nm] then
      seen[nm] = true
      if src[nm] then
        matched_names[#matched_names + 1] = nm
      else
        missing_names[#missing_names + 1] = nm
      end
    end
  end
else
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
end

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
      pcall(function() e.allow_productivity = p.allow_productivity end)
      pcall(function() e.allow_quality = p.allow_quality end)
      pcall(function() e.enabled_for_force = force.recipes[name].enabled end)
    elseif kind == "entity" then
      e.size = MCP.arr({ p.tile_width, p.tile_height })
      pcall(function() e.collision_box = bbox_tbl(p.collision_box) end)
      pcall(function() e.max_health = p.get_max_health and p.get_max_health() or p.max_health end)
      pcall(function() e.crafting_speed = p.get_crafting_speed() end)
      pcall(function()
        if p.crafting_categories then
          local c = {}
          for k, _ in pairs(p.crafting_categories) do c[#c + 1] = k end
          table.sort(c)
          e.crafting_categories = MCP.arr(c)
        end
      end)
      pcall(function() e.mining_speed = p.mining_speed end)
      pcall(function()
        local mdr = p.get_mining_drill_radius and p.get_mining_drill_radius() or p.mining_drill_radius
        if type(mdr) == "number" and mdr > 0 then e.mining_drill_radius = MCP.round(mdr, 2) end
      end)
      pcall(function()
        if p.items_to_place_this then
          local it = {}
          for _, itm in pairs(p.items_to_place_this) do it[#it + 1] = itm.name end
          e.items_to_place_this = MCP.arr(it)
        end
      end)
      local usage_j_tick = nil
      pcall(function()
        local w = p.get_max_energy_usage and p.get_max_energy_usage() or p.max_energy_usage
        if type(w) == "number" and w > 0 then
          usage_j_tick = w
          e.max_energy_usage = MCP.round(w * 60, 1)
        end
      end)
      pcall(function()
        local wp = p.get_max_energy_production and p.get_max_energy_production() or p.max_energy_production
        if type(wp) == "number" and wp > 0 then e.max_energy_production = MCP.round(wp * 60, 1) end
      end)
      local em_per_min = {}
      pcall(function()
        local em = p.emissions_per_second
        if type(em) == "table" then
          for k, v in pairs(em) do
            if type(v) == "number" and v ~= 0 then
              em_per_min[k] = MCP.round((em_per_min[k] or 0) + v * 60, 3)
            end
          end
        end
      end)
      pcall(function()
        local es = nil
        if p.electric_energy_source_prototype then
          e.energy_source_type = "electric"
          es = p.electric_energy_source_prototype
        elseif p.burner_prototype then
          e.energy_source_type = "burner"
          es = p.burner_prototype
          local cats = {}
          for ck, _ in pairs(p.burner_prototype.fuel_categories or {}) do cats[#cats + 1] = ck end
          table.sort(cats)
          if #cats > 0 then e.fuel_categories = MCP.arr(cats) end
        elseif p.fluid_energy_source_prototype then
          e.energy_source_type = "fluid"
          es = p.fluid_energy_source_prototype
        elseif p.heat_energy_source_prototype then
          e.energy_source_type = "heat"
          es = p.heat_energy_source_prototype
        elseif p.void_energy_source_prototype then
          e.energy_source_type = "void"
          es = p.void_energy_source_prototype
        end
        if es and usage_j_tick and type(es.emissions_per_joule) == "table" then
          for k, v in pairs(es.emissions_per_joule) do
            if type(v) == "number" and v ~= 0 then
              em_per_min[k] = MCP.round((em_per_min[k] or 0) + v * usage_j_tick * 3600, 3)
            end
          end
        end
      end)
      if next(em_per_min) ~= nil then e.emissions_per_minute = em_per_min end
      pcall(function() if p.module_inventory_size and p.module_inventory_size > 0 then e.module_slots = p.module_inventory_size end end)
      pcall(function()
        if p.belt_speed and p.belt_speed > 0 then
          e.belt_speed = p.belt_speed
          e.belt_items_per_second = MCP.round(p.belt_speed * 480, 2)
        end
      end)
      pcall(function()
        if p.max_underground_distance and p.max_underground_distance > 0 then
          e.max_underground_distance = p.max_underground_distance
        end
      end)
      pcall(function()
        local sa = p.get_supply_area_distance and p.get_supply_area_distance() or p.supply_area_distance
        if type(sa) == "number" and sa > 0 then e.supply_area_distance = MCP.round(sa, 2) end
      end)
      pcall(function()
        local wd = p.get_max_wire_distance and p.get_max_wire_distance() or p.max_wire_distance
        if type(wd) == "number" and wd > 0 then e.max_wire_distance = MCP.round(wd, 2) end
      end)
      pcall(function()
        if p.logistic_radius and p.logistic_radius > 0 then e.logistic_radius = p.logistic_radius end
        if p.construction_radius and p.construction_radius > 0 then e.construction_radius = p.construction_radius end
      end)
      pcall(function()
        local isz = p.get_inventory_size and p.get_inventory_size(defines.inventory.chest)
        if type(isz) == "number" and isz > 0 then e.inventory_size = isz end
      end)
      pcall(function()
        if p.fluid_capacity and p.fluid_capacity > 0 then e.fluid_capacity = p.fluid_capacity end
      end)
      pcall(function()
        if p.attack_parameters and p.attack_parameters.range then
          e.turret_range = p.attack_parameters.range
        end
      end)
      local fbs = extract_fluid_boxes(p)
      if fbs then e.fluid_boxes = fbs end
    elseif kind == "item" then
      e.stack_size = p.stack_size
      pcall(function() e.place_result = p.place_result and p.place_result.name end)
      pcall(function() e.fuel_value = p.fuel_value > 0 and p.fuel_value or nil end)
      pcall(function()
        local _, flist = MCP.item_fuel_categories(p)
        if #flist > 0 then
          e.fuel_category = flist[1]
          e.fuel_categories = MCP.arr(flist)
        end
      end)
      pcall(function() if p.fuel_acceleration_multiplier and p.fuel_acceleration_multiplier ~= 1 then e.fuel_acceleration_multiplier = MCP.round(p.fuel_acceleration_multiplier, 3) end end)
      pcall(function() if p.fuel_top_speed_multiplier and p.fuel_top_speed_multiplier ~= 1 then e.fuel_top_speed_multiplier = MCP.round(p.fuel_top_speed_multiplier, 3) end end)
      pcall(function() if p.burnt_result then e.burnt_result = p.burnt_result.name end end)
      pcall(function() if p.module_effects then e.module_effects = p.module_effects end end)
      pcall(function()
        local st = p.get_spoil_ticks and p.get_spoil_ticks() or p.spoil_ticks
        if type(st) == "number" and st > 0 then
          e.spoil_ticks = st
          e.spoil_seconds = MCP.round(st / 60, 1)
        end
      end)
      pcall(function() if p.spoil_result then e.spoil_result = p.spoil_result.name end end)
      pcall(function()
        if type(p.weight) == "number" and p.weight > 0 then
          e.rocket_lift_weight = p.weight
          e.rocket_capacity = math.floor(1000000 / p.weight)
        end
      end)
    elseif kind == "fluid" then
      pcall(function() e.default_temperature = p.default_temperature end)
      pcall(function() e.max_temperature = p.max_temperature end)
      pcall(function() e.heat_capacity = p.heat_capacity end)
      pcall(function() if p.fuel_value and p.fuel_value > 0 then e.fuel_value = p.fuel_value end end)
      pcall(function() if p.emissions_multiplier and p.emissions_multiplier ~= 1 then e.emissions_multiplier = p.emissions_multiplier end end)
    elseif kind == "technology" then
      pcall(function() e.unit_count = p.research_unit_count end)
      pcall(function() e.unit_time = p.research_unit_energy and (p.research_unit_energy / 60) or nil end)
      pcall(function()
        local ings = {}
        for _, ing in pairs(p.research_unit_ingredients or {}) do
          ings[#ings + 1] = { name = ing.name, amount = ing.amount }
        end
        if #ings > 0 then e.unit_ingredients = MCP.arr(ings) end
      end)
      pcall(function()
        if p.research_trigger then e.research_trigger = MCP.S(p.research_trigger) end
      end)
      pcall(function()
        local pre = {}
        for k, _ in pairs(p.prerequisites or {}) do pre[#pre + 1] = k end
        table.sort(pre)
        e.prerequisites = MCP.arr(pre)
      end)
      pcall(function()
        local unlocks, effs = {}, {}
        for _, ef in pairs(p.effects or {}) do
          if ef.type == "unlock-recipe" and ef.recipe then
            unlocks[#unlocks + 1] = ef.recipe
          else
            effs[#effs + 1] = MCP.S(ef)
          end
        end
        if #unlocks > 0 then e.unlocks_recipes = MCP.arr(unlocks) end
        if #effs > 0 then e.effects = MCP.arr(effs) end
      end)
      pcall(function()
        if force and force.technologies[name] then
          e.researched = force.technologies[name].researched
          e.enabled_for_force = force.technologies[name].enabled
        end
      end)
    elseif kind == "quality" then
      pcall(function() e.level = p.level end)
      pcall(function() e.next = p.next and p.next.name or nil end)
      pcall(function() e.next_probability = p.next_probability end)
      pcall(function() e.default_multiplier = p.default_multiplier end)
      pcall(function() e.crafting_machine_speed_multiplier = p.crafting_machine_speed_multiplier end)
      pcall(function() e.beacon_power_usage_multiplier = p.beacon_power_usage_multiplier end)
      pcall(function() e.mining_drill_resource_drain_multiplier = p.mining_drill_resource_drain_multiplier end)
      pcall(function() e.science_pack_drain_multiplier = p.science_pack_drain_multiplier end)
    elseif kind == "space_location" then
      pcall(function() e.distance = p.distance end)
      pcall(function() e.orientation = p.orientation end)
      pcall(function() e.magnitude = p.magnitude end)
      pcall(function() e.gravity_pull = p.gravity_pull end)
      pcall(function() e.solar_power_in_space = p.solar_power_in_space end)
      pcall(function()
        if p.surface_properties then
          local sp = {}
          for k, v in pairs(p.surface_properties) do sp[k] = v end
          if next(sp) ~= nil then e.surface_properties = sp end
        end
      end)
      pcall(function()
        if p.map_gen_settings and p.map_gen_settings.autoplace_controls then
          local res = {}
          for k, _ in pairs(p.map_gen_settings.autoplace_controls) do res[#res + 1] = k end
          table.sort(res)
          if #res > 0 then e.autoplace_controls = MCP.arr(res) end
        end
      end)
      pcall(function()
        if p.asteroid_spawn_definitions and #p.asteroid_spawn_definitions > 0 then
          local ast = {}
          for _, ad in ipairs(p.asteroid_spawn_definitions) do
            if ad.asteroid then
              ast[#ast + 1] = { asteroid = ad.asteroid, probability = ad.probability, speed = ad.speed }
            end
          end
          if #ast > 0 then e.asteroid_spawn_definitions = MCP.arr(ast) end
        end
      end)
    end
  end
  out[i] = e
end
return {
  kind = kind,
  matched = #matched_names,
  returned = #out,
  truncated = #matched_names > #out,
  missing = (#missing_names > 0) and MCP.arr(missing_names) or nil,
  results = MCP.arr(out),
}
