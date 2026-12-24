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

local is_busy = jobs.walking or jobs.mining or jobs.crafting or (hud.state == "walking") or ((hud.busy_until_tick or 0) > game.tick)
if is_busy or rec.last_active_tick == nil then
  rec.last_active_tick = game.tick
end
local idle_secs = is_busy and 0 or MCP.round(math.max(0, (game.tick - rec.last_active_tick) / 60), 1)
-- Brief 2s grace window after a walk/build step finishes so normal inter-step ticks never flash false "idle" alarms
local truly_idle = (not is_busy) and (idle_secs >= 2.0)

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
  if truly_idle or has_p0_or_p1 then
    if tasks then
      local top = {}
      for i = 1, math.min(#tasks, 3) do top[#top + 1] = tasks[i] end
      pending_opts = MCP.arr(top)
      local t1 = top[1]
      local summary = string.format("[%s] %s: %s", tostring(t1.priority or "P1"), tostring(t1.category or "task"), tostring(t1.action or ""))
      if truly_idle and idle_secs >= 15 then
        action_nudge = string.format("IDLE ALERT (%.0fs idle): Stop waiting/sleeping! Execute top optimization now -> %s", idle_secs, summary)
      elseif truly_idle then
        action_nudge = "AI Engineer is idle — do NOT sleep; execute next optimization immediately -> " .. summary
      elseif t1.priority == "P0" then
        action_nudge = "CRITICAL factory issue active -> " .. summary
      end
    elseif truly_idle then
      if idle_secs >= 15 then
        action_nudge = string.format("IDLE ALERT (%.0fs idle): Stop waiting/sleeping! Call factory_snapshot() or factory_health_check() now and execute the next throughput/power/science optimization.", idle_secs)
      else
        action_nudge = "AI Engineer is idle — do NOT sit idle; call factory_snapshot() or factory_health_check() to pick up the next optimization."
      end
    end
  end
end)

-- Fair-play check for own-force character corpses on this surface (so stranded loot is never forgotten!)
local corpses_out = nil
pcall(function()
  local s = c.surface
  local f = c.force
  local list = s.find_entities_filtered({ type = "character-corpse" })
  local found = {}
  local cp = c.position
  for _, co in ipairs(list) do
    if co.valid and MCP.is_charted(s, f, co.position.x, co.position.y) then
      local inv = co.get_inventory(defines.inventory.character_corpse)
      local contents = inv and inv.valid and MCP.contents(inv) or {}
      local total_items = 0
      local pairs_list = {}
      for iname, cnt in pairs(contents) do
        total_items = total_items + (tonumber(cnt) or 0)
        pairs_list[#pairs_list + 1] = { name = iname, count = cnt }
      end
      if total_items > 0 then
        table.sort(pairs_list, function(a, b) return a.count > b.count end)
        local top = {}
        for i = 1, math.min(#pairs_list, 6) do top[pairs_list[i].name] = pairs_list[i].count end
        local d = math.sqrt((co.position.x - cp.x)^2 + (co.position.y - cp.y)^2)
        local near_en_d = nil
        local ens = s.find_entities_filtered({
          position = co.position,
          radius = 40,
          force = "enemy",
          type = { "unit-spawner", "turret", "unit" },
        })
        for _, en in ipairs(ens) do
          if en.valid and MCP.can_see(s, f, en) then
            local ed = math.sqrt((en.position.x - co.position.x)^2 + (en.position.y - co.position.y)^2)
            if near_en_d == nil or ed < near_en_d then near_en_d = ed end
          end
        end
        found[#found + 1] = {
          position = MCP.P(co.position),
          distance = MCP.round(d, 1),
          est_walk_secs = MCP.est_walk_secs(d, run_tps),
          item_count = total_items,
          top_items = top,
          nearest_enemy_distance = near_en_d and MCP.round(near_en_d, 1) or nil,
          safe_to_recover = (near_en_d == nil or near_en_d >= 32.0),
        }
      end
    end
  end
  if #found > 0 then
    table.sort(found, function(a, b) return a.distance < b.distance end)
    corpses_out = MCP.arr(found)
  end
end)

local inv_contents = MCP.contents(ainv) or {}
-- Lightweight backpack audit: flag raw ore/wood hoarding (>= 3 stacks) and low building staples
-- (< 25% of 1 stack) so the agent dumps raw clutter and bulk-restocks full stacks in ONE mall trip.
local backpack_audit = nil
pcall(function()
  local raw_clutter = {}
  local raw_names = { "iron-ore", "copper-ore", "stone", "wood" }
  for i = 1, #raw_names do
    local rn = raw_names[i]
    local cnt = inv_contents[rn] or 0
    if cnt > 0 then
      local ip = prototypes.item and prototypes.item[rn]
      local ss = (ip and ip.stack_size and ip.stack_size > 0) and ip.stack_size or 50
      local stacks = cnt / ss
      if stacks >= 3.0 then
        raw_clutter[#raw_clutter + 1] = { name = rn, count = cnt, stacks = MCP.round(stacks, 1) }
      end
    end
  end
  local staple_names = {
    "transport-belt", "fast-transport-belt", "underground-belt", "fast-underground-belt",
    "splitter", "fast-splitter", "inserter", "fast-inserter", "long-handed-inserter",
    "medium-electric-pole", "small-electric-pole", "pipe", "pipe-to-ground",
  }
  local low_staples = {}
  local bulk_fetch = {}
  for i = 1, #staple_names do
    local sn = staple_names[i]
    local cnt = inv_contents[sn] or 0
    if cnt > 0 then
      local ip = prototypes.item and prototypes.item[sn]
      local ss = (ip and ip.stack_size and ip.stack_size > 0) and ip.stack_size or 50
      local low_thresh = math.max(8, math.floor(ss * 0.25))
      if cnt < low_thresh then
        local target_cnt = (sn == "transport-belt" or sn == "fast-transport-belt") and (ss * 2) or ss
        low_staples[#low_staples + 1] = { name = sn, count = cnt, stack_size = ss, suggested_total = target_cnt }
        bulk_fetch[sn] = target_cnt
      end
    end
  end
  if #raw_clutter > 0 or #low_staples > 0 then
    backpack_audit = {
      raw_clutter = (#raw_clutter > 0) and MCP.arr(raw_clutter) or nil,
      low_staples = (#low_staples > 0) and MCP.arr(low_staples) or nil,
      suggested_bulk_fetch = next(bulk_fetch) and bulk_fetch or nil,
      hint = (#raw_clutter > 0 and #low_staples > 0)
        and "Dump hoarded raw ore/wood into furnaces or chests AND bulk-restock low building staples in full stacks via ai_fetch_items(items=suggested_bulk_fetch, round_to_stacks=true)."
        or ((#raw_clutter > 0)
          and "Dump hoarded raw ore/wood into furnaces or chests to free backpack slots."
          or "Restock low building staples in full stacks in ONE mall trip via ai_fetch_items(items=suggested_bulk_fetch, round_to_stacks=true) instead of frequent tiny trips."),
    }
  end
end)

local under_attack = false
local under_attack_info = nil
pcall(function()
  local ua_tick = rec.under_attack_tick
  if ua_tick and (game.tick - ua_tick) <= 600 and hp < max_hp then
    under_attack = true
    local att = rec.last_attacker
    local rpos = nil
    if att and att.position then
      local p = c.position
      local rdx, rdy = p.x - att.position.x, p.y - att.position.y
      local rlen = math.sqrt(rdx * rdx + rdy * rdy)
      if rlen > 0.1 then
        rpos = {
          x = MCP.round(p.x + (rdx / rlen) * 24.0, 1),
          y = MCP.round(p.y + (rdy / rlen) * 24.0, 1),
        }
      end
    end
    under_attack_info = {
      seconds_ago = MCP.round((game.tick - ua_tick) / 60, 1),
      last_damage = rec.last_damage_taken,
      evading = rec.combat_evade ~= nil,
      attacker = att,
      retreat_position = rpos,
    }
    local retreat_hint = rpos and string.format("Walk to safe retreat_position (%.1f, %.1f) immediately!", rpos.x, rpos.y)
      or "Retreat toward turret cover / base spawn immediately!"
    action_nudge = string.format(
      "CRITICAL [P0] AI ENGINEER UNDER ATTACK (hp %.0f/%.0f)! %s",
      hp, max_hp, retreat_hint
    )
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
  under_attack = under_attack,
  combat_alert = under_attack_info,
  build_distance = MCP.round(bd, 2),
  reach_distance = MCP.round(rd, 2),
  run_speed_tiles_per_sec = run_tps,
  commute = MCP.commute_summary(rec, c, 0),
  walking_state = ws,
  mining_state = ms,
  crafting_queue_size = qsz,
  crafting_queue = MCP.arr(q),
  inventory = inv_contents,
  inventory_slots = inv_slots,
  backpack_warning = bp_warn,
  backpack_audit = backpack_audit,
  equipment = MCP.read_agent_equipment(c),
  active_jobs = jobs,
  corpses = corpses_out,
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
