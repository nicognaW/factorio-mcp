-- inspect_rails: 1-tick read-only rail network, signal state/flashing diagnosis, stop connectivity,
-- and train deadlock/broken-path inspector (strictly zero-cheat & charted own-force only).
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local area = MCP.area(args)
local sample_limit = math.max(1, math.min(100, math.floor(tonumber(args.sample_limit) or 32)))

local function in_area(pos)
  if not area or not pos then return true end
  return pos.x >= area[1][1] and pos.x <= area[2][1] and pos.y >= area[1][2] and pos.y <= area[2][2]
end

-- 1) Rail track inventory (compatible with Base 2.0/2.1 and Elevated Rails)
local candidate_rail_types = {
  "straight-rail", "half-diagonal-rail", "curved-rail-a", "curved-rail-b",
  "legacy-straight-rail", "legacy-curved-rail",
  "elevated-straight-rail", "elevated-half-diagonal-rail",
  "elevated-curved-rail-a", "elevated-curved-rail-b",
  "rail-ramp", "rail-support",
}
local rail_counts = {}
local total_rails = 0
local min_x, min_y, max_x, max_y = math.huge, math.huge, -math.huge, -math.huge
local MAX_RAILS = 6000
local rails_capped = false

for _, rtype in ipairs(candidate_rail_types) do
  if total_rails >= MAX_RAILS then
    rails_capped = true
    break
  end
  pcall(function()
    local flt = { force = force, type = rtype }
    if area then flt.area = area end
    local found = surface.find_entities_filtered(flt)
    for i = 1, #found do
      if total_rails >= MAX_RAILS then
        rails_capped = true
        break
      end
      local e = found[i]
      if e.valid and (not fair or MCP.can_see(surface, force, e)) then
        total_rails = total_rails + 1
        rail_counts[e.name] = (rail_counts[e.name] or 0) + 1
        local p = e.position
        if p.x < min_x then min_x = p.x end
        if p.y < min_y then min_y = p.y end
        if p.x > max_x then max_x = p.x end
        if p.y > max_y then max_y = p.y end
      end
    end
  end)
end

-- 2) Signals (rail-signal & rail-chain-signal) with live color, flashing & disconnect diagnosis
local sig_flt = { force = force, type = { "rail-signal", "rail-chain-signal" } }
if area then sig_flt.area = area end
local raw_sigs = surface.find_entities_filtered(sig_flt)

local sig_state_names = MCP.rev(defines.signal_state)
local chain_state_names = MCP.rev(defines.chain_signal_state)
local by_color = {
  green = 0,
  red = 0,
  yellow = 0,
  blue = 0,
  red_circuit = 0,
  flashing = 0,
  disconnected = 0,
}
local flashing_signals = {}
local disconnected_signals = {}
local red_signals = {}
local signals_sample = {}
local total_signals = 0

for i = 1, #raw_sigs do
  local e = raw_sigs[i]
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    total_signals = total_signals + 1
    local st = e.status
    local ss = nil
    local css = nil
    pcall(function() ss = e.signal_state end)
    if e.type == "rail-chain-signal" then
      pcall(function() css = e.chain_signal_state end)
    end
    local conn_rails = 0
    pcall(function()
      local cr = e.get_connected_rails()
      if cr then conn_rails = #cr end
    end)

    local color = "green"
    local is_flashing = (defines.entity_status.cant_divide_segments ~= nil and st == defines.entity_status.cant_divide_segments)
    local is_disconn = (defines.entity_status.not_connected_to_rail ~= nil and st == defines.entity_status.not_connected_to_rail) or (conn_rails == 0)
    if is_disconn then
      color = "disconnected"
    elseif is_flashing then
      color = "flashing"
    elseif e.type == "rail-chain-signal" and css ~= nil and css ~= defines.chain_signal_state.none then
      if css == defines.chain_signal_state.all_open then
        color = "green"
      elseif css == defines.chain_signal_state.partially_open then
        color = "blue"
      elseif css == defines.chain_signal_state.none_open then
        color = "red"
      end
    elseif ss ~= nil then
      if ss == defines.signal_state.open then
        color = "green"
      elseif ss == defines.signal_state.closed then
        color = "red"
      elseif ss == defines.signal_state.reserved then
        color = "yellow"
      elseif ss == defines.signal_state.reserved_by_circuit_network then
        color = "red_circuit"
      end
    end

    by_color[color] = (by_color[color] or 0) + 1
    local row = {
      name = e.name,
      type = e.type,
      unit_number = e.unit_number,
      position = MCP.P(e.position),
      direction = MCP.dir(e.direction),
      color = color,
      signal_state = ss ~= nil and sig_state_names[ss] or nil,
      chain_signal_state = css ~= nil and chain_state_names[css] or nil,
      status = MCP.status_name(e),
      connected_rails = conn_rails,
    }
    if #signals_sample < sample_limit then
      signals_sample[#signals_sample + 1] = row
    end
    if color == "flashing" and #flashing_signals < sample_limit then
      row.hint = "Flashing signal (cannot divide rail segments) — track loops back into the same block or needs another signal to split the block."
      flashing_signals[#flashing_signals + 1] = row
    elseif color == "disconnected" and #disconnected_signals < sample_limit then
      row.hint = "Signal is not attached to any rail — place directly adjacent to the right-hand side of a rail."
      disconnected_signals[#disconnected_signals + 1] = row
    elseif (color == "red" or color == "red_circuit") and #red_signals < sample_limit then
      red_signals[#red_signals + 1] = row
    end
  end
end

-- 3) Train stops & rail connectivity
local stop_flt = { force = force, type = "train-stop" }
if area then stop_flt.area = area end
local raw_stops = surface.find_entities_filtered(stop_flt)

local stops_out = {}
local disconnected_stops = {}
local total_stops = 0

for i = 1, #raw_stops do
  local st = raw_stops[i]
  if st.valid and (not fair or MCP.can_see(surface, force, st)) then
    total_stops = total_stops + 1
    local crail = nil
    pcall(function() crail = st.connected_rail end)
    local has_rail = (crail ~= nil and crail.valid)
    local is_disconn = (not has_rail) or (defines.entity_status.not_connected_to_rail ~= nil and st.status == defines.entity_status.not_connected_to_rail)
    local stopped_id = nil
    pcall(function()
      local tr = st.get_stopped_train()
      if tr and tr.valid then stopped_id = tr.id end
    end)
    local prio = nil
    pcall(function() prio = st.train_stop_priority end)
    local row = {
      name = st.backer_name,
      unit_number = st.unit_number,
      position = MCP.P(st.position),
      direction = MCP.dir(st.direction),
      status = MCP.status_name(st),
      has_connected_rail = has_rail,
      connected_rail_position = has_rail and MCP.P(crail.position) or nil,
      trains_count = st.trains_count,
      trains_limit = (st.trains_limit and st.trains_limit < 4294967295) and st.trains_limit or nil,
      priority = prio,
      stopped_train_id = stopped_id,
    }
    if #stops_out < sample_limit then
      stops_out[#stops_out + 1] = row
    end
    if is_disconn and #disconnected_stops < sample_limit then
      row.hint = "Train stop is not connected to a straight-rail — stops attach on the RIGHT-hand side of travel direction on the 2-tile rail grid."
      disconnected_stops[#disconnected_stops + 1] = row
    end
  end
end

-- 4) Train path & deadlock diagnosis
local train_states = MCP.rev(defines.train_state)
local no_path_trains = {}
local dest_full_trains = {}
local waiting_signal_trains = {}
local manual_trains = {}
local total_trains = 0

pcall(function()
  for _, t in pairs(game.train_manager.get_trains({ force = force, surface = surface })) do
    local pos = nil
    pcall(function()
      if t.front_stock and t.front_stock.valid then pos = t.front_stock.position end
    end)
    if (not pos) or (in_area(pos) and (not fair or MCP.is_charted(surface, force, pos.x, pos.y))) then
      total_trains = total_trains + 1
      local target_station = nil
      pcall(function()
        local sch = t.get_schedule()
        local recs = sch and sch.get_records()
        local cur = sch and sch.current
        if recs and cur and recs[cur] then target_station = recs[cur].station end
      end)
      local base = {
        id = t.id,
        state = train_states[t.state],
        manual_mode = t.manual_mode,
        position = pos and MCP.P(pos) or nil,
        target_station = target_station,
        speed = MCP.round(t.speed, 3),
      }
      if t.state == defines.train_state.no_path then
        base.hint = "Train has NO PATH — verify continuous rail track, signal direction (right-hand side of travel, or paired opposite-side signals for bidirectional track), and stop orientation."
        if #no_path_trains < sample_limit then no_path_trains[#no_path_trains + 1] = base end
      elseif t.state == defines.train_state.destination_full then
        base.hint = "All matching destination stops have reached trains_limit."
        if #dest_full_trains < sample_limit then dest_full_trains[#dest_full_trains + 1] = base end
      elseif t.state == defines.train_state.wait_signal then
        pcall(function()
          local sig = t.signal
          if sig and sig.valid then
            base.waiting_at_signal = {
              name = sig.name,
              unit_number = sig.unit_number,
              position = MCP.P(sig.position),
              direction = MCP.dir(sig.direction),
              status = MCP.status_name(sig),
            }
          end
        end)
        if #waiting_signal_trains < sample_limit then waiting_signal_trains[#waiting_signal_trains + 1] = base end
      end
      if t.manual_mode and #manual_trains < sample_limit then
        manual_trains[#manual_trains + 1] = base
      end
    end
  end
end)

local healthy = (by_color.flashing == 0 and by_color.disconnected == 0 and #disconnected_stops == 0 and #no_path_trains == 0)
local hints = {}
if by_color.flashing > 0 then
  hints[#hints + 1] = string.format("%d flashing rail signal(s) cannot divide rail blocks — inspect `flashing_signals` and add a second signal to separate the loop/block.", by_color.flashing)
end
if by_color.disconnected > 0 then
  hints[#hints + 1] = string.format("%d rail signal(s) not attached to any rail — inspect `disconnected_signals`.", by_color.disconnected)
end
if #disconnected_stops > 0 then
  hints[#hints + 1] = string.format("%d train stop(s) not connected to a rail — inspect `disconnected_stops`.", #disconnected_stops)
end
if #no_path_trains > 0 then
  hints[#hints + 1] = string.format("%d train(s) stuck in `no_path` — inspect `no_path_trains` for missing track or wrong-side one-way signals.", #no_path_trains)
end

return {
  surface = surface.name,
  healthy = healthy,
  summary = {
    total_rails = total_rails,
    rails_capped = rails_capped or nil,
    total_signals = total_signals,
    signals_by_color = by_color,
    total_stops = total_stops,
    disconnected_stops = #disconnected_stops,
    total_trains = total_trains,
    no_path_trains = #no_path_trains,
    destination_full_trains = #dest_full_trains,
    waiting_at_signal_trains = #waiting_signal_trains,
    manual_trains = #manual_trains,
  },
  rail_counts = rail_counts,
  bounds = (min_x <= max_x) and {
    min_x = MCP.round(min_x, 1),
    min_y = MCP.round(min_y, 1),
    max_x = MCP.round(max_x, 1),
    max_y = MCP.round(max_y, 1),
  } or nil,
  flashing_signals = MCP.arr(flashing_signals),
  disconnected_signals = MCP.arr(disconnected_signals),
  red_signals = (#red_signals > 0) and MCP.arr(red_signals) or nil,
  signals = MCP.arr(signals_sample),
  stops = MCP.arr(stops_out),
  disconnected_stops = MCP.arr(disconnected_stops),
  no_path_trains = MCP.arr(no_path_trains),
  destination_full_trains = (#dest_full_trains > 0) and MCP.arr(dest_full_trains) or nil,
  waiting_at_signal_trains = (#waiting_signal_trains > 0) and MCP.arr(waiting_signal_trains) or nil,
  manual_trains = (#manual_trains > 0) and MCP.arr(manual_trains) or nil,
  hints = (#hints > 0) and MCP.arr(hints) or nil,
}
