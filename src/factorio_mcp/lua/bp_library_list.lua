--#include _bp_records
-- bp_library_list: list the in-game blueprint library (game shelf or a player's "my blueprints")
local recs, shelf = shelf_records(args)
local out = {}
local max_depth = args.depth or 3
local q = args.query and string.lower(args.query) or nil
local budget = { n = 0, max = args.limit or 200, truncated = false }
local keys = {}
for idx, _ in pairs(recs) do keys[#keys + 1] = idx end
table.sort(keys)
for _, idx in ipairs(keys) do
  if budget.n >= budget.max then budget.truncated = true break end
  local e = rec_info(recs[idx], 0, max_depth, budget, q)
  if e then
    e.index = idx
    out[#out + 1] = e
  end
end
return {
  shelf = shelf,
  count = #out,
  truncated = budget.truncated or nil,
  records = MCP.arr(out),
  note = "use path = [index, book_index, ...] (1-based) to export/build a record",
}
