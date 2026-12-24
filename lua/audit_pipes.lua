-- audit_pipes: 1-tick read-only fluid-segment topology, safe pipe-to-ground compression planner,
-- and fluid-port / disconnect diagnostics (strictly zero-cheat & charted own-force only; Factorio 2.0 + 2.1).
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local area = MCP.area(args)

local min_run_len = math.max(3, math.min(11, math.floor(tonumber(args.min_run_length) or 3)))
local sample_limit = math.max(1, math.min(100, math.floor(tonumber(args.sample_limit) or 24)))

local MAX_PIPES = 4000
local function tkey(tx, ty) return tx * 100000 + ty end

local DIR_VEC = {
  [defines.direction.north] = { 0, -1 },
  [defines.direction.east] = { 1, 0 },
  [defines.direction.south] = { 0, 1 },
  [defines.direction.west] = { -1, 0 },
}

-- Helper: Factorio 2.0 + 2.1 compatible fluidbox count / fluid / capacity / filter readers
local function entity_fluid_count(e)
  local n = 0
  pcall(function() n = e.fluids_count or 0 end)
  if n == 0 then
    pcall(function()
      local fb = e.fluidbox
      if fb then n = #fb end
    end)
  end
  return n
end

local function entity_get_fluid(e, idx)
  local f = nil
  local ok = pcall(function() f = e.get_fluid(idx) end)
  if not ok then
    pcall(function() f = e.fluidbox[idx] end)
  end
  return f
end

local function entity_get_capacity(e, idx)
  local cap = 0
  local ok = pcall(function() cap = e.get_fluid_capacity(idx) or 0 end)
  if not ok or cap == 0 then
    pcall(function() cap = e.fluidbox.get_capacity(idx) or 0 end)
  end
  return cap
end

local function entity_get_filter_name(e, idx)
  local fn = nil
  pcall(function()
    local fl = e.fluidbox and e.fluidbox.get_filter(idx)
    if fl and fl.name then fn = fl.name end
  end)
  return fn
end

-- Exact world-space normal pipe ports for any fluid-bearing entity (Factorio 2.0 + 2.1)
local function normal_pipe_ports(e)
  local ports = {}
  pcall(function()
    local ep = e.position
    local ed = math.floor((e.direction or 0) / 4) * 4 % 16
    local didx = math.floor(ed / 4) + 1
    local mir = false
    pcall(function() mir = e.mirroring == true end)
    local fb_protos = e.prototype and e.prototype.fluidbox_prototypes
    if not fb_protos then return end
    for _, fbp in ipairs(fb_protos) do
      if fbp.pipe_connections then
        for _, pc in ipairs(fbp.pipe_connections) do
          if pc.connection_type == nil or pc.connection_type == "normal" then
            local rel = nil
            if pc.positions and pc.positions[didx] then
              rel = pc.positions[didx]
            elseif pc.position then
              local px, py = pc.position.x or 0, pc.position.y or 0
              if ed == 0 then rel = { x = px, y = py }
              elseif ed == 4 then rel = { x = -py, y = px }
              elseif ed == 8 then rel = { x = -px, y = -py }
              else rel = { x = py, y = -px } end
            end
            if rel then
              local rx, ry = rel.x or 0, rel.y or 0
              local out_dir = ((pc.direction or 0) + ed) % 16
              if mir then
                if ed == 0 or ed == 8 then
                  rx = -rx
                  if out_dir == 4 then out_dir = 12 elseif out_dir == 12 then out_dir = 4 end
                else
                  ry = -ry
                  if out_dir == 0 then out_dir = 8 elseif out_dir == 8 then out_dir = 0 end
                end
              end
              local dv = DIR_VEC[out_dir]
              if dv then
                ports[#ports + 1] = {
                  tx = math.floor(ep.x + rx + dv[1]),
                  ty = math.floor(ep.y + ry + dv[2]),
                  out_dir = out_dir,
                }
              end
            end
          end
        end
      end
    end
  end)
  return ports
end

local function mark_side(pinfo, dir_from_pipe)
  if dir_from_pipe == defines.direction.north then pinfo.conn_n = true
  elseif dir_from_pipe == defines.direction.south then pinfo.conn_s = true
  elseif dir_from_pipe == defines.direction.east then pinfo.conn_e = true
  elseif dir_from_pipe == defines.direction.west then pinfo.conn_w = true end
end

local pipe_flt = { force = force, type = { "pipe", "pipe-to-ground" } }
if area then pipe_flt.area = area end
local raw_pipes = surface.find_entities_filtered(pipe_flt)

local surface_pipes = {}
local ug_pipes = {}
local pipe_by_tile = {}
local scanned_pipes = 0

for i = 1, #raw_pipes do
  if scanned_pipes >= MAX_PIPES then break end
  local e = raw_pipes[i]
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    scanned_pipes = scanned_pipes + 1
    if e.type == "pipe" then
      local tx, ty = math.floor(e.position.x), math.floor(e.position.y)
      local info = {
        e = e,
        tx = tx,
        ty = ty,
        name = e.name,
        unit_number = e.unit_number,
        seg_id = nil,
        fluid_name = nil,
        conn_n = false,
        conn_s = false,
        conn_e = false,
        conn_w = false,
        degree = 0,
        non_pipe_neighbors = 0,
      }
      surface_pipes[#surface_pipes + 1] = info
      pipe_by_tile[tkey(tx, ty)] = info
    else
      ug_pipes[#ug_pipes + 1] = e
    end
  end
end

-- Collect fluid tanks, pumps, and machines in the same region
local mach_types = {
  "storage-tank", "pump", "offshore-pump",
  "boiler", "generator", "assembling-machine", "furnace",
  "mining-drill", "fluid-turret", "reactor", "thruster",
  "fusion-generator", "fusion-reactor",
}
local mach_flt = { force = force, type = mach_types }
if area then
  mach_flt.area = { { area[1][1] - 4, area[1][2] - 4 }, { area[2][1] + 4, area[2][2] + 4 } }
end
local raw_machs = {}
pcall(function() raw_machs = surface.find_entities_filtered(mach_flt) end)

local fluid_machines = {}
local tanks_and_pumps = {}
for i = 1, #raw_machs do
  local e = raw_machs[i]
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    if entity_fluid_count(e) > 0 then
      if e.type == "storage-tank" or e.type == "pump" or e.type == "offshore-pump" then
        tanks_and_pumps[#tanks_and_pumps + 1] = e
      else
        fluid_machines[#fluid_machines + 1] = e
      end
    end
  end
end

-- Helper: record fluid-segment membership & bounds
local seg_map = {}
local seg_list = {}
local overextended = {}
local overextended_seen = {}

local function get_seg(sid)
  if sid == nil then return nil end
  local s = seg_map[sid]
  if not s then
    s = {
      segment_id = sid,
      fluid_name = nil,
      fluid_amount = 0,
      fluid_capacity = 0,
      pipe_count = 0,
      underground_count = 0,
      tank_count = 0,
      pump_count = 0,
      machine_count = 0,
      overextended = false,
      min_x = math.huge, min_y = math.huge, max_x = -math.huge, max_y = -math.huge,
      connected_machines = {},
      seen_machines = {},
      junctions = {},
    }
    seg_map[sid] = s
    seg_list[#seg_list + 1] = s
  end
  return s
end

local function touch_bounds(s, pos)
  if not s or not pos then return end
  if pos.x < s.min_x then s.min_x = pos.x end
  if pos.y < s.min_y then s.min_y = pos.y end
  if pos.x > s.max_x then s.max_x = pos.x end
  if pos.y > s.max_y then s.max_y = pos.y end
end

local function record_entity_fluidboxes(e, role)
  local first_sid, first_fluid = nil, nil
  pcall(function()
    local n = entity_fluid_count(e)
    local is_overext = (defines.entity_status.pipeline_overextended ~= nil and e.status == defines.entity_status.pipeline_overextended)
    if is_overext and e.unit_number and not overextended_seen[e.unit_number] then
      overextended_seen[e.unit_number] = true
      if #overextended < sample_limit then
        overextended[#overextended + 1] = {
          name = e.name, type = e.type, unit_number = e.unit_number,
          position = MCP.P(e.position),
          hint = "Pipeline exceeds Factorio 2.x 320x320 fluid-segment extent; insert a pump to split the segment.",
        }
      end
    end
    for idx = 1, n do
      local sid = nil
      pcall(function() sid = e.get_fluid_segment_id(idx) end)
      local f = entity_get_fluid(e, idx)
      local fname = (f and f.name) or entity_get_filter_name(e, idx)
      if not first_sid and sid then first_sid = sid end
      if not first_fluid and fname then first_fluid = fname end
      if sid then
        local s = get_seg(sid)
        touch_bounds(s, e.position)
        if fname and not s.fluid_name then s.fluid_name = fname end
        if f and f.amount then s.fluid_amount = s.fluid_amount + f.amount end
        local cap = entity_get_capacity(e, idx)
        if cap > 0 then s.fluid_capacity = s.fluid_capacity + cap end
        if is_overext then s.overextended = true end
        if role == "pipe" then
          s.pipe_count = s.pipe_count + 1
        elseif role == "underground" then
          s.underground_count = s.underground_count + 1
        elseif role == "tank" then
          s.tank_count = s.tank_count + 1
        elseif role == "pump" then
          s.pump_count = s.pump_count + 1
        end
        if role == "tank" or role == "pump" or role == "machine" then
          local uk = e.unit_number or (e.name .. ":" .. tostring(e.position.x) .. ":" .. tostring(e.position.y))
          if not s.seen_machines[uk] then
            s.seen_machines[uk] = true
            if role == "machine" then s.machine_count = s.machine_count + 1 end
            if #s.connected_machines < 24 then
              s.connected_machines[#s.connected_machines + 1] = {
                name = e.name,
                type = e.type,
                unit_number = e.unit_number,
                position = MCP.P(e.position),
                status = MCP.status_name(e),
                fluid = fname,
              }
            end
          end
        end
      end
    end
  end)
  return first_sid, first_fluid
end

-- 1) Record segment membership for all surface pipes first
for i = 1, #surface_pipes do
  local p = surface_pipes[i]
  local sid, fname = record_entity_fluidboxes(p.e, "pipe")
  p.seg_id = sid
  p.fluid_name = fname
end

-- 2) Compute exact O(1) cardinal connections for every surface pipe:
--    (a) Adjacent surface pipes on the same fluid segment
for i = 1, #surface_pipes do
  local p = surface_pipes[i]
  local function check_adj(dx, dy, dir)
    local nb = pipe_by_tile[tkey(p.tx + dx, p.ty + dy)]
    if nb and (p.seg_id == nil or nb.seg_id == nil or p.seg_id == nb.seg_id) then
      mark_side(p, dir)
    end
  end
  check_adj(0, -1, defines.direction.north)
  check_adj(0, 1, defines.direction.south)
  check_adj(1, 0, defines.direction.east)
  check_adj(-1, 0, defines.direction.west)
end

--    (b) Process underground pipes: segment membership, port connection to adjacent surface pipe,
--        plus unpaired & misoriented-hood diagnostics
local unpaired_undergrounds = {}
local unpaired_total = 0
local misoriented_hoods = {}
local misoriented_total = 0
local ug_issue_tiles = {}

for i = 1, #ug_pipes do
  local ug = ug_pipes[i]
  local ug_sid = record_entity_fluidboxes(ug, "underground")
  local _, base_norm, _ = MCP.underground_pipe_proto_info(ug.prototype)
  local surf_dir = ((ug.direction or 0) + base_norm) % 16
  local dv = DIR_VEC[surf_dir]
  if dv then
    local ux, uy = math.floor(ug.position.x), math.floor(ug.position.y)
    local adj = pipe_by_tile[tkey(ux + dv[1], uy + dv[2])]
    if adj and (ug_sid == nil or adj.seg_id == nil or ug_sid == adj.seg_id) then
      mark_side(adj, (surf_dir + 8) % 16)
      adj.non_pipe_neighbors = adj.non_pipe_neighbors + 1
    end
  end
  local diag = MCP.inspect_underground_pipe(surface, force, ug)
  if diag then
    if not diag.paired then
      unpaired_total = unpaired_total + 1
      ug_issue_tiles[tkey(math.floor(ug.position.x), math.floor(ug.position.y))] = true
      if #unpaired_undergrounds < sample_limit then
        unpaired_undergrounds[#unpaired_undergrounds + 1] = {
          name = ug.name,
          unit_number = ug.unit_number,
          position = MCP.P(ug.position),
          direction = MCP.dir(ug.direction),
          surface_direction = diag.surface_direction,
          underground_direction = diag.underground_direction,
          max_underground_distance = diag.max_underground_distance,
          fluid_segment_id = diag.fluid_segment_id,
          warning = diag.warning or "underground_not_paired",
          nearby_unpaired_pipe = diag.nearby_unpaired_pipe,
          hint = diag.hint or "Unpaired pipe-to-ground; place a facing partner within max_underground_distance (10 tiles, <= 9 gap tiles).",
        }
      end
    end
    if diag.blocked_adjacent_ports and #diag.blocked_adjacent_ports > 0 then
      misoriented_total = misoriented_total + 1
      ug_issue_tiles[tkey(math.floor(ug.position.x), math.floor(ug.position.y))] = true
      if #misoriented_hoods < sample_limit then
        misoriented_hoods[#misoriented_hoods + 1] = {
          name = ug.name,
          unit_number = ug.unit_number,
          position = MCP.P(ug.position),
          direction = MCP.dir(ug.direction),
          surface_direction = diag.surface_direction,
          underground_direction = diag.underground_direction,
          blocked_adjacent_ports = diag.blocked_adjacent_ports,
          hint = diag.hint,
        }
      end
    end
  end
end

--    (c) Process tanks, pumps, and fluid machines: segment membership + mark adjacent surface pipe ports
for i = 1, #tanks_and_pumps do
  local e = tanks_and_pumps[i]
  record_entity_fluidboxes(e, (e.type == "storage-tank") and "tank" or "pump")
  for _, pt in ipairs(normal_pipe_ports(e)) do
    local adj = pipe_by_tile[tkey(pt.tx, pt.ty)]
    if adj then
      mark_side(adj, (pt.out_dir + 8) % 16)
      adj.non_pipe_neighbors = adj.non_pipe_neighbors + 1
    end
  end
end

local FLUID_STARVED_ST = {
  [defines.entity_status.no_input_fluid] = true,
  [defines.entity_status.fluid_ingredient_shortage] = true,
  [defines.entity_status.low_input_fluid] = true,
  [defines.entity_status.missing_required_fluid] = true,
}
local disconnected_machines = {}
local disconnected_machines_total = 0

for i = 1, #fluid_machines do
  local m = fluid_machines[i]
  record_entity_fluidboxes(m, "machine")
  for _, pt in ipairs(normal_pipe_ports(m)) do
    local adj = pipe_by_tile[tkey(pt.tx, pt.ty)]
    if adj then
      mark_side(adj, (pt.out_dir + 8) % 16)
      adj.non_pipe_neighbors = adj.non_pipe_neighbors + 1
    end
  end
  local st = m.status
  if st ~= nil and FLUID_STARVED_ST[st] then
    local _, fdiag = MCP.read_fluids(surface, force, m, true)
    if fdiag then
      disconnected_machines_total = disconnected_machines_total + 1
      if #disconnected_machines < sample_limit then
        disconnected_machines[#disconnected_machines + 1] = {
          name = m.name,
          type = m.type,
          unit_number = m.unit_number,
          position = MCP.P(m.position),
          direction = MCP.dir(m.direction),
          status = MCP.status_name(m),
          likely_cause = fdiag.likely_cause,
          sub_cause = fdiag.sub_cause,
          missing_fluids = fdiag.missing_fluids,
          connected_input_ports = fdiag.connected_input_ports,
          required_fluid_inputs = fdiag.required_fluid_inputs,
          blocked_ports = fdiag.blocked_ports,
          hint = fdiag.hint,
        }
      end
    end
  end
end

-- 3) Finalize surface pipe degrees, junctions & isolated pipes
local isolated_pipes = {}
local isolated_pipes_total = 0
local total_junctions = 0

for i = 1, #surface_pipes do
  local p = surface_pipes[i]
  local deg = (p.conn_n and 1 or 0) + (p.conn_s and 1 or 0) + (p.conn_e and 1 or 0) + (p.conn_w and 1 or 0)
  p.degree = deg
  if deg == 0 then
    isolated_pipes_total = isolated_pipes_total + 1
    if #isolated_pipes < sample_limit then
      isolated_pipes[#isolated_pipes + 1] = {
        name = p.name,
        unit_number = p.unit_number,
        position = MCP.P(p.e.position),
        segment_id = p.seg_id,
      }
    end
  elseif deg >= 3 then
    total_junctions = total_junctions + 1
    if p.seg_id and seg_map[p.seg_id] and #seg_map[p.seg_id].junctions < 24 then
      seg_map[p.seg_id].junctions[#seg_map[p.seg_id].junctions + 1] = {
        x = MCP.round(p.e.position.x, 2),
        y = MCP.round(p.e.position.y, 2),
        degree = deg,
        unit_number = p.unit_number,
      }
    end
  end
end

-- 4) Safe Underground-Compression Candidates (`compressible_runs`)
local ug_proto = prototypes.entity["pipe-to-ground"]
local ug_max_dist = 10
if ug_proto then
  local md = MCP.underground_pipe_proto_info(ug_proto)
  if type(md) == "number" and md >= 2 then ug_max_dist = md end
end

local compressible_runs = {}
local total_walkable_freed = 0
local total_pairs_needed = 0
local total_pipes_replaced = 0

local function collect_axis_runs(axis_name, dx, dy, from_dir, to_dir)
  local visited = {}
  local function is_eligible(p)
    if not p then return false end
    if axis_name == "horizontal" then
      return (not p.conn_n) and (not p.conn_s) and (p.conn_e or p.conn_w)
    else
      return (not p.conn_e) and (not p.conn_w) and (p.conn_n or p.conn_s)
    end
  end

  for i = 1, #surface_pipes do
    local p = surface_pipes[i]
    local k = tkey(p.tx, p.ty)
    if not visited[k] and is_eligible(p) then
      local cur = p
      while true do
        local prev = pipe_by_tile[tkey(cur.tx - dx, cur.ty - dy)]
        if prev and is_eligible(prev) and prev.name == cur.name and prev.seg_id == cur.seg_id then
          cur = prev
        else
          break
        end
      end
      local run = {}
      while cur and is_eligible(cur) do
        local ck = tkey(cur.tx, cur.ty)
        if visited[ck] then break end
        visited[ck] = true
        run[#run + 1] = cur
        local nxt = pipe_by_tile[tkey(cur.tx + dx, cur.ty + dy)]
        if nxt and is_eligible(nxt) and nxt.name == cur.name and nxt.seg_id == cur.seg_id then
          cur = nxt
        else
          break
        end
      end

      if #run >= min_run_len then
        local pairs_out = {}
        local run_freed = 0
        local run_replaced = 0
        local sidx = 1
        local max_chunk = ug_max_dist + 1
        while (#run - sidx + 1) >= min_run_len do
          local eidx = math.min(#run, sidx + max_chunk - 1)
          local span = eidx - sidx
          local freed = span - 1
          if freed >= 1 then
            local p_from = run[sidx]
            local p_to = run[eidx]
            local remove_pos = {}
            for r = sidx + 1, eidx - 1 do
              remove_pos[#remove_pos + 1] = {
                x = run[r].tx + 0.5,
                y = run[r].ty + 0.5,
                unit_number = run[r].unit_number,
              }
            end
            pairs_out[#pairs_out + 1] = {
              from = {
                x = p_from.tx + 0.5,
                y = p_from.ty + 0.5,
                direction = from_dir,
                replace_unit_number = p_from.unit_number,
              },
              to = {
                x = p_to.tx + 0.5,
                y = p_to.ty + 0.5,
                direction = to_dir,
                replace_unit_number = p_to.unit_number,
              },
              span = span,
              walkable_tiles_freed = freed,
              remove_pipes = MCP.arr(remove_pos),
            }
            run_freed = run_freed + freed
            run_replaced = run_replaced + (eidx - sidx + 1)
          end
          sidx = eidx + 1
        end

        if #pairs_out > 0 then
          total_walkable_freed = total_walkable_freed + run_freed
          total_pairs_needed = total_pairs_needed + #pairs_out
          total_pipes_replaced = total_pipes_replaced + run_replaced
          local seg_fluid = run[1].fluid_name
          if not seg_fluid and run[1].seg_id and seg_map[run[1].seg_id] then
            seg_fluid = seg_map[run[1].seg_id].fluid_name
          end
          compressible_runs[#compressible_runs + 1] = {
            segment_id = run[1].seg_id,
            fluid_name = seg_fluid,
            axis = axis_name,
            pipe_name = run[1].name,
            run_length = #run,
            pipes_replaced = run_replaced,
            walkable_tiles_freed = run_freed,
            underground_pairs = #pairs_out,
            bom = { ["pipe-to-ground"] = #pairs_out * 2 },
            recovered_pipes = run_replaced,
            pairs = MCP.arr(pairs_out),
          }
        end
      end
    end
  end
end

if ug_proto then
  collect_axis_runs("horizontal", 1, 0, "west", "east")
  collect_axis_runs("vertical", 0, 1, "north", "south")
end

table.sort(compressible_runs, function(a, b)
  if a.walkable_tiles_freed ~= b.walkable_tiles_freed then
    return a.walkable_tiles_freed > b.walkable_tiles_freed
  end
  return a.run_length > b.run_length
end)
local total_compressible_runs = #compressible_runs
if #compressible_runs > sample_limit then
  local trimmed = {}
  for i = 1, sample_limit do trimmed[i] = compressible_runs[i] end
  compressible_runs = trimmed
end

-- 5) Finalize fluid segments output
table.sort(seg_list, function(a, b)
  local ca = a.pipe_count + a.underground_count + a.tank_count + a.machine_count
  local cb = b.pipe_count + b.underground_count + b.tank_count + b.machine_count
  if ca ~= cb then return ca > cb end
  return (a.segment_id or 0) < (b.segment_id or 0)
end)

local segments_out = {}
local near_extent_limit = {}
local EXTENT_WARN_THRESHOLD = 260
for i = 1, #seg_list do
  local s = seg_list[i]
  local ex = (s.min_x <= s.max_x) and MCP.round(s.max_x - s.min_x + 1, 1) or 0
  local ey = (s.min_y <= s.max_y) and MCP.round(s.max_y - s.min_y + 1, 1) or 0
  local max_ext = math.max(ex, ey)
  local near_lim = (not s.overextended) and (max_ext >= EXTENT_WARN_THRESHOLD)
  if near_lim and #near_extent_limit < sample_limit then
    local mid_x = MCP.round((s.min_x + s.max_x) * 0.5, 1)
    local mid_y = MCP.round((s.min_y + s.max_y) * 0.5, 1)
    near_extent_limit[#near_extent_limit + 1] = {
      segment_id = s.segment_id,
      fluid_name = s.fluid_name,
      extent_x = ex,
      extent_y = ey,
      max_extent = max_ext,
      headroom_tiles = MCP.round(math.max(0, 320 - max_ext), 1),
      suggested_pump_midpoint = { x = mid_x, y = mid_y },
      bounds = {
        min_x = MCP.round(s.min_x, 1),
        min_y = MCP.round(s.min_y, 1),
        max_x = MCP.round(s.max_x, 1),
        max_y = MCP.round(s.max_y, 1),
      },
      hint = string.format(
        "Fluid segment #%s (%s) spans %.0f/320 tiles (headroom %.0f tiles) — insert a pump near (%.1f, %.1f) BEFORE extending this pipeline to avoid Factorio 2.x 320x320 pipeline_overextended shutdown!",
        tostring(s.segment_id), tostring(s.fluid_name or "empty"), max_ext, math.max(0, 320 - max_ext), mid_x, mid_y
      ),
    }
  end
  if #segments_out < sample_limit then
    local cap = MCP.round(s.fluid_capacity, 1)
    local amt = MCP.round(s.fluid_amount, 1)
    segments_out[#segments_out + 1] = {
      segment_id = s.segment_id,
      fluid_name = s.fluid_name,
      fluid_amount = amt,
      fluid_capacity = cap,
      fill_ratio = (s.fluid_capacity > 0) and MCP.round(s.fluid_amount / s.fluid_capacity, 3) or nil,
      pipe_count = s.pipe_count,
      underground_count = s.underground_count,
      tank_count = s.tank_count,
      pump_count = s.pump_count,
      machine_count = s.machine_count,
      overextended = s.overextended or nil,
      extent_x = (s.min_x <= s.max_x) and ex or nil,
      extent_y = (s.min_y <= s.max_y) and ey or nil,
      max_extent = (s.min_x <= s.max_x) and max_ext or nil,
      approaching_extent_limit = near_lim or nil,
      headroom_tiles = near_lim and MCP.round(math.max(0, 320 - max_ext), 1) or nil,
      bounds = (s.min_x <= s.max_x) and {
        min_x = MCP.round(s.min_x, 1),
        min_y = MCP.round(s.min_y, 1),
        max_x = MCP.round(s.max_x, 1),
        max_y = MCP.round(s.max_y, 1),
      } or nil,
      junctions = (#s.junctions > 0) and MCP.arr(s.junctions) or nil,
      connected_machines = (#s.connected_machines > 0) and MCP.arr(s.connected_machines) or nil,
    }
  end
end

-- 6) Optional compact ASCII overlay (auto-on for bounded areas <= 64x64, or when include_ascii=true)
local ascii_out = nil
local want_ascii = args.include_ascii
if want_ascii == nil and area ~= nil then
  local w = math.ceil(area[2][1]) - math.floor(area[1][1]) + 1
  local h = math.ceil(area[2][2]) - math.floor(area[1][2]) + 1
  want_ascii = (w >= 1 and w <= 64 and h >= 1 and h <= 64)
end
if want_ascii == true then
  local ax0, ay0, ax1, ay1
  if area then
    ax0, ay0 = math.floor(area[1][1]), math.floor(area[1][2])
    ax1, ay1 = math.ceil(area[2][1]) - 1, math.ceil(area[2][2]) - 1
  else
    ax0, ay0, ax1, ay1 = math.huge, math.huge, -math.huge, -math.huge
    for _, p in ipairs(surface_pipes) do
      if p.tx < ax0 then ax0 = p.tx end; if p.ty < ay0 then ay0 = p.ty end
      if p.tx > ax1 then ax1 = p.tx end; if p.ty > ay1 then ay1 = p.ty end
    end
    for _, u in ipairs(ug_pipes) do
      local ux, uy = math.floor(u.position.x), math.floor(u.position.y)
      if ux < ax0 then ax0 = ux end; if uy < ay0 then ay0 = uy end
      if ux > ax1 then ax1 = ux end; if uy > ay1 then ay1 = uy end
    end
  end
  if ax0 <= ax1 and ay0 <= ay1 then
    if (ax1 - ax0 + 1) > 64 then ax1 = ax0 + 63 end
    if (ay1 - ay0 + 1) > 64 then ay1 = ay0 + 63 end
    local grid = {}
    for ty = ay0, ay1 do
      local row = {}
      for tx = ax0, ax1 do row[tx - ax0 + 1] = "." end
      grid[ty - ay0 + 1] = row
    end
    local function put_cell(tx, ty, ch)
      if tx >= ax0 and tx <= ax1 and ty >= ay0 and ty <= ay1 then
        grid[ty - ay0 + 1][tx - ax0 + 1] = ch
      end
    end
    for _, m in ipairs(fluid_machines) do
      local bb = m.bounding_box
      if bb then
        for ty = math.floor(bb.left_top.y + 0.05), math.ceil(bb.right_bottom.y - 0.05) - 1 do
          for tx = math.floor(bb.left_top.x + 0.05), math.ceil(bb.right_bottom.x - 0.05) - 1 do
            put_cell(tx, ty, "M")
          end
        end
      end
    end
    for _, tp in ipairs(tanks_and_pumps) do
      local ch = (tp.type == "storage-tank") and "T" or "P"
      local bb = tp.bounding_box
      if bb then
        for ty = math.floor(bb.left_top.y + 0.05), math.ceil(bb.right_bottom.y - 0.05) - 1 do
          for tx = math.floor(bb.left_top.x + 0.05), math.ceil(bb.right_bottom.x - 0.05) - 1 do
            put_cell(tx, ty, ch)
          end
        end
      end
    end
    for _, p in ipairs(surface_pipes) do
      local ch = "o"
      if p.degree >= 3 or ((p.conn_n or p.conn_s) and (p.conn_e or p.conn_w)) then
        ch = "+"
      elseif p.conn_e or p.conn_w then
        ch = "-"
      elseif p.conn_n or p.conn_s then
        ch = "|"
      end
      put_cell(p.tx, p.ty, ch)
    end
    for _, ug in ipairs(ug_pipes) do
      local ux, uy = math.floor(ug.position.x), math.floor(ug.position.y)
      if ug_issue_tiles[tkey(ux, uy)] then
        put_cell(ux, uy, "!")
      else
        local d = ug.direction or 0
        local ch = (d == defines.direction.north and "v")
          or (d == defines.direction.south and "^")
          or (d == defines.direction.east and "<")
          or (d == defines.direction.west and ">")
          or "u"
        put_cell(ux, uy, ch)
      end
    end
    local lines = {}
    for i = 1, #grid do lines[i] = table.concat(grid[i]) end
    ascii_out = {
      origin = { x = ax0, y = ay0 },
      width = ax1 - ax0 + 1,
      height = ay1 - ay0 + 1,
      legend = "-/|/+ surface pipe, o isolated pipe, ^/v/</> pipe-to-ground (arrow=tunnel dir), ! unpaired/misoriented underground, T tank, P pump, M fluid machine",
      rows = MCP.arr(lines),
    }
  end
end

local healthy = (unpaired_total == 0 and misoriented_total == 0 and disconnected_machines_total == 0 and #overextended == 0)
local hints = {}
if misoriented_total > 0 then
  hints[#hints + 1] = string.format("%d misoriented pipe-to-ground hood(s) blocking adjacent machine fluid port(s) — rotate or replace with regular 'pipe'.", misoriented_total)
end
if unpaired_total > 0 then
  hints[#hints + 1] = string.format("%d unpaired pipe-to-ground entity/entities — check direction (surface stub vs opposite underground tunnel) and 10-tile max distance.", unpaired_total)
end
if disconnected_machines_total > 0 then
  hints[#hints + 1] = string.format("%d fluid machine(s) starved/disconnected — inspect `disconnected_machines` for exact port & cause.", disconnected_machines_total)
end
if #near_extent_limit > 0 then
  hints[#hints + 1] = string.format("%d fluid segment(s) are approaching Factorio 2.x's 320-tile extent limit (>=260 tiles) — insert a pump before connecting new branches!", #near_extent_limit)
end
if total_walkable_freed > 0 then
  hints[#hints + 1] = string.format("%d straight surface pipe run(s) can be safely compressed into %d pipe-to-ground pair(s), freeing %d walkable tiles without breaking any branches.", total_compressible_runs, total_pairs_needed, total_walkable_freed)
end

return {
  surface = surface.name,
  pipes_scanned = #surface_pipes,
  undergrounds_scanned = #ug_pipes,
  scan_capped = (scanned_pipes >= MAX_PIPES) or nil,
  healthy = healthy,
  summary = {
    segments = #seg_list,
    surface_pipes = #surface_pipes,
    underground_pipes = #ug_pipes,
    junctions = total_junctions,
    isolated_pipes = isolated_pipes_total,
    compressible_runs = total_compressible_runs,
    walkable_tiles_freed = total_walkable_freed,
    underground_pairs_needed = total_pairs_needed,
    pipes_replaced = total_pipes_replaced,
    unpaired_undergrounds = unpaired_total,
    misoriented_underground_hoods = misoriented_total,
    disconnected_machines = disconnected_machines_total,
    overextended_pipelines = #overextended,
    near_extent_limit_segments = #near_extent_limit,
  },
  segments = MCP.arr(segments_out),
  compressible_runs = MCP.arr(compressible_runs),
  unpaired_undergrounds = MCP.arr(unpaired_undergrounds),
  misoriented_underground_hoods = MCP.arr(misoriented_hoods),
  disconnected_machines = MCP.arr(disconnected_machines),
  isolated_pipes = (#isolated_pipes > 0) and MCP.arr(isolated_pipes) or nil,
  overextended_pipelines = (#overextended > 0) and MCP.arr(overextended) or nil,
  near_extent_limit_segments = (#near_extent_limit > 0) and MCP.arr(near_extent_limit) or nil,
  ascii_map = ascii_out,
  hints = (#hints > 0) and MCP.arr(hints) or nil,
}
