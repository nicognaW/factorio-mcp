--#include _bp_records
-- bp_library_list: list the in-game blueprint library (game shelf or a player's "my blueprints")
local recs, shelf = shelf_records(args)
local out = {}
local max_depth = args.depth or 3
for idx, rec in pairs(recs) do
  local q = args.query and string.lower(args.query)
  local e = rec_info(rec, 0, max_depth)
  e.index = idx
  if not q or (e.label and string.find(string.lower(e.label), q, 1, true)) or (rec.type == "blueprint-book") then
    out[#out + 1] = e
  end
end
table.sort(out, function(a, b) return a.index < b.index end)
return { shelf = shelf, count = #out, records = out, note = "use path = {index, book_index, ...} to export/build a record" }
