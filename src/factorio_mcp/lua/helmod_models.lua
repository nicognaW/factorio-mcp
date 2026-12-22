--#include _helmod
-- helmod_models: list Helmod production models (sheets)
local out = {}
for id, m in pairs(storage.models or {}) do
  local root = m.block_root or {}
  local e = { id = id, owner = m.owner, index = m.index, time = m.time, time_unit = HM.time_label(m.time or 1) }
  if m.share and m.share > 0 then e.share = m.share end
  local names = {}
  for _, c in pairs(HM.sorted_children(root)) do names[#names + 1] = (c.class == "Block" and "[block] " or "") .. tostring(c.name) end
  e.children = MCP.arr(names)
  e.blocks = table_size(m.blocks or {})
  e.products = HM.elements(root.products)
  e.ingredients = HM.elements(root.ingredients)
  e.power_w = MCP.round(root.power, 0)
  e.pollution = MCP.round(root.pollution, 4)
  pcall(function() e.buildings = root.summary and root.summary.building end)
  if args.owner == nil or args.owner == m.owner then out[#out + 1] = e end
end
table.sort(out, function(a, b) return (a.index or 0) < (b.index or 0) end)
return { helmod_version = script.active_mods["helmod"], count = #out, models = MCP.arr(out), note = "amounts are per model time unit (time=1: per second, 60: per minute, 3600: per hour)" }
