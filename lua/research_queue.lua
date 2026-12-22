-- Manage a force's research queue.
local f = MCP.force(args)
if args.action == "add" then
  local t = f.technologies[args.technology or ""]
  if not t then MCP.err("unknown technology " .. tostring(args.technology)) end
  if t.researched then MCP.err(t.name .. " is already researched") end
  local ok = f.add_research(t)
  if not ok then MCP.err("could not queue " .. t.name .. " (disabled, missing prerequisites with queue off, or queue full)") end
elseif args.action == "cancel_current" then
  f.cancel_current_research()
elseif args.action == "clear_queue" then
  local cur = f.current_research
  f.research_queue = cur and { cur } or {}
else
  MCP.err("unknown action " .. tostring(args.action))
end
local q = {}
for _, t in pairs(f.research_queue or {}) do q[#q + 1] = t.name end
return { current_research = f.current_research and f.current_research.name, queue = MCP.arr(q) }
