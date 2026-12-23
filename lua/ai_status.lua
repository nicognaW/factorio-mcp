-- ai_status: lightweight (~1.5KB) status reader for the AI Engineer Companion.
-- Avoids sending full 40KB ai_agent.lua on high-frequency status polling.
local agent_id = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if not rec or not rec.entity or not rec.entity.valid then
  return { active = false, agent_id = agent_id }
end
local c = rec.entity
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
  walking_state = ws,
  mining_state = ms,
  crafting_queue_size = c.crafting_queue_size or 0,
  crafting_queue = MCP.arr(q),
  inventory = MCP.contents(c.get_main_inventory()) or {},
  hud = {
    state = hud.effective_state or hud.state or "idle",
    text = hud.text or "",
    auto_text = hud.auto_text or "",
    rendered = hud.last_rendered or "",
  },
}
