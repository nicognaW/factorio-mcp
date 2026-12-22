-- Test fixture: builds a small deterministic base around the origin of nauvis.
-- Used by tests/test_integration.py (runs through Factorio.run, so `args`/MCP are available).
local s = game.surfaces.nauvis
local f = game.forces.player
local A = { { -40, -40 }, { 40, 40 } }
s.request_to_generate_chunks({ 0, 0 }, 3)
s.force_generate_chunk_requests()
-- clear the base area and the zones the tests build into (rolling stock first: rails under trains can't be removed)
for _, zone in pairs({ A, { { 150, 150 }, { 350, 350 } } }) do
  for _, e in pairs(s.find_entities_filtered({ area = zone, type = { "locomotive", "cargo-wagon", "fluid-wagon", "artillery-wagon" } })) do e.destroy() end
  for _, e in pairs(s.find_entities_filtered({ area = zone })) do
    if e.valid and e.type ~= "character" then e.destroy() end
  end
end
s.request_to_generate_chunks({ 250, 250 }, 4)
s.force_generate_chunk_requests()
local tiles = {}
for x = -40, 39 do for y = -40, 39 do tiles[#tiles + 1] = { name = "refined-concrete", position = { x, y } } end end
s.set_tiles(tiles)
f.research_all_technologies()
local function E(t) t.force = t.force or f t.raise_built = false local e = s.create_entity(t) if not e then error("could not create " .. t.name) end return e end
-- power: solar + accumulators + poles
for i = 0, 9 do E({ name = "solar-panel", position = { -30 + i * 3 + 1.5, -30 + 1.5 } }) end
for i = 0, 9 do E({ name = "solar-panel", position = { -30 + i * 3 + 1.5, -27 + 1.5 } }) end
for i = 0, 5 do E({ name = "substation", position = { -30 + i * 6 + 1, -24 + 1 } }) end
for x = -24, 20, 6 do E({ name = "substation", position = { x + 1, -2 + 1 } }) end
for x = -24, 20, 6 do E({ name = "substation", position = { x + 1, 10 + 1 } }) end
E({ name = "substation", position = { -30 + 1, -18 + 1 } })
E({ name = "substation", position = { -30 + 1, -12 + 1 } })
E({ name = "substation", position = { -30 + 1, -6 + 1 } })
E({ name = "substation", position = { -24 + 1, -6 + 1 } })
E({ name = "steam-engine", position = { 30.5, -30.5 } })
-- gear production line: chest -> inserter -> assembler -> inserter -> chest
local src = E({ name = "iron-chest", position = { 0.5, 0.5 } })
src.insert({ name = "iron-plate", count = 1600 })
E({ name = "fast-inserter", position = { 1.5, 0.5 }, direction = defines.direction.west })
local am = E({ name = "assembling-machine-2", position = { 3.5, 0.5 }, recipe = "iron-gear-wheel" })
E({ name = "fast-inserter", position = { 5.5, 0.5 }, direction = defines.direction.west })
E({ name = "iron-chest", position = { 6.5, 0.5 } })
local am2 = E({ name = "assembling-machine-3", position = { 3.5, 4.5 }, recipe = "electronic-circuit" })
am2.get_module_inventory().insert({ name = "speed-module", count = 2 })
-- belts with items
for x = -10, -3 do E({ name = "transport-belt", position = { x + 0.5, 6.5 }, direction = defines.direction.east }) end
E({ name = "small-lamp", position = { -12.5, 6.5 } })
-- logistics: roboport + storage chest
local rp = E({ name = "roboport", position = { -16, 16 } })
rp.insert({ name = "construction-robot", count = 10 })
rp.insert({ name = "logistic-robot", count = 5 })
local sc = E({ name = "storage-chest", position = { -12.5, 16.5 } })
sc.insert({ name = "copper-plate", count = 300 })
sc.insert({ name = "stone-brick", count = 50 })
E({ name = "substation", position = { -19, 13 } })
-- iron ore patch outside the concrete
for x = 50, 56 do for y = 0, 6 do s.create_entity({ name = "iron-ore", position = { x + 0.5, y + 0.5 }, amount = 1000 + x * 10 + y }) end end
for x = 50, 53 do for y = 20, 23 do s.create_entity({ name = "copper-ore", position = { x + 0.5, y + 0.5 }, amount = 500 }) end end
-- train stop + rails + locomotive
for x = -30, 30, 2 do E({ name = "straight-rail", position = { x + 1, 31 }, direction = defines.direction.east }) end
local stop = E({ name = "train-stop", position = { 5, 29 }, direction = defines.direction.east })
stop.backer_name = "MCP Test Stop"
local loco = E({ name = "locomotive", position = { -10, 31 }, direction = defines.direction.east })
local wagon = E({ name = "cargo-wagon", position = { -17, 31 }, direction = defines.direction.east })
wagon.insert({ name = "iron-plate", count = 100 })
-- a game blueprint record can't be created by script; tests check the empty shelf.
return { ok = true, assembler = am.unit_number, assembler3 = am2.unit_number, chest = src.unit_number, stop = stop.unit_number }
