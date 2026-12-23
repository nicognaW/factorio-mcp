-- Request a client-rendered screenshot.
local p = MCP.player(args)
if not p.connected then MCP.err("player " .. p.name .. " is not connected") end
local surf = args.surface and MCP.surface(args) or p.surface
local tx, ty = tonumber(args.x), tonumber(args.y)
if (tx == nil or ty == nil) and type(args.position) == "table" then
  tx = tonumber(args.position.x or args.position[1])
  ty = tonumber(args.position.y or args.position[2])
end
local pos = (tx ~= nil and ty ~= nil) and { x = tx, y = ty } or nil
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
