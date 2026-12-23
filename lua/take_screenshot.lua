-- Request a client-rendered screenshot.
local p = MCP.player(args)
if not p.connected then MCP.err("player " .. p.name .. " is not connected") end
local surf = args.surface and MCP.surface(args) or p.surface
local pos = (args.x ~= nil and args.y ~= nil) and { x = args.x, y = args.y } or nil
local daytime = args.daytime
if args._fair_play then
  if pos and not MCP.is_charted(surf, p.force, pos.x, pos.y) then
    MCP.err("target coordinates are in unexplored territory (fair-play mode)")
  end
  -- Do not override night into noon in fair-play mode.
  daytime = nil
end
game.take_screenshot({
  player = p,
  by_player = p,
  surface = args.surface and surf or nil,
  position = pos,
  resolution = { args.width, args.height },
  zoom = args.zoom,
  path = args.path,
  show_entity_info = args.show_entity_info,
  daytime = daytime,
  hide_clouds = not args._fair_play,
  force_render = true,
})
return { requested = args.path, player = p.name }
