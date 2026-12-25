-- craft_plan: 1-call recursive crafting tree + real backpack deficit + prerequisite tech chain.
-- Strictly fair-play: reads only prototypes, force tech/recipe state, and AI/player backpack.
local force = MCP.force(args)
local agent_id = args.agent_id or "ai"
local target = args.recipe or args.item
local target_tech = args.technology
local req_count = math.max(1, math.min(1000, math.floor(tonumber(args.count) or 1)))

if not target and not target_tech then
  MCP.err("provide `item` / `recipe` and/or `technology`")
end

-- Read current real backpack (AI Engineer if active, else human player)
local backpack = {}
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if rec and rec.entity and rec.entity.valid then
  backpack = MCP.contents(rec.entity.get_main_inventory()) or {}
else
  local pl = MCP.player(args, true)
  if pl and pl.valid then
    backpack = MCP.contents(pl.get_main_inventory()) or {}
  end
end

-- Build recipe-by-product index for items whose recipe name differs from item name
local function find_recipe_for(name)
  if prototypes.recipe[name] then return prototypes.recipe[name] end
  for rname, p in pairs(prototypes.recipe) do
    if not p.hidden then
      if p.main_product and p.main_product.name == name then return p end
      for _, pr in pairs(p.products or {}) do
        if pr.name == name and #p.products == 1 then return p end
      end
    end
  end
  return nil
end

-- Build recipe -> unlocking technology index
local unlock_techs = {}
for tname, t in pairs(prototypes.technology) do
  for _, eff in pairs(t.effects or {}) do
    if eff.type == "unlock-recipe" and eff.recipe then
      unlock_techs[eff.recipe] = unlock_techs[eff.recipe] or {}
      unlock_techs[eff.recipe][#unlock_techs[eff.recipe] + 1] = tname
    end
  end
end

-- Topological prerequisite chain for a technology
local function build_tech_chain(tname)
  local chain = {}
  local visited = {}
  local function dfs(name)
    if visited[name] then return end
    visited[name] = true
    local ft = force.technologies[name]
    if not ft or ft.researched then return end
    for pname, _ in pairs(ft.prerequisites or {}) do dfs(pname) end
    local entry = { name = name, researched = false }
    pcall(function()
      if ft.prototype.research_trigger then
        entry.trigger = MCP.S(ft.prototype.research_trigger, 8)
      else
        entry.unit_count = ft.research_unit_count
        local packs = {}
        for _, ing in pairs(ft.research_unit_ingredients or {}) do packs[#packs + 1] = ing.name end
        entry.packs = MCP.arr(packs)
      end
    end)
    chain[#chain + 1] = entry
  end
  dfs(tname)
  return chain
end

local out = {}
if target_tech then
  if not force.technologies[target_tech] then
    MCP.err("unknown technology '" .. tostring(target_tech) .. "'")
  end
  out.technology = target_tech
  out.already_researched = force.technologies[target_tech].researched == true
  out.tech_chain = MCP.arr(build_tech_chain(target_tech))
end

local REMOVED_2X_RECIPES = {
  ["filter-inserter"] = "Removed in Factorio 2.0/2.1: ALL inserters support native filters! Plan 'fast-inserter' (or 'inserter') and configure filters via ai_configure(filters=[...]).",
  ["stack-filter-inserter"] = "Removed in Factorio 2.0/2.1: plan 'bulk-inserter' with ai_configure(filters=[...]).",
  ["rocket-control-unit"] = "Removed in Factorio 2.0/2.1: 'rocket-part' now uses processing-unit + low-density-structure + rocket-fuel directly.",
}

if target then
  local root_rec = find_recipe_for(target)
  if not root_rec then
    local hint = REMOVED_2X_RECIPES[tostring(target)]
    if hint then
      MCP.err("no recipe found for '" .. tostring(target) .. "' — " .. hint)
    end
    MCP.err("no recipe found for '" .. tostring(target) .. "'")
  end

  -- Mutable copy of backpack to deduct already-owned intermediates/raws accurately
  local avail = {}
  for k, v in pairs(backpack) do avail[k] = v end

  local steps = {}
  local raw_needed = {}
  local raw_missing = {}
  local locked_recipes = {}
  local visiting = {}

  local function product_yield(rp, prod_name)
    for _, pr in pairs(rp.products or {}) do
      if pr.name == prod_name then
        return tonumber(pr.amount) or tonumber(pr.amount_max) or 1
      end
    end
    local p1 = rp.products and rp.products[1]
    return (p1 and (tonumber(p1.amount) or tonumber(p1.amount_max))) or 1
  end

  local function is_hand_craftable(rp)
    for _, c in ipairs(MCP.recipe_categories(rp)) do
      if c == "crafting" then return true end
    end
    return false
  end

  local function expand(item_name, need, depth)
    if need <= 0 then return end
    if depth > 0 then
      local have = avail[item_name] or 0
      if have >= need then
        avail[item_name] = have - need
        return
      elseif have > 0 then
        need = need - have
        avail[item_name] = 0
      end
    end
    local rp = (depth == 0) and root_rec or find_recipe_for(item_name)
    if not rp or depth >= 8 or visiting[rp.name] or not is_hand_craftable(rp) then
      raw_needed[item_name] = (raw_needed[item_name] or 0) + need
      local have = (depth == 0) and (avail[item_name] or 0) or 0
      if have >= need then
        avail[item_name] = have - need
      else
        if have > 0 then need = need - have; avail[item_name] = 0 end
        raw_missing[item_name] = (raw_missing[item_name] or 0) + need
      end
      return
    end
    local fr = force.recipes[rp.name]
    if fr and not fr.enabled then
      locked_recipes[rp.name] = unlock_techs[rp.name] or {}
    end
    local y = math.max(1, product_yield(rp, item_name))
    local crafts = math.ceil(need / y)
    visiting[rp.name] = true
    for _, ing in pairs(rp.ingredients or {}) do
      if ing.type == "item" then
        expand(ing.name, (ing.amount or 1) * crafts, depth + 1)
      else
        raw_needed[ing.name] = (raw_needed[ing.name] or 0) + (ing.amount or 1) * crafts
        raw_missing[ing.name] = (raw_missing[ing.name] or 0) + (ing.amount or 1) * crafts
      end
    end
    visiting[rp.name] = nil
    steps[#steps + 1] = {
      recipe = rp.name,
      crafts = crafts,
      produces = crafts * y,
      enabled = (fr and fr.enabled) == true,
      hand_craftable = is_hand_craftable(rp),
    }
  end

  expand(target, req_count, 0)

  local missing_tech_chain = {}
  local seen_t = {}
  for _, techs in pairs(locked_recipes) do
    for _, tn in ipairs(techs) do
      for _, entry in ipairs(build_tech_chain(tn)) do
        if not seen_t[entry.name] then
          seen_t[entry.name] = true
          missing_tech_chain[#missing_tech_chain + 1] = entry
        end
      end
    end
  end

  out.target = target
  out.recipe = root_rec.name
  out.count = req_count
  out.can_craft_now = (next(raw_missing) == nil) and (next(locked_recipes) == nil)
  out.steps = MCP.arr(steps)
  out.raw_needed = raw_needed
  out.missing_from_backpack = raw_missing
  out.locked_recipes = next(locked_recipes) and locked_recipes or nil
  if #missing_tech_chain > 0 and not out.tech_chain then
    out.tech_chain = MCP.arr(missing_tech_chain)
  end
end

return out
