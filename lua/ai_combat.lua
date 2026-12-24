-- ai_combat: Strictly zero-cheat / fair-play character equipment, consumables/capsules, and native weapon firing.
-- Uses ONLY items already in the AI Engineer's real backpack, enforces real weapon/capsule ranges, cooldowns,
-- armor grid geometry, charted-chunk fog-of-war, and native Factorio `character.shooting_state`.
local action = args.action
if type(action) ~= "string" or action == "" then
  MCP.err("ai_combat requires `action` (equip | use_item | shoot_start | shoot_poll | shoot_stop)")
end

local agent_id = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if not rec or not rec.entity or not rec.entity.valid then
  MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.")
end
local c = rec.entity
local s = c.surface
local force = c.force
local fair = args._fair_play == true
local ainv = c.get_main_inventory()
if not ainv or not ainv.valid then
  MCP.err("AI Engineer main inventory is unavailable")
end

local function inv_snapshot()
  return MCP.contents(ainv) or {}
end

local function weapon_ammo_categories(gun_name)
  local cats = {}
  local ip = gun_name and prototypes.item[gun_name]
  if not ip then return cats end
  pcall(function()
    local ap = ip.attack_parameters
    if ap and ap.ammo_categories then
      for _, cat in pairs(ap.ammo_categories) do
        cats[cat] = true
      end
    elseif ap and ap.ammo_category then
      cats[ap.ammo_category] = true
    end
  end)
  return cats
end

local function ammo_matches_gun(ammo_name, gun_name)
  local ap = ammo_name and prototypes.item[ammo_name]
  if not ap or ap.type ~= "ammo" then return false end
  if not gun_name then return true end
  local cats = weapon_ammo_categories(gun_name)
  if next(cats) == nil then return true end
  local acat = nil
  pcall(function() acat = ap.ammo_category and ap.ammo_category.name or ap.ammo_category end)
  if type(acat) == "string" and cats[acat] then return true end
  return false
end

local function active_weapon_info()
  local idx = 1
  pcall(function() idx = c.selected_gun_index or 1 end)
  local g_inv = c.get_inventory(defines.inventory.character_guns)
  local am_inv = c.get_inventory(defines.inventory.character_ammo)
  local gun_name, gun_range = nil, 0
  local ammo_name, ammo_count = nil, 0
  if g_inv and g_inv.valid and idx >= 1 and idx <= #g_inv and g_inv[idx].valid_for_read then
    gun_name = g_inv[idx].name
    pcall(function()
      local ap = g_inv[idx].prototype and g_inv[idx].prototype.attack_parameters
      if ap and ap.range then gun_range = ap.range end
    end)
  end
  if am_inv and am_inv.valid and idx >= 1 and idx <= #am_inv and am_inv[idx].valid_for_read then
    ammo_name = am_inv[idx].name
    ammo_count = am_inv[idx].count
  end
  return idx, gun_name, gun_range, ammo_name, ammo_count
end

local function try_reload_slot_from_backpack(slot, gun_name, prefer_ammo, max_count)
  local am_inv = c.get_inventory(defines.inventory.character_ammo)
  if not am_inv or not am_inv.valid or slot < 1 or slot > #am_inv then return 0, nil end
  local cur_st = am_inv[slot]
  local chosen = prefer_ammo
  if not chosen then
    if cur_st.valid_for_read and ammo_matches_gun(cur_st.name, gun_name) then
      chosen = cur_st.name
    else
      -- Pick best compatible ammo in backpack
      local rank = {
        ["uranium-rounds-magazine"] = 100,
        ["piercing-rounds-magazine"] = 80,
        ["firearm-magazine"] = 60,
        ["piercing-shotgun-shell"] = 80,
        ["shotgun-shell"] = 60,
        ["flamethrower-ammo"] = 70,
        ["explosive-rocket"] = 85,
        ["rocket"] = 75,
        ["atomic-bomb"] = 50,
      }
      local best_r = -1
      for _, it in pairs(ainv.get_contents()) do
        if it and it.name and (it.count or 0) > 0 and ammo_matches_gun(it.name, gun_name) then
          local r = rank[it.name] or 40
          if r > best_r then best_r = r; chosen = it.name end
        end
      end
    end
  end
  if not chosen or not ammo_matches_gun(chosen, gun_name) then return 0, nil end
  local have = ainv.get_item_count(chosen)
  if have <= 0 then return 0, chosen end
  local stack_sz = (prototypes.item[chosen] and prototypes.item[chosen].stack_size) or 200
  local want = max_count and math.min(max_count, stack_sz) or stack_sz

  -- If slot holds a different ammo type, return it to backpack first (100% item conservation)
  if cur_st.valid_for_read and cur_st.name ~= chosen then
    local old_spec = { name = cur_st.name, count = cur_st.count, quality = cur_st.quality and cur_st.quality.name or "normal" }
    if not ainv.can_insert(old_spec) then
      return 0, chosen, "backpack_full_cannot_swap_ammo"
    end
    local moved = ainv.insert(old_spec)
    if moved < cur_st.count then
      ainv.remove({ name = old_spec.name, count = moved, quality = old_spec.quality })
      return 0, chosen, "backpack_full_cannot_swap_ammo"
    end
    cur_st.clear()
  end

  local cur_cnt = cur_st.valid_for_read and cur_st.count or 0
  local room = math.max(0, stack_sz - cur_cnt)
  local to_move = math.min(have, want, room)
  if to_move <= 0 then return 0, chosen end
  local removed = ainv.remove({ name = chosen, count = to_move })
  if removed <= 0 then return 0, chosen end
  if cur_st.valid_for_read then
    cur_st.count = cur_st.count + removed
  else
    local ok_set = pcall(function() cur_st.set_stack({ name = chosen, count = removed }) end)
    if not ok_set or not cur_st.valid_for_read then
      ainv.insert({ name = chosen, count = removed })
      return 0, chosen, "ammo_slot_rejected_item"
    end
  end
  return removed, chosen
end

-- ==================== 1. AI_EQUIP ====================
if action == "equip" then
  local changes = {}
  local warnings = {}
  local errors = {}

  -- Optional auto_equip: pick best armor, best gun, and compatible ammo currently in backpack
  if args.auto_equip == true then
    local a_inv = c.get_inventory(defines.inventory.character_armor)
    if args.armor == nil and a_inv and a_inv.valid and #a_inv >= 1 and not a_inv[1].valid_for_read then
      local armor_rank = {
        ["mech-armor"] = 100,
        ["power-armor-mk2"] = 90,
        ["power-armor"] = 80,
        ["modular-armor"] = 70,
        ["heavy-armor"] = 60,
        ["light-armor"] = 50,
      }
      local best_a, best_r = nil, -1
      for _, it in pairs(ainv.get_contents()) do
        local ip = it and it.name and prototypes.item[it.name]
        if ip and ip.type == "armor" and (it.count or 0) > 0 then
          local r = armor_rank[it.name] or 40
          if r > best_r then best_r = r; best_a = it.name end
        end
      end
      if best_a then args.armor = best_a end
    end
    local idx, cur_gun, _, cur_ammo, cur_acnt = active_weapon_info()
    if args.weapon == nil and args.gun == nil and not cur_gun then
      local gun_rank = {
        ["submachine-gun"] = 90,
        ["combat-shotgun"] = 80,
        ["flamethrower"] = 75,
        ["rocket-launcher"] = 70,
        ["shotgun"] = 60,
        ["pistol"] = 50,
      }
      local best_g, best_gr = nil, -1
      for _, it in pairs(ainv.get_contents()) do
        local ip = it and it.name and prototypes.item[it.name]
        if ip and ip.type == "gun" and (it.count or 0) > 0 then
          -- Prefer weapons that actually have compatible ammo in backpack!
          local has_ammo = false
          for _, ait in pairs(ainv.get_contents()) do
            if ait and ait.name and ammo_matches_gun(ait.name, it.name) then has_ammo = true break end
          end
          local r = (gun_rank[it.name] or 40) + (has_ammo and 100 or 0)
          if r > best_gr then best_gr = r; best_g = it.name end
        end
      end
      if best_g then
        args.weapon = best_g
        args.weapon_slot = args.weapon_slot or idx
      end
    end
    if args.ammo == nil and cur_acnt == 0 then
      args._auto_reload_ammo = true
    end
  end

  -- 1a. Armor equip / unequip
  if args.armor ~= nil then
    local a_inv = c.get_inventory(defines.inventory.character_armor)
    if not a_inv or not a_inv.valid or #a_inv < 1 then
      errors[#errors + 1] = "character_armor_inventory_unavailable"
    else
      local slot = a_inv[1]
      local unequip_req = (args.armor == false) or (args.armor == "") or (args.armor == "none")
      if unequip_req then
        if slot.valid_for_read then
          -- Check inventory size delta before unequipping (armor can grant bonus inventory slots!)
          local bonus = 0
          pcall(function() bonus = slot.prototype.inventory_size_bonus or 0 end)
          local free_slots = ainv.count_empty_stacks()
          if free_slots < bonus + 1 then
            errors[#errors + 1] = string.format("backpack_too_full_to_unequip_armor (need %d empty slots, have %d)", bonus + 1, free_slots)
          else
            local old_name = slot.name
            -- Transfer stack preserving equipment grid!
            local ok_mv = false
            for i = 1, #ainv do
              if not ainv[i].valid_for_read then
                ok_mv = ainv[i].transfer_stack(slot)
                if ok_mv then break end
              end
            end
            if ok_mv then
              changes[#changes + 1] = "unequipped_armor:" .. old_name
            else
              errors[#errors + 1] = "failed_to_unequip_armor"
            end
          end
        end
      else
        local want = tostring(args.armor)
        local ip = prototypes.item[want]
        if not ip or ip.type ~= "armor" then
          errors[#errors + 1] = "not_an_armor_item:" .. want
        elseif slot.valid_for_read and slot.name == want then
          changes[#changes + 1] = "armor_already_equipped:" .. want
        else
          -- Find actual stack in main inventory (use swap_stack to preserve armor equipment grids!)
          local src_idx = nil
          for i = 1, #ainv do
            if ainv[i].valid_for_read and ainv[i].name == want then
              src_idx = i
              break
            end
          end
          if not src_idx then
            errors[#errors + 1] = "armor_not_in_backpack:" .. want
          else
            local ok_sw, sw_res = pcall(function() return slot.swap_stack(ainv[src_idx]) end)
            if ok_sw and sw_res then
              changes[#changes + 1] = "equipped_armor:" .. want
            else
              errors[#errors + 1] = "failed_to_swap_armor:" .. want
            end
          end
        end
      end
    end
  end

  -- 1b. Select weapon slot
  local active_slot = 1
  pcall(function() active_slot = c.selected_gun_index or 1 end)
  if args.select_weapon_slot ~= nil then
    local sel = math.floor(tonumber(args.select_weapon_slot) or 0)
    local g_inv = c.get_inventory(defines.inventory.character_guns)
    local max_s = (g_inv and g_inv.valid) and #g_inv or 3
    if sel >= 1 and sel <= max_s then
      pcall(function() c.selected_gun_index = sel end)
      active_slot = sel
      changes[#changes + 1] = "selected_gun_index=" .. tostring(sel)
    else
      errors[#errors + 1] = string.format("invalid_weapon_slot:%d (valid 1..%d)", sel, max_s)
    end
  end

  -- 1c. Weapon equip / unequip
  local req_weapon = args.weapon
  if req_weapon == nil then req_weapon = args.gun end
  local weapon_slot = tonumber(args.weapon_slot) and math.floor(tonumber(args.weapon_slot)) or nil
  if req_weapon ~= nil then
    local g_inv = c.get_inventory(defines.inventory.character_guns)
    if not g_inv or not g_inv.valid then
      errors[#errors + 1] = "character_guns_inventory_unavailable"
    else
      if not weapon_slot then
        if req_weapon == false or req_weapon == "" or req_weapon == "none" then
          weapon_slot = active_slot
        else
          -- Prefer active_slot if empty or holding same weapon, else first empty slot, else active_slot
          if active_slot >= 1 and active_slot <= #g_inv and (not g_inv[active_slot].valid_for_read or g_inv[active_slot].name == tostring(req_weapon)) then
            weapon_slot = active_slot
          else
            for i = 1, #g_inv do
              if not g_inv[i].valid_for_read then weapon_slot = i break end
            end
            weapon_slot = weapon_slot or active_slot
          end
        end
      end
      if weapon_slot < 1 or weapon_slot > #g_inv then
        errors[#errors + 1] = "invalid_weapon_slot:" .. tostring(weapon_slot)
      else
        local g_slot = g_inv[weapon_slot]
        if req_weapon == false or req_weapon == "" or req_weapon == "none" then
          if g_slot.valid_for_read then
            local old_g = g_slot.name
            if ainv.can_insert({ name = old_g, count = g_slot.count }) then
              ainv.insert({ name = old_g, count = g_slot.count })
              g_slot.clear()
              changes[#changes + 1] = "unequipped_weapon:" .. old_g .. "@slot" .. tostring(weapon_slot)
            else
              errors[#errors + 1] = "backpack_full_cannot_unequip_weapon"
            end
          end
        else
          local want = tostring(req_weapon)
          local ip = prototypes.item[want]
          if not ip or ip.type ~= "gun" then
            errors[#errors + 1] = "not_a_weapon_item:" .. want
          elseif g_slot.valid_for_read and g_slot.name == want then
            changes[#changes + 1] = "weapon_already_equipped:" .. want .. "@slot" .. tostring(weapon_slot)
            if args.select_weapon_slot == nil then
              pcall(function() c.selected_gun_index = weapon_slot end)
              active_slot = weapon_slot
            end
          elseif ainv.get_item_count(want) < 1 then
            errors[#errors + 1] = "weapon_not_in_backpack:" .. want
          else
            local ok_old = true
            if g_slot.valid_for_read then
              local old_spec = { name = g_slot.name, count = g_slot.count }
              if ainv.can_insert(old_spec) then
                ainv.insert(old_spec)
                g_slot.clear()
              else
                ok_old = false
                errors[#errors + 1] = "backpack_full_cannot_swap_weapon"
              end
            end
            if ok_old then
              local rem = ainv.remove({ name = want, count = 1 })
              if rem == 1 then
                local ok_set = pcall(function() g_slot.set_stack({ name = want, count = 1 }) end)
                if ok_set and g_slot.valid_for_read then
                  changes[#changes + 1] = "equipped_weapon:" .. want .. "@slot" .. tostring(weapon_slot)
                  if args.select_weapon_slot == nil then
                    pcall(function() c.selected_gun_index = weapon_slot end)
                    active_slot = weapon_slot
                  end
                else
                  ainv.insert({ name = want, count = 1 })
                  errors[#errors + 1] = "failed_to_equip_weapon:" .. want
                end
              else
                errors[#errors + 1] = "weapon_not_in_backpack:" .. want
              end
            end
          end
        end
      end
    end
  end

  -- 1d. Ammo equip / unequip / auto-reload
  local ammo_slot = tonumber(args.ammo_slot) and math.floor(tonumber(args.ammo_slot)) or weapon_slot or active_slot
  if args.ammo ~= nil or args._auto_reload_ammo then
    local g_inv = c.get_inventory(defines.inventory.character_guns)
    local am_inv = c.get_inventory(defines.inventory.character_ammo)
    if not am_inv or not am_inv.valid or ammo_slot < 1 or ammo_slot > #am_inv then
      errors[#errors + 1] = "invalid_ammo_slot:" .. tostring(ammo_slot)
    else
      local slot_gun = (g_inv and g_inv.valid and ammo_slot <= #g_inv and g_inv[ammo_slot].valid_for_read) and g_inv[ammo_slot].name or nil
      if args.ammo == false or args.ammo == "" or args.ammo == "none" then
        local am_st = am_inv[ammo_slot]
        if am_st.valid_for_read then
          local old_spec = { name = am_st.name, count = am_st.count }
          if ainv.can_insert(old_spec) then
            ainv.insert(old_spec)
            am_st.clear()
            changes[#changes + 1] = "unequipped_ammo:" .. old_spec.name .. "@slot" .. tostring(ammo_slot)
          else
            errors[#errors + 1] = "backpack_full_cannot_unequip_ammo"
          end
        end
      else
        local prefer = (args.ammo ~= nil) and tostring(args.ammo) or nil
        local max_c = tonumber(args.ammo_count) and math.max(1, math.floor(tonumber(args.ammo_count))) or nil
        if prefer and not prototypes.item[prefer] then
          errors[#errors + 1] = "unknown_ammo_item:" .. prefer
        elseif prefer and slot_gun and not ammo_matches_gun(prefer, slot_gun) then
          errors[#errors + 1] = string.format("ammo_incompatible_with_weapon (%s cannot load into %s)", prefer, slot_gun)
        else
          local loaded, loaded_name, lerr = try_reload_slot_from_backpack(ammo_slot, slot_gun, prefer, max_c)
          if lerr then
            errors[#errors + 1] = lerr
          elseif loaded > 0 then
            changes[#changes + 1] = string.format("loaded_ammo:%sx%d@slot%d", tostring(loaded_name), loaded, ammo_slot)
          elseif prefer then
            if ainv.get_item_count(prefer) <= 0 then
              errors[#errors + 1] = "ammo_not_in_backpack:" .. prefer
            else
              warnings[#warnings + 1] = "ammo_slot_already_full:" .. prefer
            end
          end
        end
      end
    end
  end

  -- 1e. Armor equipment grid remove & add
  if args.grid_remove ~= nil or args.grid_add ~= nil then
    local a_inv = c.get_inventory(defines.inventory.character_armor)
    local armor_st = (a_inv and a_inv.valid and #a_inv >= 1 and a_inv[1].valid_for_read) and a_inv[1] or nil
    local grid = armor_st and armor_st.grid or nil
    if not grid or not grid.valid then
      errors[#errors + 1] = armor_st and ("equipped_armor_has_no_grid:" .. armor_st.name) or "no_armor_equipped_for_grid"
    else
      if args.grid_remove ~= nil then
        local rem_req = args.grid_remove
        if rem_req == "all" or rem_req == true then
          local all_eq = {}
          for _, eq in ipairs(grid.equipment or {}) do
            if eq and eq.valid then all_eq[#all_eq + 1] = { name = eq.name, position = { x = eq.position.x, y = eq.position.y } } end
          end
          for _, item_spec in ipairs(all_eq) do
            if ainv.can_insert({ name = item_spec.name, count = 1 }) then
              local taken = grid.take({ position = item_spec.position })
              if taken then
                ainv.insert({ name = taken.name, count = 1 })
                changes[#changes + 1] = "grid_removed:" .. taken.name
              end
            else
              errors[#errors + 1] = "backpack_full_grid_remove:" .. item_spec.name
              break
            end
          end
        elseif type(rem_req) == "table" then
          for _, entry in ipairs(rem_req) do
            local rname = type(entry) == "string" and entry or (type(entry) == "table" and entry.name)
            local rpos = type(entry) == "table" and entry.position or nil
            local target_eq = nil
            for _, eq in ipairs(grid.equipment or {}) do
              if eq and eq.valid then
                if rpos and eq.position.x == (rpos.x or rpos[1]) and eq.position.y == (rpos.y or rpos[2]) then
                  target_eq = eq
                  break
                elseif not rpos and rname and eq.name == rname then
                  target_eq = eq
                  break
                end
              end
            end
            if not target_eq then
              warnings[#warnings + 1] = "grid_module_not_found:" .. tostring(rname or "position")
            else
              local item_name = target_eq.name
              if not ainv.can_insert({ name = item_name, count = 1 }) then
                errors[#errors + 1] = "backpack_full_grid_remove:" .. item_name
              else
                local taken = grid.take({ equipment = target_eq })
                if taken then
                  ainv.insert({ name = taken.name, count = 1 })
                  changes[#changes + 1] = "grid_removed:" .. taken.name
                end
              end
            end
          end
        end
      end

      if type(args.grid_add) == "table" then
        for _, entry in ipairs(args.grid_add) do
          local ename = type(entry) == "string" and entry or (type(entry) == "table" and entry.name)
          local epos = type(entry) == "table" and entry.position or nil
          local ecount = (type(entry) == "table" and tonumber(entry.count)) and math.max(1, math.floor(tonumber(entry.count))) or 1
          if type(ename) == "string" and ename ~= "" then
            local ip = prototypes.item[ename]
            local eq_proto = nil
            pcall(function() eq_proto = ip and ip.place_as_equipment_result end)
            if not ip or not eq_proto then
              errors[#errors + 1] = "not_an_equipment_item:" .. ename
            else
              for _ = 1, ecount do
                if ainv.get_item_count(ename) < 1 then
                  errors[#errors + 1] = "equipment_not_in_backpack:" .. ename
                  break
                end
                local put_spec = { name = eq_proto.name }
                if type(epos) == "table" then
                  put_spec.position = { tonumber(epos.x or epos[1]) or 0, tonumber(epos.y or epos[2]) or 0 }
                end
                local ok_p, placed = pcall(function() return grid.put(put_spec) end)
                if ok_p and placed then
                  local rem = ainv.remove({ name = ename, count = 1 })
                  if rem < 1 then
                    -- Roll back impossible race
                    pcall(function() grid.take({ equipment = placed }) end)
                    errors[#errors + 1] = "equipment_not_in_backpack:" .. ename
                    break
                  end
                  changes[#changes + 1] = string.format("grid_added:%s@(%d,%d)", eq_proto.name, placed.position.x, placed.position.y)
                else
                  errors[#errors + 1] = "grid_no_space_or_incompatible:" .. ename
                  break
                end
              end
            end
          end
        end
      end
    end
  end

  if args._stream_fx and #changes > 0 then
    MCP.fx_entity(s, force, c, "[AI] 穿戴装备 (" .. tostring(#changes) .. "项)", { r = 0.35, g = 0.85, b = 1.0, a = 0.92 }, 180)
  end

  return {
    ok = (#errors == 0),
    changes = MCP.arr(changes),
    warnings = (#warnings > 0) and MCP.arr(warnings) or nil,
    errors = (#errors > 0) and MCP.arr(errors) or nil,
    equipment = MCP.read_agent_equipment(c),
    health = MCP.round(c.health, 1),
    max_health = c.max_health,
    agent_position = MCP.P(c.position),
    inventory = inv_snapshot(),
  }
end

-- ==================== 2. AI_USE_ITEM (FAIR-PLAY CONSUMABLES & CAPSULES) ====================
if action == "use_item" then
  local item_name = args.item or args.name or args.capsule
  if type(item_name) ~= "string" or item_name == "" then
    MCP.err("ai_use_item requires `item` (e.g. 'raw-fish', 'grenade', 'poison-capsule', 'slowdown-capsule', 'defender-capsule', 'cliff-explosives')")
  end
  local ip = prototypes.item[item_name]
  if not ip then
    return { ok = false, reason = "unknown_item", item = item_name }
  end
  local ca = nil
  pcall(function() ca = ip.capsule_action end)
  if not ca then
    return { ok = false, reason = "not_a_usable_capsule_or_consumable", item = item_name }
  end
  if ainv.get_item_count(item_name) < 1 then
    return {
      ok = false,
      reason = "item_not_in_backpack",
      item = item_name,
      inventory = inv_snapshot(),
    }
  end

  -- Enforce real capsule cooldown per agent (strictly fair-play!)
  storage.__factorio_mcp_capsule_cd = storage.__factorio_mcp_capsule_cd or {}
  local cd_until = storage.__factorio_mcp_capsule_cd[agent_id] or 0
  if game.tick < cd_until then
    return {
      ok = false,
      reason = "capsule_on_cooldown",
      item = item_name,
      cooldown_ticks_remaining = cd_until - game.tick,
      cooldown_secs_remaining = MCP.round((cd_until - game.tick) / 60, 2),
    }
  end

  local ap = ca.attack_parameters or {}
  local cd_ticks = math.max(15, math.floor(tonumber(ap.cooldown) or 30))

  -- Mode A: Self-use consumables (e.g. raw-fish)
  if ca.type == "use-on-self" then
    local hp_before = c.health
    local max_hp = c.max_health
    if hp_before >= max_hp - 0.05 and args.allow_at_full_health ~= true then
      return {
        ok = false,
        reason = "already_at_full_health",
        item = item_name,
        health = MCP.round(hp_before, 1),
        max_health = max_hp,
      }
    end
    local heal_amt = 0
    pcall(function()
      local acts = ap.ammo_type and ap.ammo_type.action
      if type(acts) == "table" then
        for _, act in ipairs(acts) do
          for _, del in ipairs(act.action_delivery or {}) do
            for _, eff in ipairs(del.target_effects or {}) do
              if eff.type == "damage" and eff.damage and type(eff.damage.amount) == "number" and eff.damage.amount < 0 then
                heal_amt = heal_amt + (-eff.damage.amount)
              end
            end
          end
        end
      end
    end)
    if heal_amt <= 0 then
      return { ok = false, reason = "unsupported_self_capsule_effect", item = item_name }
    end
    local rem = ainv.remove({ name = item_name, count = 1 })
    if rem < 1 then
      return { ok = false, reason = "item_not_in_backpack", item = item_name }
    end
    c.health = math.min(max_hp, hp_before + heal_amt)
    storage.__factorio_mcp_capsule_cd[agent_id] = game.tick + cd_ticks
    if args._stream_fx then
      MCP.fx_entity(s, force, c, string.format("[AI] 使用 %s (+%.0f HP)", MCP.cn_name(item_name), c.health - hp_before), { r = 0.25, g = 0.96, b = 0.45, a = 0.94 }, 150)
    end
    return {
      ok = true,
      mode = "use_on_self",
      item = item_name,
      consumed = 1,
      remaining_in_backpack = ainv.get_item_count(item_name),
      health_before = MCP.round(hp_before, 1),
      health_after = MCP.round(c.health, 1),
      healed = MCP.round(c.health - hp_before, 1),
      max_health = max_hp,
      cooldown_ticks = cd_ticks,
      agent_position = MCP.P(c.position),
    }
  end

  -- Mode B: Thrown capsules (grenade, cluster-grenade, poison-capsule, slowdown-capsule, defender-capsule, cliff-explosives)
  if ca.type == "throw" or ca.type == "destroy-cliffs" then
    local tx, ty = tonumber(args.x), tonumber(args.y)
    if (tx == nil or ty == nil) and type(args.position) == "table" then
      tx = tonumber(args.position.x or args.position[1])
      ty = tonumber(args.position.y or args.position[2])
    end
    local target_ent = nil
    local tun = tonumber(args.target_unit_number or args.unit_number)
    if tun then
      local found = s.find_entities_filtered({ position = c.position, radius = 64 })
      for _, e in ipairs(found) do
        if e.valid and e.unit_number == tun then
          if not fair or MCP.can_see(s, force, e) then
            target_ent = e
            tx, ty = e.position.x, e.position.y
          end
          break
        end
      end
      if not target_ent then
        return { ok = false, reason = "target_entity_not_found_or_not_visible", target_unit_number = tun }
      end
    end
    if tx == nil or ty == nil then
      return { ok = false, reason = "target_position_required", item = item_name }
    end
    if fair and not MCP.is_charted(s, force, tx, ty) then
      return { ok = false, reason = "target_in_fog_of_war", target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2) } }
    end

    local max_range = tonumber(ap.range) or 15
    local dist = math.sqrt((tx - c.position.x)^2 + (ty - c.position.y)^2)
    if dist > max_range + 0.1 then
      return {
        ok = false,
        reason = "out_of_range",
        item = item_name,
        distance = MCP.round(dist, 2),
        max_range = MCP.round(max_range, 2),
        target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2) },
        agent_position = MCP.P(c.position),
      }
    end

    -- Extract real projectile prototype and speed from capsule_action
    local proj_name, proj_speed = nil, 0.3
    pcall(function()
      local acts = ap.ammo_type and ap.ammo_type.action
      if type(acts) == "table" then
        for _, act in ipairs(acts) do
          for _, del in ipairs(act.action_delivery or {}) do
            if del.type == "projectile" and del.projectile then
              proj_name = del.projectile
              if type(del.starting_speed) == "number" and del.starting_speed > 0 then
                proj_speed = del.starting_speed
              end
              return
            end
          end
        end
      end
    end)
    if not proj_name or not prototypes.entity[proj_name] then
      return { ok = false, reason = "unsupported_capsule_projectile", item = item_name }
    end

    -- Consume 1 real capsule BEFORE spawning projectile
    local rem = ainv.remove({ name = item_name, count = 1 })
    if rem < 1 then
      return { ok = false, reason = "item_not_in_backpack", item = item_name }
    end
    local ok_proj, proj = pcall(function()
      return s.create_entity({
        name = proj_name,
        position = c.position,
        force = force,
        source = c,
        target = { x = tx, y = ty },
        speed = proj_speed,
      })
    end)
    if not ok_proj or not proj then
      ainv.insert({ name = item_name, count = 1 })
      return { ok = false, reason = "failed_to_throw_capsule", item = item_name, detail = tostring(proj) }
    end
    storage.__factorio_mcp_capsule_cd[agent_id] = game.tick + cd_ticks
    if args._stream_fx then
      MCP.fx_area(s, force, { { tx - 1.5, ty - 1.5 }, { tx + 1.5, ty + 1.5 } }, "[AI] 投掷 " .. MCP.cn_name(item_name), { r = 1.0, g = 0.45, b = 0.2, a = 0.94 }, 120)
    end
    return {
      ok = true,
      mode = "throw_capsule",
      item = item_name,
      projectile = proj_name,
      consumed = 1,
      remaining_in_backpack = ainv.get_item_count(item_name),
      distance = MCP.round(dist, 2),
      max_range = MCP.round(max_range, 2),
      target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2) },
      cooldown_ticks = cd_ticks,
      agent_position = MCP.P(c.position),
    }
  end

  return { ok = false, reason = "unsupported_capsule_action_type", item = item_name, capsule_type = tostring(ca.type) }
end

-- ==================== 3. AI_SHOOT (NATIVE character.shooting_state) ====================
local function find_nearest_visible_enemy(max_r, origin)
  local ents = s.find_entities_filtered({
    position = origin,
    radius = max_r,
    force = "enemy",
    type = { "unit", "turret", "unit-spawner" },
  })
  local best_e, best_score = nil, math.huge
  for _, e in ipairs(ents) do
    if e.valid and (not fair or MCP.can_see(s, force, e)) then
      local d = math.sqrt((e.position.x - origin.x)^2 + (e.position.y - origin.y)^2)
      -- Prioritize active combat threats (units/worms) slightly ahead of stationary spawners
      local prio = (e.type == "unit") and 0 or ((e.type == "turret") and 2 or 5)
      local score = d + prio
      if score < best_score then best_score = score; best_e = e end
    end
  end
  return best_e
end

if action == "shoot_start" then
  local idx, gun_name, gun_range, ammo_name, ammo_count = active_weapon_info()
  if not gun_name then
    return {
      ok = false,
      reason = "no_weapon_equipped",
      hint = "Call ai_equip(auto_equip=true) or ai_equip(weapon='submachine-gun', ammo='piercing-rounds-magazine') first.",
      equipment = MCP.read_agent_equipment(c),
    }
  end
  if ammo_count <= 0 and args.auto_reload ~= false then
    local loaded, lname = try_reload_slot_from_backpack(idx, gun_name, nil, nil)
    if loaded > 0 then
      ammo_name = lname
      ammo_count = loaded
    end
  end
  if ammo_count <= 0 then
    return {
      ok = false,
      reason = "out_of_ammo",
      weapon = gun_name,
      slot = idx,
      equipment = MCP.read_agent_equipment(c),
    }
  end

  local force_fire = (args.force_fire == true)
  local tx, ty = tonumber(args.x), tonumber(args.y)
  if (tx == nil or ty == nil) and type(args.position) == "table" then
    tx = tonumber(args.position.x or args.position[1])
    ty = tonumber(args.position.y or args.position[2])
  end
  local tun = tonumber(args.target_unit_number or args.unit_number)
  local target_ent = nil
  if tun then
    local found = s.find_entities_filtered({ position = c.position, radius = math.max(64, gun_range + 16) })
    for _, e in ipairs(found) do
      if e.valid and e.unit_number == tun then
        if not fair or MCP.can_see(s, force, e) then
          target_ent = e
          tx, ty = e.position.x, e.position.y
        end
        break
      end
    end
    if not target_ent then
      return { ok = false, reason = "target_entity_not_found_or_not_visible", target_unit_number = tun }
    end
    if target_ent.force == force and not force_fire then
      return { ok = false, reason = "refused_to_shoot_friendly_entity", target = { name = target_ent.name, unit_number = target_ent.unit_number } }
    end
  elseif tx == nil or ty == nil then
    target_ent = find_nearest_visible_enemy(gun_range + 0.5, c.position)
    if not target_ent then
      return {
        ok = false,
        reason = "no_visible_enemy_in_weapon_range",
        weapon = gun_name,
        weapon_range = MCP.round(gun_range, 1),
        agent_position = MCP.P(c.position),
      }
    end
    tx, ty = target_ent.position.x, target_ent.position.y
  end

  if fair and not MCP.is_charted(s, force, tx, ty) then
    return { ok = false, reason = "target_in_fog_of_war", target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2) } }
  end
  local dist = math.sqrt((tx - c.position.x)^2 + (ty - c.position.y)^2)
  if dist > gun_range + 1.5 then
    return {
      ok = false,
      reason = "out_of_weapon_range",
      weapon = gun_name,
      weapon_range = MCP.round(gun_range, 1),
      distance = MCP.round(dist, 2),
      target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2) },
      agent_position = MCP.P(c.position),
    }
  end

  local max_hp = c.max_health or 250
  local retreat_hp = tonumber(args.retreat_hp)
  if retreat_hp == nil then
    local ratio = tonumber(args.min_hp_ratio) or 0.55
    retreat_hp = max_hp * math.max(0.0, math.min(0.95, ratio))
  end
  if c.health <= retreat_hp then
    return {
      ok = false,
      reason = "low_hp_retreat",
      health = MCP.round(c.health, 1),
      retreat_hp = MCP.round(retreat_hp, 1),
      max_health = max_hp,
    }
  end

  local dur = math.max(0.25, math.min(15.0, tonumber(args.duration_secs) or 2.5))
  local end_tick = game.tick + math.floor(dur * 60)
  local shoot_mode = force_fire and defines.shooting.shooting_selected or defines.shooting.shooting_enemies

  storage.__factorio_mcp_shoots = storage.__factorio_mcp_shoots or {}
  storage.__factorio_mcp_shoots[agent_id] = {
    active = true,
    target_ent = target_ent,
    tx = tx,
    ty = ty,
    force_fire = force_fire,
    shoot_mode = shoot_mode,
    retreat_hp = retreat_hp,
    auto_reload = (args.auto_reload ~= false),
    auto_retarget = (args.auto_retarget == true),
    until_dead = (args.until_dead ~= false),
    start_tick = game.tick,
    end_tick = end_tick,
    start_ammo = ammo_count,
    start_hp = c.health,
    gun_name = gun_name,
    gun_range = gun_range,
    kills = 0,
    stopped_reason = nil,
  }
  pcall(function()
    if target_ent and target_ent.valid then c.selected = target_ent end
    c.shooting_state = { state = shoot_mode, position = { x = tx, y = ty } }
  end)
  if args._stream_fx then
    MCP.fx_area(s, force, { { tx - 1.2, ty - 1.2 }, { tx + 1.2, ty + 1.2 } }, "[AI] 开火交战", { r = 1.0, g = 0.28, b = 0.22, a = 0.94 }, math.min(240, math.floor(dur * 60)))
  end
  return {
    ok = true,
    started = true,
    weapon = gun_name,
    weapon_range = MCP.round(gun_range, 1),
    ammo = ammo_name,
    ammo_count = ammo_count,
    target = { x = MCP.round(tx, 2), y = MCP.round(ty, 2), name = target_ent and target_ent.name or nil, unit_number = target_ent and target_ent.unit_number or nil },
    health = MCP.round(c.health, 1),
    retreat_hp = MCP.round(retreat_hp, 1),
  }
end

if action == "shoot_poll" then
  local shoots = storage and storage.__factorio_mcp_shoots
  local sj = shoots and shoots[agent_id]
  if not sj then
    pcall(function() c.shooting_state = { state = defines.shooting.not_shooting } end)
    return { ok = true, done = true, stopped_reason = "no_active_shoot_job", health = MCP.round(c.health, 1) }
  end

  local idx, gun_name, gun_range, ammo_name, ammo_count = active_weapon_info()
  local stop_reason = sj.stopped_reason

  if not stop_reason and c.health <= (sj.retreat_hp or 0) then
    stop_reason = "low_hp_retreat"
  end
  if not stop_reason and ammo_count <= 0 then
    if sj.auto_reload and gun_name then
      local loaded, lname = try_reload_slot_from_backpack(idx, gun_name, nil, nil)
      if loaded > 0 then
        ammo_name = lname
        ammo_count = loaded
      else
        stop_reason = "out_of_ammo"
      end
    else
      stop_reason = "out_of_ammo"
    end
  end
  if not stop_reason and game.tick >= (sj.end_tick or 0) then
    stop_reason = "duration_complete"
  end

  -- Track moving target or detect target destruction
  local target_ent = sj.target_ent
  if not stop_reason and target_ent ~= nil then
    if not target_ent.valid then
      sj.kills = (sj.kills or 0) + 1
      if sj.auto_retarget then
        local nxt = find_nearest_visible_enemy((gun_range > 0 and gun_range or sj.gun_range or 18) + 0.5, c.position)
        if nxt then
          sj.target_ent = nxt
          sj.tx, sj.ty = nxt.position.x, nxt.position.y
          target_ent = nxt
        else
          stop_reason = "all_targets_cleared"
        end
      elseif sj.until_dead then
        stop_reason = "target_destroyed"
      end
    else
      sj.tx, sj.ty = target_ent.position.x, target_ent.position.y
      local d = math.sqrt((sj.tx - c.position.x)^2 + (sj.ty - c.position.y)^2)
      if d > ((gun_range > 0 and gun_range or sj.gun_range or 18) + 2.0) then
        stop_reason = "target_out_of_range"
      end
    end
  end

  if stop_reason then
    sj.active = false
    sj.stopped_reason = stop_reason
    shoots[agent_id] = nil
    pcall(function() c.shooting_state = { state = defines.shooting.not_shooting } end)
    return {
      ok = (stop_reason ~= "low_hp_retreat" and stop_reason ~= "out_of_ammo"),
      done = true,
      stopped_reason = stop_reason,
      weapon = gun_name or sj.gun_name,
      ammo = ammo_name,
      ammo_remaining = ammo_count,
      ammo_used_estimate = math.max(0, (sj.start_ammo or 0) - ammo_count),
      targets_destroyed = sj.kills or 0,
      health = MCP.round(c.health, 1),
      max_health = c.max_health,
      damage_taken = MCP.round(math.max(0, (sj.start_hp or c.health) - c.health), 1),
      elapsed_secs = MCP.round(math.max(0, (game.tick - (sj.start_tick or game.tick)) / 60), 2),
      agent_position = MCP.P(c.position),
    }
  end

  -- Keep native Factorio shooting state engaged toward updated target position
  pcall(function()
    if target_ent and target_ent.valid then c.selected = target_ent end
    c.shooting_state = { state = sj.shoot_mode, position = { x = sj.tx, y = sj.ty } }
  end)
  return {
    ok = true,
    done = false,
    weapon = gun_name,
    ammo = ammo_name,
    ammo_remaining = ammo_count,
    health = MCP.round(c.health, 1),
    target_health = (target_ent and target_ent.valid) and MCP.round(target_ent.health or 0, 1) or nil,
    target_position = { x = MCP.round(sj.tx, 2), y = MCP.round(sj.ty, 2) },
  }
end

if action == "shoot_stop" then
  local shoots = storage and storage.__factorio_mcp_shoots
  if shoots then shoots[agent_id] = nil end
  pcall(function() c.shooting_state = { state = defines.shooting.not_shooting } end)
  return { ok = true, stopped = true, health = MCP.round(c.health, 1), agent_position = MCP.P(c.position) }
end

MCP.err("unknown ai_combat action: " .. tostring(action))
