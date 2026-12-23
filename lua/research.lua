-- research: force research state, queue, available technologies, or a single technology
local force = MCP.force(args)
local function ing(t)
  local out = {}
  for _, i in pairs(t.research_unit_ingredients) do out[#out + 1] = { name = i.name, amount = i.amount } end
  return MCP.arr(out)
end
if args.technology then
  local t = force.technologies[args.technology]
  if not t then
    local req = tostring(args.technology)
    local legacy_aliases = {
      ["advanced-electronics"] = { "advanced-circuit" },
      ["advanced-electronics-2"] = { "processing-unit" },
      ["battery-2"] = { "battery", "battery-mk2-equipment" },
      ["optics"] = { "lamp" },
      ["rocket-control-unit"] = { "processing-unit", "rocket-silo" },
    }
    local suggestions = {}
    local seen = {}
    local function add_sug(name)
      if name and force.technologies[name] and not seen[name] then
        seen[name] = true
        suggestions[#suggestions + 1] = name
      end
    end
    if legacy_aliases[req] then
      for _, cand in ipairs(legacy_aliases[req]) do add_sug(cand) end
    end
    local unlockers = {}
    for tname, tech in pairs(force.technologies) do
      for _, eff in pairs(tech.prototype.effects or {}) do
        if eff.type == "unlock-recipe" and eff.recipe == req then
          unlockers[#unlockers + 1] = tname
        end
      end
    end
    if #unlockers > 0 then
      table.sort(unlockers)
      MCP.err("unknown technology '" .. req .. "' (it is a recipe unlocked by technology: " .. table.concat(unlockers, ", ") .. ")")
    end
    local stem = req:gsub("%-%d+$", "")
    for tname, _ in pairs(force.technologies) do
      if #suggestions < 6 and (tname:find(stem, 1, true) or stem:find(tname, 1, true)) then
        add_sug(tname)
      end
    end
    if #suggestions > 0 then
      MCP.err("unknown technology '" .. req .. "' (Factorio 2.x did you mean: " .. table.concat(suggestions, ", ") .. "?)")
    end
    MCP.err("unknown technology '" .. req .. "' (use research_status without arguments to list available technologies, or recipe_info for recipes)")
  end
  local pre, suc, eff = {}, {}, {}
  for n, p in pairs(t.prerequisites) do pre[#pre + 1] = { name = n, researched = p.researched } end
  for n, _ in pairs(t.successors) do suc[#suc + 1] = n end
  for _, e in pairs(t.prototype.effects) do eff[#eff + 1] = MCP.S(e) end
  local r = { name = t.name, researched = t.researched, enabled = t.enabled, level = t.level, prerequisites = MCP.arr(pre), successors = MCP.arr(suc), effects = MCP.arr(eff) }
  pcall(function() r.unit_count = t.research_unit_count r.unit_time = t.research_unit_energy / 60 r.ingredients = ing(t) end)
  pcall(function() if t.prototype.research_trigger then r.research_trigger = MCP.S(t.prototype.research_trigger) end end)
  pcall(function() r.saved_progress = t.saved_progress end)
  return r
end
local r = { force = force.name }
local cr = force.current_research
r.current_research = cr and cr.name
r.research_progress = MCP.round(force.research_progress, 4)
if cr then
  pcall(function() r.current_ingredients = ing(cr) end)
  pcall(function()
    local surf = MCP.surface(args)
    if surf then
      local diag = MCP.diagnose_research_packs(surf, force)
      if diag then r.pack_diagnosis = diag end
    end
  end)
end
local queue = {}
for _, t in pairs(force.research_queue or {}) do queue[#queue + 1] = t.name end
r.queue = MCP.arr(queue)
local researched, available, total = 0, {}, 0
for name, t in pairs(force.technologies) do
  total = total + 1
  if t.researched then
    researched = researched + 1
  elseif t.enabled then
    local ok = true
    for _, p in pairs(t.prerequisites) do if not p.researched then ok = false break end end
    if ok then
      local a = { name = name }
      pcall(function() a.unit_count = t.research_unit_count a.ingredients = ing(t) end)
      pcall(function() if t.prototype.research_trigger then a.trigger = t.prototype.research_trigger.type end end)
      available[#available + 1] = a
    end
  end
end
table.sort(available, function(a, b) return a.name < b.name end)
local limit = args.limit or 100
local avail_out = available
if #available > limit then
  avail_out = {}
  for i = 1, limit do avail_out[i] = available[i] end
  r.available_truncated = true
end
r.researched_count = researched
r.technology_count = total
r.available_count = #available
r.available = MCP.arr(avail_out)
if args.list_researched then
  local l = {}
  for name, t in pairs(force.technologies) do if t.researched then l[#l + 1] = name end end
  table.sort(l)
  if #l > limit then
    local trimmed = {}
    for i = 1, limit do trimmed[i] = l[i] end
    r.researched_truncated = true
    l = trimmed
  end
  r.researched = MCP.arr(l)
end
return r
