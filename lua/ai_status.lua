-- ai_status: lightweight (~1.5KB) status reader for the AI Engineer Companion.
-- Avoids sending full 40KB ai_agent.lua on high-frequency status polling.
local agent_id = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if not rec or not rec.entity or not rec.entity.valid then
  return { active = false, agent_id = agent_id }
end
local c = rec.entity
if type(__factorio_mcp_sync_crafts) == "function" then
  pcall(__factorio_mcp_sync_crafts, agent_id)
end
local ws = { walking = false }
pcall(function()
  ws = { walking = c.walking_state.walking, direction = MCP.dir(c.walking_state.direction) }
end)
local ms = { mining = false }
pcall(function()
  ms = { mining = c.mining_state.mining, position = MCP.P(c.mining_state.position) }
end)
local bd, rd = 10, 10
pcall(function() bd = c.build_distance end)
pcall(function() rd = c.reach_distance end)
local hp, max_hp = 250, 250
pcall(function() hp = MCP.round(c.health, 1); max_hp = c.max_health end)
local q = {}
pcall(function()
  for _, item in ipairs(c.crafting_queue or {}) do
    q[#q + 1] = { recipe = item.recipe, count = item.count, prerequisite = item.prerequisite }
  end
end)
local hud = rec.hud or {}
local walks = storage and storage.__factorio_mcp_walks
local mines = storage and storage.__factorio_mcp_mines
local wj, mj = walks and walks[agent_id], mines and mines[agent_id]
local qsz = c.crafting_queue_size or 0
local jobs = {
  walking = wj ~= nil and wj.active == true,
  mining = mj ~= nil and mj.active == true,
  crafting = qsz > 0,
  crafting_queue_size = qsz,
}
local run_tps = MCP.agent_run_speed(c)
if jobs.walking then
  local p = c.position
  local rem_d = math.sqrt((wj.tx - p.x)^2 + (wj.ty - p.y)^2)
  jobs.walk = {
    target = { x = MCP.round(wj.tx, 2), y = MCP.round(wj.ty, 2) },
    distance = MCP.round(rem_d, 2),
    est_remaining_secs = MCP.est_walk_secs(rem_d, run_tps),
    wp_idx = wj.wp_idx or 1,
  }
end
if jobs.mining then
  jobs.mine = {
    target = mj.target_name,
    gained = mj.gained or 0,
    target_count = mj.target_count or 1,
    waiting_walk = mj.waiting_walk == true,
  }
end
local ainv = c.get_main_inventory()
local inv_slots = nil
local bp_warn = nil
pcall(function()
  if ainv and ainv.valid then
    local total = #ainv
    local free = ainv.count_empty_stacks()
    local used = math.max(0, total - free)
    local pct = (total > 0) and MCP.round((used / total) * 100, 1) or 0
    inv_slots = { used = used, free = free, total = total, used_pct = pct }
    if total > 0 and (free <= 10 or pct >= 85) then
      bp_warn = (free <= 2) and "backpack_critical_full" or "backpack_almost_full"
    end
  end
end)

local is_busy = jobs.walking or jobs.mining or jobs.crafting or ((hud.busy_until_tick or 0) > game.tick)
if is_busy or rec.last_active_tick == nil then
  rec.last_active_tick = game.tick
end
local idle_secs = is_busy and 0 or MCP.round(math.max(0, (game.tick - rec.last_active_tick) / 60), 1)

local pending_opts = nil
local action_nudge = nil
pcall(function()
  local pr = storage and storage.__factorio_mcp_pressure
  local fresh = pr and pr.tick and (game.tick - pr.tick) <= 54000
  local tasks = (fresh and type(pr.tasks) == "table" and #pr.tasks > 0) and pr.tasks or nil
  local has_p0_or_p1 = false
  if tasks then
    for i = 1, #tasks do
      if tasks[i].priority == "P0" or tasks[i].priority == "P1" then
        has_p0_or_p1 = true
        break
      end
    end
  end
  if (not is_busy) or has_p0_or_p1 then
    if tasks then
      local top = {}
      for i = 1, math.min(#tasks, 3) do top[#top + 1] = tasks[i] end
      pending_opts = MCP.arr(top)
      local t1 = top[1]
      local summary = string.format("[%s] %s: %s", tostring(t1.priority or "P1"), tostring(t1.category or "task"), tostring(t1.action or ""))
      if not is_busy and idle_secs >= 15 then
        action_nudge = string.format("IDLE ALERT (%.0fs idle): Stop waiting/sleeping! Execute top optimization now -> %s", idle_secs, summary)
      elseif not is_busy then
        action_nudge = "AI Engineer is idle — do NOT sleep; execute next optimization immediately -> " .. summary
      elseif t1.priority == "P0" then
        action_nudge = "CRITICAL factory issue active -> " .. summary
      end
    elseif not is_busy then
      if idle_secs >= 15 then
        action_nudge = string.format("IDLE ALERT (%.0fs idle): Stop waiting/sleeping! Call factory_snapshot() or factory_health_check() now and execute the next throughput/power/science optimization.", idle_secs)
      else
        action_nudge = "AI Engineer is idle — do NOT sit idle; call factory_snapshot() or factory_health_check() to pick up the next optimization."
      end
    end
  end
end)

return {
  active = true,
  agent_id = agent_id,
  name = rec.name or "AI 工程师",
  unit_number = c.unit_number,
  surface = c.surface.name,
  force = c.force.name,
  position = MCP.P(c.position),
  health = hp,
  max_health = max_hp,
  build_distance = MCP.round(bd, 2),
  reach_distance = MCP.round(rd, 2),
  run_speed_tiles_per_sec = run_tps,
  commute = MCP.commute_summary(rec, c, 0),
  walking_state = ws,
  mining_state = ms,
  crafting_queue_size = qsz,
  crafting_queue = MCP.arr(q),
  inventory = MCP.contents(ainv) or {},
  inventory_slots = inv_slots,
  backpack_warning = bp_warn,
  active_jobs = jobs,
  idle_seconds = idle_secs,
  action_nudge = action_nudge,
  pending_optimizations = pending_opts,
  hud = {
    state = hud.effective_state or hud.state or "idle",
    text = hud.text or "",
    auto_text = hud.auto_text or "",
    rendered = hud.last_rendered or "",
  },
}
