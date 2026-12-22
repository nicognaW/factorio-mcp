-- bp_records: shared helpers to walk the blueprint library (game shelf or a player's shelf)
local function shelf_records(args)
  if (args.shelf or "game") == "game" then return game.blueprints, "game" end
  local pl = MCP.player(args)
  return pl.blueprints, "player:" .. pl.name
end
local function rec_info(rec, depth, max_depth, budget, q)
  if budget and budget.n >= budget.max then budget.truncated = true return nil end
  local label_str
  pcall(function() label_str = rec.label end)
  local self_match = (not q) or (label_str and string.find(string.lower(label_str), q, 1, true) ~= nil)
  local e = { type = rec.type }
  pcall(function() e.record_id = rec.record_id end)
  if label_str then e.label = label_str end
  pcall(function() local d = rec.blueprint_description if d and d ~= "" then e.description = d:sub(1, 300) end end)
  pcall(function() e.is_preview = rec.is_preview or nil end)
  pcall(function() if rec.type == "blueprint" then e.entity_count = rec.get_blueprint_entity_count() end end)
  pcall(function()
    local icons = rec.preview_icons or rec.default_icons
    if icons then local l = {} for _, i in pairs(icons) do l[#l + 1] = (i.signal and i.signal.name) or i.name end if #l > 0 then e.icons = l end end
  end)
  if rec.type == "blueprint-book" then
    local matched_children = {}
    pcall(function()
      e.contents_size = rec.contents_size
      if depth < max_depth then
        local keys = {}
        for idx, _ in pairs(rec.contents) do keys[#keys + 1] = idx end
        table.sort(keys)
        for _, idx in ipairs(keys) do
          if budget and budget.n >= budget.max then budget.truncated = true break end
          local child = rec.contents[idx]
          local ci = rec_info(child, depth + 1, max_depth, budget, self_match and nil or q)
          if ci then
            ci.index = idx
            matched_children[#matched_children + 1] = ci
          end
        end
        e.contents = MCP.arr(matched_children)
      end
    end)
    if q and not self_match and #matched_children == 0 then return nil end
  else
    if q and not self_match then return nil end
  end
  if budget then budget.n = budget.n + 1 end
  return e
end
-- path = {top_index, book_index, ...}
local function resolve(args)
  local recs, shelf = shelf_records(args)
  local path = args.path
  if not path or #path == 0 then MCP.err("path (list of indices) is required") end
  local cur = recs[path[1]]
  if not cur then MCP.err("no record at top-level index " .. tostring(path[1]) .. " in shelf " .. shelf) end
  for i = 2, #path do
    if cur.type ~= "blueprint-book" then MCP.err("path element " .. (i - 1) .. " is not a book") end
    local nxt = cur.contents[path[i]]
    if not nxt then MCP.err("no record at index " .. tostring(path[i]) .. " of book " .. tostring(cur.label)) end
    cur = nxt
  end
  return cur, shelf
end
