-- helmod common helpers (runs inside __helmod__ via `/sc __helmod__ ...`)
if not (Model and ModelBuilder and ModelCompute and Player and User) then
  MCP.err("Helmod internals not found - is the helmod mod active? (this snippet must run with mod='helmod')")
end
local HM = {}
HM.prev_player = Player.native()
-- Helmod resolves "the current player" through Player.native(); make it point at
-- the requested (or first) player, or at a stand-in admin when no player exists
-- (e.g. a fresh dedicated server). Restored by HM.run().
function HM.use_player(args)
  local pl = MCP.player(args, true)
  if args.player ~= nil and not pl then MCP.err("unknown player: " .. tostring(args.player)) end
  -- a disconnected player (or one without character) cannot serve Helmod's player
  -- queries (e.g. character crafting speed) -> use a stand-in that keeps owner & force
  if pl and pl.connected and pl.character then
    Player.set(pl)
    return pl.name
  end
  local owner = (pl and pl.name) or args.owner or "admin"
  local force = (args.force and MCP.force(args)) or (pl and pl.force) or MCP.force(args)
  Player.set({ name = owner, index = 0, admin = true, valid = true, connected = false,
    force = force, mod_settings = {}, character_crafting_speed_modifier = 0,
    print = function() end })
  return owner
end
-- run fn(owner_name) with the helmod "current player" set, always restoring it
function HM.run(args, fn)
  local owner = HM.use_player(args)
  local ok, res = pcall(fn, owner)
  Player.set(HM.prev_player)
  if not ok then error(res, 0) end
  return res
end
function HM.model(args)
  local models = storage.models or {}
  if args.model_id then
    local m = models[args.model_id]
    if not m then MCP.err("unknown helmod model id " .. tostring(args.model_id)) end
    return m
  end
  MCP.err("model_id is required")
end
function HM.block(model, block_id)
  if block_id == nil or block_id == model.block_root.id then return model.block_root end
  local b = model.blocks and model.blocks[block_id]
  if not b then MCP.err("unknown block id " .. tostring(block_id) .. " in model " .. model.id) end
  return b
end
-- element list (products/ingredients of blocks) as compact rows
function HM.elements(t)
  local out = {}
  for key, el in pairs(t or {}) do
    if math.abs(el.amount or el.count or 0) < 1e-9 and el.input == nil then goto continue end
    local e = { key = key, name = el.name, type = el.type, amount = MCP.round(el.amount or el.count or 0, 4) }
    if el.quality and el.quality ~= "normal" then e.quality = el.quality end
    if el.input ~= nil then e.objective = el.input end
    if el.state ~= nil then e.state = el.state end
    if el.temperature then e.temperature = el.temperature end
    out[#out + 1] = e
    ::continue::
  end
  table.sort(out, function(a, b) return (a.amount or 0) > (b.amount or 0) end)
  return MCP.arr(out)
end
function HM.factory(f)
  if not f then return nil end
  local r = { name = f.name, quality = (f.quality and f.quality ~= "normal") and f.quality or nil, count = MCP.round(f.count, 3), speed = MCP.round(f.speed, 4), energy_total_w = MCP.round(f.energy_total, 0) }
  if f.effects then
    local eff = {}
    for k, v in pairs(f.effects) do if type(v) == "number" and math.abs(v) > 1e-9 then eff[k] = MCP.round(v, 4) end end
    if next(eff) then r.effects = eff end
  end
  if f.limit and f.limit > 0 then r.limit = f.limit end
  if f.input then r.forced_count = f.input end
  if f.fuel then
    r.fuel = type(f.fuel) == "table" and f.fuel.name or f.fuel
    if f.fuel_quality and f.fuel_quality ~= "normal" then r.fuel_quality = f.fuel_quality end
  end
  local mods = {}
  for _, m in pairs(f.modules or {}) do
    mods[#mods + 1] = { name = m.name, quality = (m.quality and m.quality ~= "normal") and m.quality or nil, amount = m.amount }
  end
  if #mods > 0 then r.modules = mods end
  local prio = {}
  for _, m in pairs(f.module_priority or f.module_priorities or {}) do
    prio[#prio + 1] = { name = m.name, quality = (m.quality and m.quality ~= "normal") and m.quality or nil, amount = m.amount or m.value }
  end
  if #prio > 0 then r.module_priority = prio end
  return r
end
function HM.sorted_children(block)
  local list = {}
  for _, c in pairs(block.children or {}) do list[#list + 1] = c end
  table.sort(list, function(a, b) return (a.index or 0) < (b.index or 0) end)
  return list
end
-- Compute per-recipe products/ingredients directly inside __helmod__ (no remote.call/deepcopy)
local function recipe_flows(c)
  local prods, ings = {}, {}
  local ok = pcall(function()
    local rp = RecipePrototype(c)
    for _, lp in pairs(rp:getQualityProducts(c) or {}) do
      local pp = Product(lp)
      local row = { name = lp.name, type = lp.type, amount = MCP.round(pp:countProduct(c), 4) }
      if lp.quality and lp.quality ~= "normal" then row.quality = lp.quality end
      if lp.temperature then row.temperature = lp.temperature end
      prods[#prods + 1] = row
    end
    for _, li in pairs(rp:getQualityIngredients(c) or {}) do
      local ip = Product(li)
      local row = { name = li.name, type = li.type, amount = MCP.round(ip:countIngredient(c), 4) }
      if li.quality and li.quality ~= "normal" then row.quality = li.quality end
      if li.temperature then row.temperature = li.temperature end
      ings[#ings + 1] = row
    end
  end)
  if ok then return MCP.arr(prods), MCP.arr(ings) end
  return nil, nil
end
function HM.child(c, depth, opts)
  local e = { class = c.class, id = c.id, name = c.name, type = c.type, index = c.index }
  if c.class == "Recipe" then
    if c.quality and c.quality ~= "normal" then e.quality = c.quality end
    e.count = MCP.round(c.count, 4)
    e.production = c.production
    e.time = c.time
    e.factory = HM.factory(c.factory)
    local beacons = {}
    for _, b in pairs(c.beacons or {}) do
      local fb = HM.factory(b)
      local empty = (b.count or 0) == 0 and not (b.modules and next(b.modules))
      if fb and not empty then fb.combo = b.combo fb.per_factory = b.per_factory fb.per_factory_constant = b.per_factory_constant beacons[#beacons + 1] = fb end
    end
    if #beacons > 0 then e.beacons = beacons end
    e.power_w = MCP.round(c.power or c.energy_total, 0)
    e.pollution = MCP.round(c.pollution, 4)
    if opts.with_flows then
      local pr, ig = recipe_flows(c)
      if pr then e.products = pr e.ingredients = ig end
    end
  else
    e.count = MCP.round(c.count, 4)
    e.power_w = MCP.round(c.power, 0)
    e.pollution = MCP.round(c.pollution, 4)
    e.by_product = c.by_product ~= false
    e.by_factory = c.by_factory == true
    e.by_limit = c.by_limit == true or nil
    e.solver = c.solver == true or nil
    e.unlinked = c.unlinked == true
    e.products = HM.elements(c.products)
    e.ingredients = HM.elements(c.ingredients)
    if depth > 0 then
      local ch = {}
      for _, cc in pairs(HM.sorted_children(c)) do ch[#ch + 1] = HM.child(cc, depth - 1, opts) end
      e.children = MCP.arr(ch)
    else
      e.children_count = table_size(c.children or {})
    end
  end
  return e
end
function HM.time_label(t)
  if t == 1 then return "per second" elseif t == 60 then return "per minute" elseif t == 3600 then return "per hour" end
  return "per " .. tostring(t) .. "s"
end
