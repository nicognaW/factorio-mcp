-- bp_player: read-only export of the blueprint a player currently holds in the cursor.
local pl = MCP.player(args)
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
