-- bp_inspect_ingame: import a blueprint string into a script inventory to validate it against
-- the loaded prototypes (mods!) and compute the real cost to build.
local text = args.text or (args.upload_key and MCP.take_upload(args.upload_key))
if not text then MCP.err("blueprint text missing") end
local inv = game.create_inventory(1)
local ok, res = pcall(function()
  local st = inv[1]
  local code = st.import_stack(text)
  local r = { import_code = code, import_ok = code ~= 1, import_had_errors = code == -1 }
  if code == 1 then return r end
  r.item = st.name
  r.label = st.label
  local unknown = {}
  for _, n in pairs(args.entity_names or {}) do if not prototypes.entity[n] then unknown[#unknown + 1] = n end end
  for _, n in pairs(args.tile_names or {}) do if not prototypes.tile[n] then unknown[#unknown + 1] = "tile:" .. n end end
  for _, n in pairs(args.recipe_names or {}) do if not prototypes.recipe[n] then unknown[#unknown + 1] = "recipe:" .. n end end
  r.unknown_prototypes = MCP.arr(unknown)
  if st.is_blueprint and st.is_blueprint_setup() then
    r.entity_count = st.get_blueprint_entity_count()
    local cost = {}
    pcall(function() for _, c in pairs(st.cost_to_build) do local k = c.name if c.quality and c.quality ~= "normal" then k = k .. "@" .. c.quality end cost[k] = (cost[k] or 0) + c.count end end)
    r.cost_to_build = cost
  end
  return r
end)
inv.destroy()
if not ok then error(res, 0) end
return res
