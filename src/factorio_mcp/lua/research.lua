-- research: force research state, queue, available technologies, or a single technology
local force = MCP.force(args)
local function ing(t)
  local out = {}
  for _, i in pairs(t.research_unit_ingredients) do out[#out + 1] = { name = i.name, amount = i.amount } end
  return out
end
if args.technology then
  local t = force.technologies[args.technology]
  if not t then MCP.err("unknown technology " .. args.technology) end
  local pre, suc, eff = {}, {}, {}
  for n, p in pairs(t.prerequisites) do pre[#pre + 1] = { name = n, researched = p.researched } end
  for n, _ in pairs(t.successors) do suc[#suc + 1] = n end
  for _, e in pairs(t.prototype.effects) do eff[#eff + 1] = MCP.S(e) end
  local r = { name = t.name, researched = t.researched, enabled = t.enabled, level = t.level, prerequisites = pre, successors = suc, effects = eff }
  pcall(function() r.unit_count = t.research_unit_count r.unit_time = t.research_unit_energy / 60 r.ingredients = ing(t) end)
  pcall(function() if t.prototype.research_trigger then r.research_trigger = MCP.S(t.prototype.research_trigger) end end)
  pcall(function() r.saved_progress = t.saved_progress end)
  return r
end
local r = { force = force.name }
local cr = force.current_research
r.current_research = cr and cr.name
r.research_progress = MCP.round(force.research_progress, 4)
r.queue = {}
for _, t in pairs(force.research_queue or {}) do r.queue[#r.queue + 1] = t.name end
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
r.researched_count = researched
r.technology_count = total
r.available = available
if args.list_researched then
  local l = {}
  for name, t in pairs(force.technologies) do if t.researched then l[#l + 1] = name end end
  table.sort(l)
  r.researched = l
end
return r
