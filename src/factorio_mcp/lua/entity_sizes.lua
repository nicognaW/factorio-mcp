-- entity_sizes: tile footprints of entity prototypes (for building blueprints offline)
local r = {}
for _, n in pairs(args.names or {}) do
  local p = prototypes.entity[n]
  if p then r[n] = { p.tile_width, p.tile_height } end
end
return r
