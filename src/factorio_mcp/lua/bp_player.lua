-- bp_player: read the blueprint in a player's cursor, or hand a blueprint string to a player
local pl = MCP.player(args)
if args.give then
  local text = args.text or (args.upload_key and MCP.take_upload(args.upload_key))
  if not text then MCP.err("blueprint text missing") end
  local target, where
  if pl.connected and pl.cursor_stack and args.to_inventory ~= true and pl.clear_cursor() and not pl.cursor_stack.valid_for_read then
    target, where = pl.cursor_stack, "cursor"
  else
    where = "inventory"
    local inv = pl.get_main_inventory()
    if not inv then MCP.err("player has no main inventory (no character?)") end
    target = inv.find_empty_stack()
    if not target then MCP.err("player inventory is full") end
  end
  local code = target.import_stack(text)
  if code == 1 then MCP.err("import failed") end
  return { player = pl.name, placed_in = where, import_code = code, hint = "the player can now press the 'add to library' button to store it in their blueprint library" }
end
local cs = pl.cursor_stack
local holds = false
if cs and cs.valid_for_read then
  pcall(function() holds = cs.is_blueprint or cs.is_blueprint_book or cs.is_deconstruction_item or cs.is_upgrade_item end)
end
if holds then
  return { player = pl.name, source = "cursor_stack", item = cs.name, label = cs.label, blueprint_string = cs.export_stack() }
end
local rec = pl.cursor_record
if rec then
  if rec.is_preview then MCP.err("the held library record is only a preview and cannot be exported") end
  return { player = pl.name, source = "cursor_record", type = rec.type, label = rec.label, blueprint_string = rec.export_record() }
end
MCP.err("player " .. pl.name .. " is not holding a blueprint")
