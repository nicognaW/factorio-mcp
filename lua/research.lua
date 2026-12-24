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
    local suggestions, unlockers = MCP.suggest_technology(force, req)
    if #unlockers > 0 then
      MCP.err("unknown technology '" .. req .. "' (it is a recipe unlocked by technology: " .. table.concat(unlockers, ", ") .. ")")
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
local raw_prog = force.research_progress or 0
r.current_research = cr and cr.name
r.research_progress = MCP.round(raw_prog, 4)
r.progress_percent = MCP.round(raw_prog * 100, 2)
r.hud_progress_percent = math.floor(raw_prog * 100)
if cr then
  pcall(function()
    if type(storage.__factorio_mcp_research_track) ~= "table" then
      storage.__factorio_mcp_research_track = {}
    end
    local tr = storage.__factorio_mcp_research_track[force.name]
    local now_tick = game.tick
    if not tr or tr.tech ~= cr.name or raw_prog + 1e-6 < (tr.progress or 0) then
      tr = {
        tech = cr.name,
        progress = raw_prog,
        tick = now_tick,
        last_change_tick = now_tick,
        rate_pct_per_min = 0,
      }
      storage.__factorio_mcp_research_track[force.name] = tr
    elseif raw_prog > (tr.progress or 0) + 1e-6 then
      local dt_min = math.max(1 / 60, (now_tick - (tr.last_change_tick or now_tick)) / 3600)
      tr.rate_pct_per_min = MCP.round(((raw_prog - tr.progress) * 100) / dt_min, 2)
      tr.progress = raw_prog
      tr.last_change_tick = now_tick
      tr.tick = now_tick
    else
      tr.tick = now_tick
    end
    r.stalled_seconds = MCP.round(math.max(0, (now_tick - (tr.last_change_tick or now_tick)) / 60), 1)
    r.progress_delta_per_min = tr.rate_pct_per_min or 0
  end)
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
if cr == nil and #available > 0 then
  r.action_nudge = string.format("IDLE LABS: No active research (%d technologies ready)! Queue research immediately via ai_research instead of idling.", #available)
elseif r.pack_diagnosis and type(r.pack_diagnosis.unproduced_missing_packs) == "table" and #r.pack_diagnosis.unproduced_missing_packs > 0 then
  r.action_nudge = "RESEARCH BLOCKED: " .. tostring(r.pack_diagnosis.hint or "missing science packs") .. " — act immediately instead of sleeping."
elseif cr ~= nil and (r.stalled_seconds or 0) >= 120 then
  r.action_nudge = string.format("RESEARCH STALLED: '%s' stuck at %.2f%% (HUD %d%%) for %.0fs with zero progress — fix science pack supply / upstream bottlenecks instead of sleeping!", cr.name, r.progress_percent or 0, r.hud_progress_percent or 0, r.stalled_seconds or 0)
elseif #queue < 2 and #available > 1 then
  r.action_nudge = "Research queue has <2 technologies — pre-queue your next milestone tech via ai_research so labs never stall."
end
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
