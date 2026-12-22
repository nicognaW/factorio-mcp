-- Request a client-rendered screenshot.
local p = MCP.player(args)
if not p.connected then MCP.err("player " .. p.name .. " is not connected") end
local pos = (args.x ~= nil and args.y ~= nil) and { x = args.x, y = args.y } or nil
game.take_screenshot({
  player = p,
  by_player = p,
  surface = args.surface and MCP.surface(args) or nil,
  position = pos,
  resolution = { args.width, args.height },
  zoom = args.zoom,
  path = args.path,
  show_entity_info = args.show_entity_info,
  daytime = args.daytime,
  hide_clouds = true,
  force_render = true,
})
return { requested = args.path, player = p.name }
