-- Print message to game chat or a specific player.
local c = args.color
if args.player ~= nil then
  local p = MCP.player(args)
  p.print(args.message, { color = c })
else
  game.print(args.message, { color = c })
end
return { printed = true }
