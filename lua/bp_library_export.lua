--#include _bp_records
-- bp_library_export: export one blueprint library record (by path) to a blueprint string
local rec, shelf = resolve(args)
local ok, s = pcall(function() return rec.export_record() end)
if not ok or not s or s == "" then
  MCP.err("could not export record (" .. tostring(s) .. "). Records of a player's personal library are only fully available while that player is connected; previews cannot be exported.")
end
return { shelf = shelf, type = rec.type, label = rec.label, blueprint_string = s }
