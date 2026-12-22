--#include _helmod
-- helmod_model: detailed tree of one model (blocks -> recipes, factories, modules, beacons, flows)
return HM.run(args, function()
  local m = HM.model(args)
  local root = HM.block(m, args.block_id)
  local opts = { with_flows = args.with_flows ~= false }
  local r = { id = m.id, owner = m.owner, time = m.time, time_unit = HM.time_label(m.time or 1) }
  r.root = HM.child(root, args.depth or 8, opts)
  pcall(function()
    local summary = {}
    local function add_map(tbl)
      for _, f in pairs(tbl or {}) do
        if (f.count or 0) > 0 then
          summary[#summary + 1] = { name = f.name, quality = (f.quality and f.quality ~= "normal") and f.quality or nil, count = MCP.round(f.count, 2) }
        end
      end
    end
    local sg = root.summary_global or {}
    add_map(sg.factories)
    add_map(sg.beacons)
    add_map(sg.modules)
    table.sort(summary, function(a, b) return a.count > b.count end)
    r.buildings_summary = MCP.arr(summary)
  end)
  r.note = "factory.count = machines needed (fractional, round up). amounts are per model time unit. power_w in watts."
  return r
end)
