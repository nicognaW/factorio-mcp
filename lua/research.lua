-- research: force research state, queue, available technologies, or single/batch technology details
local force = MCP.force(args)
local function ing(t)
  local out = {}
  for _, i in pairs(t.research_unit_ingredients) do out[#out + 1] = { name = i.name, amount = i.amount } end
  return MCP.arr(out)
end

local function inspect_one_tech(t)
  local pre, suc, eff = {}, {}, {}
  for n, p in pairs(t.prerequisites) do pre[#pre + 1] = { name = n, researched = p.researched } end
  table.sort(pre, function(a, b) return a.name < b.name end)
  for n, _ in pairs(t.successors) do suc[#suc + 1] = n end
  table.sort(suc)
  for _, e in pairs(t.prototype.effects) do eff[#eff + 1] = MCP.S(e) end
  local r = {
    name = t.name,
    researched = t.researched,
    enabled = t.enabled,
    level = t.level,
    prerequisites = MCP.arr(pre),
    successors = MCP.arr(suc),
    effects = MCP.arr(eff),
  }
  pcall(function()
    r.unit_count = t.research_unit_count
    r.unit_time = t.research_unit_energy / 60
    r.ingredients = ing(t)
  end)
  pcall(function()
    if t.prototype.research_trigger then
      r.research_trigger = MCP.S(t.prototype.research_trigger)
    end
  end)
  pcall(function() r.saved_progress = t.saved_progress end)

  -- Full transitive unresearched prerequisite chain, trigger blockers & exact required science packs
  local chain = {}
  local trigger_prereqs = {}
  local disabled_prereqs = {}
  local pack_set = {}
  local visited = {}
  local function record_packs(tech_obj)
    pcall(function()
      for _, it in pairs(tech_obj.research_unit_ingredients or {}) do
        if it and it.name then pack_set[it.name] = true end
      end
    end)
  end
  local function dfs(tname, depth)
    if depth > 40 or visited[tname] then return end
    local obj = force.technologies[tname]
    if not obj or obj.researched then return end
    visited[tname] = true
    local pnames = {}
    for pname, p in pairs(obj.prerequisites or {}) do
      if not p.researched then pnames[#pnames + 1] = pname end
    end
    table.sort(pnames)
    for i = 1, #pnames do dfs(pnames[i], depth + 1) end
    record_packs(obj)
    if tname ~= t.name then
      local entry = { name = tname, enabled = obj.enabled }
      local trig = nil
      pcall(function()
        if obj.prototype.research_trigger then trig = MCP.S(obj.prototype.research_trigger) end
      end)
      if trig then
        entry.research_trigger = trig
        trigger_prereqs[#trigger_prereqs + 1] = { name = tname, research_trigger = trig }
      else
        pcall(function()
          entry.unit_count = obj.research_unit_count
          entry.ingredients = ing(obj)
        end)
      end
      if not obj.enabled then
        disabled_prereqs[#disabled_prereqs + 1] = tname
      end
      chain[#chain + 1] = entry
    end
  end
  if not t.researched then
    dfs(t.name, 0)
  else
    record_packs(t)
  end
  local req_packs = {}
  for pk, _ in pairs(pack_set) do req_packs[#req_packs + 1] = pk end
  table.sort(req_packs)
  r.prerequisite_chain = MCP.arr(chain)
  r.required_science_packs = MCP.arr(req_packs)
  if #trigger_prereqs > 0 then
    r.trigger_prerequisites = MCP.arr(trigger_prereqs)
  end
  if #disabled_prereqs > 0 then
    r.disabled_prerequisites = MCP.arr(disabled_prereqs)
  end
  r.queueable_now = (not t.researched) and t.enabled and (r.research_trigger == nil) and (#trigger_prereqs == 0) and (#disabled_prereqs == 0)
  return r
end

local single_req = args.technology or args.tech
if single_req then
  local t = force.technologies[single_req]
  if not t then
    local req = tostring(single_req)
    local suggestions, unlockers = MCP.suggest_technology(force, req)
    if #unlockers > 0 then
      MCP.err("unknown technology '" .. req .. "' (it is a recipe unlocked by technology: " .. table.concat(unlockers, ", ") .. ")")
    end
    if #suggestions > 0 then
      MCP.err("unknown technology '" .. req .. "' (Factorio 2.x did you mean: " .. table.concat(suggestions, ", ") .. "?)")
    end
    MCP.err("unknown technology '" .. req .. "' (use research_status without arguments to list available technologies, or recipe_info for recipes)")
  end
  return inspect_one_tech(t)
end
if type(args.technologies) == "table" and #args.technologies > 0 then
  local results = {}
  local unknown = {}
  for i = 1, math.min(#args.technologies, 24) do
    local tn = tostring(args.technologies[i])
    local t = force.technologies[tn]
    if t then
      results[#results + 1] = inspect_one_tech(t)
    else
      local suggestions, unlockers = MCP.suggest_technology(force, tn)
      unknown[#unknown + 1] = {
        name = tn,
        suggestions = (#suggestions > 0) and MCP.arr(suggestions) or nil,
        unlocked_by = (#unlockers > 0) and MCP.arr(unlockers) or nil,
      }
    end
  end
  return {
    force = force.name,
    technologies = MCP.arr(results),
    unknown = (#unknown > 0) and MCP.arr(unknown) or nil,
  }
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

-- Fast summary-only mode (< 5ms): skips iterating all 200+ tech prototypes, prerequisites,
-- available science packs, and rocket progression. Uses a cached researched/total count
-- refreshed whenever current_research changes or every 30s (1800 ticks).
if args.summary_only == true then
  local researched, total = nil, nil
  local cur_name = cr and cr.name or ""
  pcall(function()
    if type(storage.__factorio_mcp_research_counts) ~= "table" then
      storage.__factorio_mcp_research_counts = {}
    end
    local rc = storage.__factorio_mcp_research_counts[force.name]
    if rc and rc.cur == cur_name and (game.tick - (rc.tick or 0)) < 1800 then
      researched = rc.researched
      total = rc.total
    else
      local r_cnt, t_cnt = 0, 0
      for _, t in pairs(force.technologies) do
        t_cnt = t_cnt + 1
        if t.researched then r_cnt = r_cnt + 1 end
      end
      researched, total = r_cnt, t_cnt
      storage.__factorio_mcp_research_counts[force.name] = {
        cur = cur_name,
        researched = r_cnt,
        total = t_cnt,
        tick = game.tick,
      }
    end
  end)
  r.researched_count = researched
  r.technology_count = total
  r.summary_only = true
  return r
end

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
pcall(function()
  if type(storage.__factorio_mcp_research_counts) ~= "table" then
    storage.__factorio_mcp_research_counts = {}
  end
  storage.__factorio_mcp_research_counts[force.name] = {
    cur = cr and cr.name or "",
    researched = researched,
    total = total,
    tick = game.tick,
  }
end)
r.available_count = #available
r.available = MCP.arr(avail_out)
local avail_pack_info = nil
local pack_ready_techs = {}
pcall(function()
  local surf = MCP.surface(args)
  if surf then
    avail_pack_info = MCP.available_science_packs(surf, force)
    if avail_pack_info and #avail_pack_info.names > 0 then
      r.available_packs = MCP.arr(avail_pack_info.names)
      pack_ready_techs = MCP.researchable_with_packs(force, avail_pack_info.present, cr and cr.name or nil, 8)
      r.pack_ready_count = #pack_ready_techs
      if #pack_ready_techs > 0 then
        r.researchable_with_current_packs = MCP.arr(pack_ready_techs)
      end
      -- Also flag every queued technology that requires science packs not yet produced or in labs
      local q_missing = {}
      for _, qt in pairs(force.research_queue or {}) do
        local miss = {}
        pcall(function()
          for _, qi in pairs(qt.research_unit_ingredients or {}) do
            if qi and qi.name and not avail_pack_info.present[qi.name] then
              miss[#miss + 1] = qi.name
            end
          end
        end)
        if #miss > 0 then
          table.sort(miss)
          q_missing[#q_missing + 1] = { technology = qt.name, missing_packs = MCP.arr(miss) }
        end
      end
      if #q_missing > 0 then
        r.queue_missing_packs = MCP.arr(q_missing)
      end
    end
  end
end)
local function format_queue_example(list)
  if type(list) ~= "table" then return nil end
  local pick = {}
  for i = 1, math.min(#list, 3) do
    local item = list[i]
    if type(item) == "table" and item.name then
      pick[#pick + 1] = "'" .. tostring(item.name) .. "'"
    end
  end
  if #pick == 0 then return nil end
  return string.format("ai_research(op='start', technologies=[%s], require_available_packs=true)", table.concat(pick, ", "))
end
local ready_cmd = format_queue_example(pack_ready_techs)
local next_pack_unlocks = nil
local rocket_prog = nil
pcall(function()
  local surf = MCP.surface(args)
  if surf then
    rocket_prog = MCP.rocket_progression(surf, force)
    if rocket_prog then r.rocket_progression = rocket_prog end
  end
end)
if cr == nil and #available > 0 and not ready_cmd then
  pcall(function()
    next_pack_unlocks = MCP.next_science_pack_unlocks(force, avail_pack_info and avail_pack_info.present or nil, available)
    if next_pack_unlocks then r.next_science_pack_unlocks = next_pack_unlocks end
  end)
end
if cr == nil and #available > 0 then
  local rocket_tail = (rocket_prog and rocket_prog.action_nudge) and (" | " .. rocket_prog.action_nudge) or ""
  if ready_cmd then
    r.action_nudge = string.format(
      "IDLE LABS: %d CURRENT-PACK technology(ies) can start IMMEDIATELY using science packs ALREADY in your factory (NOT waiting for new science packs; %d total unlocked techs) -> %s%s",
      #pack_ready_techs, #available, ready_cmd, rocket_tail
    )
  elseif next_pack_unlocks and next_pack_unlocks[1] then
    local np = next_pack_unlocks[1]
    r.action_nudge = string.format(
      "NEXT SCIENCE TIER NEEDED: All current-pack techs are done! Automate '%s' (unlocks %d ready techs, e.g. ai_research(op='start', technology='%s'))%s",
      tostring(np.pack),
      tonumber(np.unlocks_count) or 0,
      tostring((np.sample_techs and np.sample_techs[1]) or available[1].name),
      rocket_tail
    )
  else
    r.action_nudge = string.format("IDLE LABS: No active research (%d technologies ready)! Queue research immediately via ai_research(op='start', technology='%s').%s", #available, tostring(available[1].name), rocket_tail)
  end
elseif r.pack_diagnosis and type(r.pack_diagnosis.unproduced_missing_packs) == "table" and #r.pack_diagnosis.unproduced_missing_packs > 0 then
  local tail = ready_cmd and (" -> switch immediately via " .. ready_cmd) or " — act immediately instead of sleeping."
  r.action_nudge = "RESEARCH BLOCKED: " .. tostring(r.pack_diagnosis.hint or "missing science packs") .. tail
elseif r.pack_diagnosis and r.pack_diagnosis.lab_utilization_degraded == true then
  local alt_cmd = format_queue_example(r.pack_diagnosis.alternative_techs_without_bottleneck)
  if alt_cmd then
    r.action_nudge = "RESEARCH DEGRADED: " .. tostring(r.pack_diagnosis.hint or "most labs starved for science packs") .. " -> switch now via " .. alt_cmd .. " OR scale bottleneck pack!"
  else
    r.action_nudge = "RESEARCH DEGRADED: " .. tostring(r.pack_diagnosis.hint or "most labs starved for science packs") .. " — fix bottleneck science pack supply now!"
  end
elseif cr ~= nil and (r.stalled_seconds or 0) >= 120 then
  r.action_nudge = string.format("RESEARCH STALLED: '%s' stuck at %.2f%% (HUD %d%%) for %.0fs with zero progress — fix science pack supply / upstream bottlenecks instead of sleeping!", cr.name, r.progress_percent or 0, r.hud_progress_percent or 0, r.stalled_seconds or 0)
elseif #queue < 2 and #available > 1 then
  local next_hint = ready_cmd and (" -> e.g. " .. ready_cmd:gsub("op='start'", "op='queue'")) or " via ai_research(op='queue', technologies=[...])"
  r.action_nudge = "Research queue has <2 technologies — pre-queue your next milestone tech" .. next_hint .. " so labs never stall."
end
if args.list_researched then
  local l = {}
  for name, t in pairs(force.technologies) do if t.researched then l[#l + 1] = name end end
  table.sort(l)
  local rlim = math.max(limit, 500)
  if #l > rlim then
    local trimmed = {}
    for i = 1, rlim do trimmed[i] = l[i] end
    r.researched_truncated = true
    l = trimmed
  end
  r.researched = MCP.arr(l)
end
return r
