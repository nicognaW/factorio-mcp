--#include _helmod
-- helmod_model: detailed tree of one model (blocks -> recipes, factories, modules, beacons, flows)
local m = HM.model(args)
local root = HM.block(m, args.block_id)
local opts = { with_flows = args.with_flows ~= false }
local r = { id = m.id, owner = m.owner, time = m.time, time_unit = HM.time_label(m.time or 1) }
r.root = HM.child(root, args.depth or 8, opts)
pcall(function()
  local summary = {}
  for _, f in pairs(root.summary_global and root.summary_global.factories or {}) do
    if (f.count or 0) > 0 then summary[#summary + 1] = { name = f.name, quality = f.quality, count = MCP.round(f.count, 2) } end
  end
  for _, f in pairs(root.summary_global and root.summary_global.beacons or {}) do
    if (f.count or 0) > 0 then summary[#summary + 1] = { name = f.name, quality = f.quality, count = MCP.round(f.count, 2) } end
  end
  for _, f in pairs(root.summary_global and root.summary_global.modules or {}) do
    if (f.count or 0) > 0 then summary[#summary + 1] = { name = f.name, quality = f.quality, count = MCP.round(f.count, 2) } end
  end
  table.sort(summary, function(a, b) return a.count > b.count end)
  r.buildings_summary = summary
end)
pcall(function() r.resources = HM.elements(m.resources) end)
r.note = "factory.count = machines needed (fractional, round up). amounts are per model time unit. power_w in watts."
return r
