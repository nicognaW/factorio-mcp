-- Lightweight HUD state ping (~400 bytes) for code_mode / say() without resending full ai_agent.lua.
local aid = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[aid]
if not rec or not rec.entity or not rec.entity.valid then
  return { active = false, agent_id = aid }
end
if type(__factorio_mcp_hud_update) == "function" then
  local ok, snap = pcall(__factorio_mcp_hud_update, aid, args)
  if ok and snap then
    return { active = true, ok = true, agent_id = aid, hud = snap }
  end
end
return { active = true, ok = false, agent_id = aid }
