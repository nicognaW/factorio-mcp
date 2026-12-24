//! Passive, zero-RCON-overhead macro-progress watchdog that detects slow progress /
//! busy-work stagnation (research idle, post-rocket-silo stall, unresolved P0 survival
//! crises, or long call streaks without macro milestones) and injects escalating
//! `_progress_pressure` directives into MCP tool responses.
//!
//! Strictly 100% zero-cheat / fair-play: only observes data already returned by legitimate
//! MCP tools and nudges the autonomous agent to stay focused on real progression.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PressureLevel {
    None = 0,
    Warning = 1,
    Escalated = 2,
    Critical = 3,
}

impl PressureLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Warning => "WARNING",
            Self::Escalated => "ESCALATED",
            Self::Critical => "CRITICAL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProgressWatchdog {
    started_at: Instant,
    last_macro_progress_at: Instant,
    calls_since_macro_progress: u64,
    calls_since_rocket_progress: u64,
    calls_since_last_emit: u64,
    last_emit_at: Option<Instant>,

    // Research stagnation state
    researched_count: Option<i64>,
    current_research: Option<String>,
    research_progress: f64,
    research_progress_last_moved_at: Option<Instant>,
    research_observed_stalled_secs: u64,
    stalled_research_packs: Vec<String>,
    active_labs: Option<i64>,
    total_labs: Option<i64>,
    missing_science_labs: i64,
    lab_utilization_degraded: bool,
    research_idle_since: Option<Instant>,
    consecutive_research_idle_polls: u64,
    ready_pack_techs: Vec<String>,
    next_science_pack: Option<String>,

    // Rocket / Space-Age progression state
    silo_researched: bool,
    silo_count: i64,
    rocket_parts_total: i64,
    space_platforms_count: i64,
    rocket_next_milestone: Option<String>,
    rocket_missing_summary: Vec<String>,
    rocket_part_bottlenecks: Vec<String>,
    rocket_stalled_since: Option<Instant>,

    // Persistent P0 survival crisis state
    no_fuel_boilers: i64,
    power_sat_pct: f64,
    boiler_fuel_deficit: Option<String>,
    empty_turrets: i64,
    p0_crisis_since: Option<Instant>,

    // Channel E: Commute ping-pong waste tracker (6-minute rolling window)
    recent_walks: VecDeque<(Instant, f64)>,
    recent_ops: VecDeque<(Instant, u64)>,

    // Channel F: Core raw-material foundation deficit tracker (iron/copper/coal/steel + depleted drills)
    foundation_deficits: Vec<String>,
    depleted_drills: i64,
    foundation_deficit_since: Option<Instant>,

    // Channel G: Empty roboport network (roboports deployed with 0 construction bots while ghosts pile up)
    empty_roboport_count: i64,
    empty_roboport_ghosts: i64,
    empty_roboport_unit: Option<i64>,
    empty_roboport_since: Option<Instant>,

    // Channel H: Immediate combat survival alert (AI Engineer actively taking damage / ambushed)
    under_attack_until: Option<Instant>,
    under_attack_detail: Option<String>,
    under_attack_retreat: Option<(f64, f64)>,
}

impl Default for ProgressWatchdog {
    fn default() -> Self {
        Self::new_at(Instant::now())
    }
}

impl ProgressWatchdog {
    pub fn new_at(now: Instant) -> Self {
        Self {
            started_at: now,
            last_macro_progress_at: now,
            calls_since_macro_progress: 0,
            calls_since_rocket_progress: 0,
            calls_since_last_emit: 0,
            last_emit_at: None,
            researched_count: None,
            current_research: None,
            research_progress: 0.0,
            research_progress_last_moved_at: None,
            research_observed_stalled_secs: 0,
            stalled_research_packs: Vec::new(),
            active_labs: None,
            total_labs: None,
            missing_science_labs: 0,
            lab_utilization_degraded: false,
            research_idle_since: None,
            consecutive_research_idle_polls: 0,
            ready_pack_techs: Vec::new(),
            next_science_pack: None,
            silo_researched: false,
            silo_count: 0,
            rocket_parts_total: 0,
            space_platforms_count: 0,
            rocket_next_milestone: None,
            rocket_missing_summary: Vec::new(),
            rocket_part_bottlenecks: Vec::new(),
            rocket_stalled_since: None,
            no_fuel_boilers: 0,
            power_sat_pct: 100.0,
            boiler_fuel_deficit: None,
            empty_turrets: 0,
            p0_crisis_since: None,
            recent_walks: VecDeque::new(),
            recent_ops: VecDeque::new(),
            foundation_deficits: Vec::new(),
            depleted_drills: 0,
            foundation_deficit_since: None,
            empty_roboport_count: 0,
            empty_roboport_ghosts: 0,
            empty_roboport_unit: None,
            empty_roboport_since: None,
            under_attack_until: None,
            under_attack_detail: None,
            under_attack_retreat: None,
        }
    }

    fn mark_macro_progress(&mut self, now: Instant) {
        self.last_macro_progress_at = now;
        self.calls_since_macro_progress = 0;
    }

    fn is_non_counting_meta_tool(tool: &str) -> bool {
        matches!(
            tool,
            "factorio_status"
                | "list_surfaces"
                | "list_players"
                | "blueprint_catalog"
                | "recipe_info"
                | "search_prototypes"
                | "item_info"
                | "locale_lookup"
        )
    }

    /// Passively absorb real factory/research/rocket/power telemetry from any MCP tool response.
    pub fn observe(&mut self, tool: &str, val: &Value, now: Instant) {
        if !Self::is_non_counting_meta_tool(tool) {
            self.calls_since_macro_progress = self.calls_since_macro_progress.saturating_add(1);
            if self.silo_researched && self.rocket_next_milestone.as_deref() != Some("ROCKET_OPERATIONAL") {
                self.calls_since_rocket_progress = self.calls_since_rocket_progress.saturating_add(1);
            }
            self.calls_since_last_emit = self.calls_since_last_emit.saturating_add(1);
        }

        // 1. Research state (from `research_status` or `factory_snapshot`)
        if tool == "research_status" || tool == "factory_snapshot" {
            let r_obj = if tool == "factory_snapshot" {
                val.get("research")
            } else {
                Some(val)
            };
            if let Some(ro) = r_obj {
                // Only update when this is a full status payload (not single-tech lookup)
                let is_full = ro.get("researched_count").and_then(Value::as_i64).is_some()
                    || ro.get("current_research").is_some()
                    || ro.get("current").is_some();
                if is_full {
                    if let Some(done) = ro.get("researched_count").and_then(Value::as_i64) {
                        if let Some(prev) = self.researched_count
                            && done > prev
                        {
                            self.mark_macro_progress(now);
                        }
                        if done > 0 || self.researched_count.is_none() {
                            self.researched_count = Some(done);
                        }
                    }

                    let cur = ro
                        .get("current_research")
                        .or_else(|| ro.get("current"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let prog = ro
                        .get("research_progress")
                        .or_else(|| ro.get("progress"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);

                    if cur.is_some() {
                        let same_tech = cur == self.current_research;
                        if same_tech && prog >= self.research_progress + 0.015 {
                            self.mark_macro_progress(now);
                        }
                        if !same_tech || prog >= self.research_progress + 0.005 || self.research_progress_last_moved_at.is_none() {
                            self.research_progress_last_moved_at = Some(now);
                            self.research_observed_stalled_secs = 0;
                        }
                        if let Some(st_s) = ro.get("stalled_seconds").and_then(Value::as_f64) {
                            let s_u64 = st_s.max(0.0) as u64;
                            if same_tech && prog < self.research_progress + 0.005 {
                                self.research_observed_stalled_secs = self.research_observed_stalled_secs.max(s_u64);
                            } else {
                                self.research_observed_stalled_secs = s_u64;
                            }
                        }
                        self.current_research = cur;
                        self.research_progress = prog;
                        self.research_idle_since = None;
                        self.consecutive_research_idle_polls = 0;

                        if let Some(pd) = ro.get("pack_diagnosis").filter(|v| v.is_object()) {
                            self.active_labs = pd.get("active_labs").and_then(Value::as_i64);
                            self.total_labs = pd
                                .get("lab_count")
                                .or_else(|| pd.get("labs_total"))
                                .or_else(|| pd.get("total_labs"))
                                .and_then(Value::as_i64);
                            self.missing_science_labs = pd
                                .get("missing_pack_labs")
                                .or_else(|| pd.get("stalled_labs"))
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            self.lab_utilization_degraded = pd
                                .get("lab_utilization_degraded")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let mut packs: Vec<String> = pd
                                .get("bottleneck_packs")
                                .or_else(|| pd.get("missing_in_labs"))
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|it| {
                                            it.as_str()
                                                .or_else(|| it.get("name").and_then(Value::as_str))
                                                .or_else(|| it.get("pack").and_then(Value::as_str))
                                        })
                                        .take(3)
                                        .map(ToOwned::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default();
                            if packs.is_empty()
                                && let Some(arr) = pd.get("unproduced_missing_packs").and_then(Value::as_array)
                            {
                                packs = arr
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .take(3)
                                    .map(ToOwned::to_owned)
                                    .collect();
                            }
                            self.stalled_research_packs = packs;
                        } else if tool == "factory_snapshot" {
                            let ms = val
                                .pointer("/factory/issues_by_status/missing_science_packs")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            self.missing_science_labs = ms;
                            if ms == 0 {
                                self.lab_utilization_degraded = false;
                                self.stalled_research_packs.clear();
                            }
                        }
                    } else {
                        self.current_research = None;
                        self.research_progress = 0.0;
                        self.research_progress_last_moved_at = None;
                        self.research_observed_stalled_secs = 0;
                        self.stalled_research_packs.clear();
                        self.lab_utilization_degraded = false;
                        self.missing_science_labs = 0;
                        if self.research_idle_since.is_none() {
                            self.research_idle_since = Some(now);
                        }
                        if tool == "research_status" {
                            self.consecutive_research_idle_polls =
                                self.consecutive_research_idle_polls.saturating_add(1);
                        }
                    }

                    if let Some(arr) = ro
                        .get("researchable_with_current_packs")
                        .and_then(Value::as_array)
                    {
                        self.ready_pack_techs = arr
                            .iter()
                            .filter_map(|it| it.get("name").and_then(Value::as_str))
                            .take(4)
                            .map(ToOwned::to_owned)
                            .collect();
                    } else if tool == "research_status" {
                        self.ready_pack_techs.clear();
                    }

                    if let Some(np) = ro
                        .pointer("/next_science_pack_unlocks/0/pack")
                        .and_then(Value::as_str)
                    {
                        self.next_science_pack = Some(np.to_owned());
                    } else if tool == "research_status" && self.current_research.is_some() {
                        self.next_science_pack = None;
                    }
                }
            }
        }

        // 2. Rocket / Space-Age progression (from `factory_snapshot`, `factory_health_check`, `research_status`)
        if let Some(rp) = val.get("rocket_progression").filter(|v| v.is_object()) {
            let researched = rp
                .get("silo_researched")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if researched {
                let silo_cnt = rp.get("silo_count").and_then(Value::as_i64).unwrap_or(0);
                let plat_cnt = rp
                    .get("space_platforms_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let parts_sum: i64 = rp
                    .get("silos")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| s.get("rocket_parts").and_then(Value::as_i64))
                            .sum()
                    })
                    .unwrap_or(0);
                let milestone = rp
                    .get("next_milestone")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);

                if (self.silo_researched && silo_cnt > self.silo_count)
                    || (self.silo_researched && parts_sum > self.rocket_parts_total)
                    || (self.silo_researched && plat_cnt > self.space_platforms_count)
                {
                    self.mark_macro_progress(now);
                    self.calls_since_rocket_progress = 0;
                    self.rocket_stalled_since = None;
                }

                self.silo_researched = true;
                self.silo_count = silo_cnt;
                self.rocket_parts_total = parts_sum;
                self.space_platforms_count = plat_cnt;
                self.rocket_next_milestone = milestone.clone();
                self.rocket_missing_summary = rp
                    .get("silo_missing_summary")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .take(5)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                self.rocket_part_bottlenecks = rp
                    .get("rocket_part_supply")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|r| r.get("bottleneck").and_then(Value::as_bool) == Some(true))
                            .filter_map(|r| r.get("name").and_then(Value::as_str))
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();

                if milestone.as_deref() == Some("ROCKET_OPERATIONAL") {
                    self.rocket_stalled_since = None;
                } else if self.rocket_stalled_since.is_none() {
                    self.rocket_stalled_since = Some(now);
                }
            }
        }

        // 3. Persistent P0 survival crisis state (`power_networks`, `factory_health_check`, `factory_snapshot`)
        let mut saw_survival = false;
        match tool {
            "power_networks" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .get("no_fuel_boiler_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let sat = val
                    .get("primary_network_satisfaction")
                    .or_else(|| val.get("active_min_satisfaction"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0);
                self.power_sat_pct = (sat * 100.0).clamp(0.0, 100.0);
                self.boiler_fuel_deficit = val
                    .pointer("/fuel_supply_deficits/0")
                    .and_then(|d| {
                        let it = d.get("item").and_then(Value::as_str)?;
                        let p = d.get("prod_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        let c = d.get("cons_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        Some(format!("{it} {p:.0}/{c:.0}/m"))
                    });
            }
            "factory_health_check" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .pointer("/machines/no_fuel_boilers")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.empty_turrets = val
                    .pointer("/empty_turrets/total")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if let Some(rd) = val.get("research_diagnosis").filter(|v| v.is_object()) {
                    self.active_labs = rd.get("active_labs").and_then(Value::as_i64);
                    self.total_labs = rd
                        .get("lab_count")
                        .or_else(|| rd.get("labs_total"))
                        .or_else(|| rd.get("total_labs"))
                        .and_then(Value::as_i64);
                    self.missing_science_labs = rd
                        .get("missing_pack_labs")
                        .or_else(|| rd.get("stalled_labs"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    self.lab_utilization_degraded = rd
                        .get("lab_utilization_degraded")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let packs: Vec<String> = rd
                        .get("bottleneck_packs")
                        .or_else(|| rd.get("missing_in_labs"))
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|it| {
                                    it.as_str()
                                        .or_else(|| it.get("name").and_then(Value::as_str))
                                        .or_else(|| it.get("pack").and_then(Value::as_str))
                                })
                                .take(3)
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    if !packs.is_empty() || !self.lab_utilization_degraded {
                        self.stalled_research_packs = packs;
                    }
                }
                if let Some(pws) = val.get("power_warnings").and_then(Value::as_array) {
                    let has_brownout = pws.iter().any(|w| {
                        matches!(
                            w.get("reason").and_then(Value::as_str),
                            Some("brownout" | "power_collapse")
                        )
                    });
                    if !has_brownout {
                        self.power_sat_pct = 100.0;
                    } else if self.power_sat_pct >= 95.0 {
                        self.power_sat_pct = 80.0;
                    }
                    self.boiler_fuel_deficit = pws
                        .iter()
                        .find(|w| w.get("reason").and_then(Value::as_str) == Some("fuel_supply_deficit"))
                        .and_then(|w| w.get("hint").and_then(Value::as_str))
                        .map(|s| s.chars().take(64).collect());
                }
            }
            "factory_snapshot" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .pointer("/factory/no_fuel_boilers")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.empty_turrets = val
                    .pointer("/factory/empty_turrets_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if let Some(sat) = val
                    .pointer("/economy/power/min_satisfaction")
                    .and_then(Value::as_f64)
                {
                    self.power_sat_pct = (sat * 100.0).clamp(0.0, 100.0);
                }
                self.boiler_fuel_deficit = val
                    .pointer("/economy/power/fuel_supply_deficit")
                    .and_then(|d| {
                        let it = d.get("item").and_then(Value::as_str)?;
                        let p = d.get("prod_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        let c = d.get("cons_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        Some(format!("{it} {p:.0}/{c:.0}/m"))
                    });
            }
            "ai_research" => {
                if val.get("ok").and_then(Value::as_bool) == Some(true)
                    && let Some(cr) = val.get("current_research").and_then(Value::as_str)
                    && !cr.is_empty()
                {
                    self.current_research = Some(cr.to_owned());
                    self.research_idle_since = None;
                    self.consecutive_research_idle_polls = 0;
                }
            }
            _ => {}
        }

        if saw_survival {
            let p0_active = self.no_fuel_boilers > 0
                || self.power_sat_pct < 95.0
                || self.empty_turrets > 0
                || self.boiler_fuel_deficit.is_some();
            if p0_active {
                if self.p0_crisis_since.is_none() {
                    self.p0_crisis_since = Some(now);
                }
            } else {
                self.p0_crisis_since = None;
            }
        }

        // 4. Channel E: Track walk trips vs productive ops over a 6-minute rolling window
        let win = Duration::from_secs(360);
        while let Some((ts, _)) = self.recent_walks.front() {
            if now.saturating_duration_since(*ts) > win {
                self.recent_walks.pop_front();
            } else {
                break;
            }
        }
        while let Some((ts, _)) = self.recent_ops.front() {
            if now.saturating_duration_since(*ts) > win {
                self.recent_ops.pop_front();
            } else {
                break;
            }
        }
        if tool == "ai_walk_to" {
            let d = val
                .get("walk_distance_tiles")
                .and_then(Value::as_f64)
                .unwrap_or(18.0);
            if d >= 6.0 {
                self.recent_walks.push_back((now, d));
            }
        } else if let Some(aw) = val.get("auto_walk_cost") {
            let d = aw.get("tiles").and_then(Value::as_f64).unwrap_or(0.0);
            if d >= 6.0 {
                self.recent_walks.push_back((now, d));
            }
        }
        let prod_ops: u64 = match tool {
            "ai_place" => val.get("placed_count").and_then(Value::as_u64).unwrap_or(1),
            "ai_build_blueprint" => val.get("placed_count").and_then(Value::as_u64).unwrap_or(4).max(1),
            "ai_mine" | "ai_configure" | "ai_rotate" | "ai_wire" | "ai_repair" | "ai_transfer"
            | "ai_flush_belt" | "ai_clear_area" | "ai_maintenance_sweep" | "ai_fetch_items" => 1,
            "code_mode" => val.get("calls_executed").and_then(Value::as_u64).unwrap_or(3).max(1),
            _ => 0,
        };
        if prod_ops > 0 {
            self.recent_ops.push_back((now, prod_ops));
        }

        // 5. Channel F: Core raw-material foundation deficits & depleted mining drills
        let mut saw_foundation = false;
        if tool == "production_stats" {
            let mut defs = Vec::new();
            if let Some(items) = val.get("items").and_then(Value::as_array) {
                for it in items {
                    let nm = it.get("name").and_then(Value::as_str).unwrap_or("");
                    if matches!(nm, "iron-plate" | "copper-plate" | "coal" | "steel-plate") {
                        let p = it.get("produced_per_min").and_then(Value::as_f64).unwrap_or(0.0);
                        let c = it.get("consumed_per_min").and_then(Value::as_f64).unwrap_or(0.0);
                        let net = it.get("net_per_min").and_then(Value::as_f64).unwrap_or(p - c);
                        if net <= -30.0 {
                            defs.push(format!("{nm} {net:.0}/m"));
                        }
                    }
                }
            }
            self.foundation_deficits = defs;
            saw_foundation = true;
        } else if tool == "factory_health_check" {
            self.depleted_drills = val
                .pointer("/machines/by_issue")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .find(|r| r.get("status").and_then(Value::as_str) == Some("no_minable_resources"))
                        .and_then(|r| r.get("count").and_then(Value::as_i64))
                })
                .unwrap_or(0);
            if let Some(ern) = val.get("empty_roboport_network").filter(|v| v.is_object()) {
                self.empty_roboport_count = ern.get("roboports").and_then(Value::as_i64).unwrap_or(0);
                self.empty_roboport_ghosts = ern.get("pending_ghosts").and_then(Value::as_i64).unwrap_or(0);
                self.empty_roboport_unit = ern.pointer("/sample_roboport/unit_number").and_then(Value::as_i64);
                if self.empty_roboport_since.is_none() {
                    self.empty_roboport_since = Some(now);
                }
            } else {
                self.empty_roboport_count = 0;
                self.empty_roboport_ghosts = 0;
                self.empty_roboport_unit = None;
                self.empty_roboport_since = None;
            }
            saw_foundation = true;
        } else if tool == "logistic_networks" {
            let mut rp = 0i64;
            let mut cb = 0i64;
            if let Some(nets) = val.get("networks").and_then(Value::as_array) {
                for n in nets {
                    rp += n
                        .get("cells_count")
                        .or_else(|| n.get("roboports"))
                        .or_else(|| n.get("cells").and_then(Value::as_array).map(|a| a.len() as i64).as_ref().map(|_| &Value::Null).and_then(|_| None))
                        .and_then(Value::as_i64)
                        .or_else(|| n.get("cells").and_then(Value::as_array).map(|a| a.len() as i64))
                        .unwrap_or(0);
                    cb += n
                        .get("all_construction_robots")
                        .or_else(|| n.get("construction_robots"))
                        .or_else(|| n.pointer("/robots/construction_total"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                }
            }
            if cb > 0 || rp == 0 {
                self.empty_roboport_count = 0;
                self.empty_roboport_ghosts = 0;
                self.empty_roboport_unit = None;
                self.empty_roboport_since = None;
            } else {
                self.empty_roboport_count = rp;
                if self.empty_roboport_since.is_none() {
                    self.empty_roboport_since = Some(now);
                }
            }
        } else if tool == "factory_snapshot" {
            self.depleted_drills = val
                .pointer("/factory/issues_by_status/no_minable_resources")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if self.empty_roboport_count > 0
                && let Some(g) = val.pointer("/factory/ghosts").and_then(Value::as_i64)
            {
                self.empty_roboport_ghosts = g;
            }
            saw_foundation = true;
        }
        if saw_foundation {
            if !self.foundation_deficits.is_empty() || self.depleted_drills >= 15 {
                if self.foundation_deficit_since.is_none() {
                    self.foundation_deficit_since = Some(now);
                }
            } else {
                self.foundation_deficit_since = None;
            }
        }

        // 6. Channel H: Immediate combat survival alert (AI Engineer under attack / taking damage)
        if tool == "ai_status" {
            if val.get("under_attack").and_then(Value::as_bool) == Some(true) {
                let hp = val.get("health").and_then(Value::as_f64).unwrap_or(0.0);
                let max_hp = val.get("max_health").and_then(Value::as_f64).unwrap_or(250.0);
                self.under_attack_until = Some(now + Duration::from_secs(25));
                self.under_attack_detail = Some(format!("AI Engineer taking enemy damage (hp {hp:.0}/{max_hp:.0})"));
                self.under_attack_retreat = val
                    .pointer("/combat_alert/retreat_position")
                    .and_then(|rp| Some((rp.get("x")?.as_f64()?, rp.get("y")?.as_f64()?)));
            } else if let (Some(hp), Some(max_hp)) = (
                val.get("health").and_then(Value::as_f64),
                val.get("max_health").and_then(Value::as_f64),
            ) && hp >= max_hp - 0.5
            {
                self.under_attack_until = None;
                self.under_attack_detail = None;
                self.under_attack_retreat = None;
            }
        } else if tool == "ai_walk_to" {
            let ab = val
                .get("aborted_reason")
                .or_else(|| val.get("reason"))
                .and_then(Value::as_str);
            if matches!(ab, Some("took_damage" | "enemy_proximity_brake")) {
                let hp = val.get("health").and_then(Value::as_f64).unwrap_or(200.0);
                self.under_attack_until = Some(now + Duration::from_secs(20));
                self.under_attack_detail = Some(format!(
                    "ai_walk_to aborted by {} (hp {hp:.0})",
                    ab.unwrap_or("combat")
                ));
                self.under_attack_retreat = val
                    .get("retreat_position")
                    .and_then(|rp| Some((rp.get("x")?.as_f64()?, rp.get("y")?.as_f64()?)));
            }
        }
    }

    /// Evaluate stagnation severity and return an escalating `_progress_pressure` object when
    /// the cadence gate allows injection.
    pub fn maybe_pressure(&mut self, tool: &str, now: Instant) -> Option<Value> {
        if Self::is_non_counting_meta_tool(tool) {
            return None;
        }

        let mut level = PressureLevel::None;
        let mut blockers: Vec<String> = Vec::new();
        let mut required_action: Option<String> = None;

        // Channel H (highest urgency): AI Engineer actively taking damage / ambushed!
        if let Some(until) = self.under_attack_until {
            if now < until {
                level = PressureLevel::Critical;
                let detail = self
                    .under_attack_detail
                    .as_deref()
                    .unwrap_or("AI Engineer under attack");
                blockers.push(format!(
                    "AI_ENGINEER_UNDER_ATTACK: {detail} — STOP read-only scanning and retreat to safety NOW!"
                ));
                required_action = Some(if let Some((rx, ry)) = self.under_attack_retreat {
                    format!("Retreat immediately via ai_walk_to(x={rx:.1}, y={ry:.1}, avoid_enemy_detour=false) or back to turret cover before resuming work!")
                } else {
                    "Retreat immediately toward base turret cover via ai_walk_to(...) and do NOT stand idle in spitter range!".into()
                });
            } else {
                self.under_attack_until = None;
                self.under_attack_detail = None;
                self.under_attack_retreat = None;
            }
        }

        // Channel A: Persistent P0 survival crisis (boilers out of fuel / brownout / empty turrets)
        if let Some(since) = self.p0_crisis_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let lv = if secs >= 480 {
                PressureLevel::Critical
            } else if secs >= 240 {
                PressureLevel::Escalated
            } else if secs >= 90 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let mut parts = Vec::new();
                if self.no_fuel_boilers > 0 {
                    parts.push(format!("{} boiler(s) out of fuel", self.no_fuel_boilers));
                }
                if self.power_sat_pct < 95.0 {
                    parts.push(format!("power brownout {:.0}%", self.power_sat_pct));
                }
                if let Some(ref fd) = self.boiler_fuel_deficit {
                    parts.push(format!("boiler fuel deficit ({fd})"));
                }
                if self.empty_turrets > 0 {
                    parts.push(format!("{} empty turret(s)", self.empty_turrets));
                }
                let msg = format!(
                    "P0_SURVIVAL_STALLED ({}m unresolved): {} — fix fuel/power/ammo BEFORE side-quests!",
                    secs / 60,
                    parts.join(", ")
                );
                if required_action.is_none() {
                    required_action = Some(if self.no_fuel_boilers > 0 || self.boiler_fuel_deficit.is_some() {
                        "Restore boiler coal supply / expand coal mining immediately via ai_transfer(types=['boiler'], refuel=...) or plan_mining_outpost.".into()
                    } else if self.empty_turrets > 0 {
                        "Restock empty turrets immediately via ai_maintenance_sweep(min_turret_ammo=10).".into()
                    } else {
                        "Expand power generation immediately to end brownout.".into()
                    });
                }
                blockers.push(msg);
            }
        }

        // Channel B: Research idle stagnation
        if let Some(since) = self.research_idle_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let idle_polls = self.consecutive_research_idle_polls;
            let has_ready = !self.ready_pack_techs.is_empty();
            let lv = if has_ready {
                if secs >= 360 || idle_polls >= 9 {
                    PressureLevel::Critical
                } else if secs >= 180 || idle_polls >= 6 {
                    PressureLevel::Escalated
                } else if secs >= 60 || idle_polls >= 3 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 1200 {
                PressureLevel::Critical
            } else if secs >= 600 || idle_polls >= 8 {
                PressureLevel::Escalated
            } else if secs >= 300 || idle_polls >= 4 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                if has_ready {
                    let quoted: Vec<String> = self
                        .ready_pack_techs
                        .iter()
                        .take(3)
                        .map(|t| format!("'{t}'"))
                        .collect();
                    let cmd = format!(
                        "ai_research(op='start', technologies=[{}], require_available_packs=true)",
                        quoted.join(", ")
                    );
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): {} CURRENT-PACK tech(s) can start RIGHT NOW with packs ALREADY in your factory (NOT waiting for military/purple!) -> {cmd}",
                        secs / 60,
                        self.ready_pack_techs.len()
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!("Call {cmd} immediately to restart idle labs!"));
                    }
                } else if let Some(ref np) = self.next_science_pack {
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): all current-pack techs finished — automate '{np}' to resume research!",
                        secs / 60
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!(
                            "Automate next science pack '{np}' (or launch first Space Platform if rocket-silo is unlocked)."
                        ));
                    }
                } else {
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): labs have no active research — call research_status() and queue a ready tech!",
                        secs / 60
                    ));
                    if required_action.is_none() {
                        required_action = Some("Call research_status() and queue research immediately.".into());
                    }
                }
            }
        } else if let Some(ref tech) = self.current_research
            && let Some(since) = self.research_progress_last_moved_at
        {
            // Channel B2: Active research frozen (e.g. stuck at 98% because labs are starved of blue/purple science!)
            // Combine local elapsed timer with Factorio-persisted `stalled_seconds` so MCP restarts don't erase a 40m freeze!
            let secs = now
                .saturating_duration_since(since)
                .as_secs()
                .max(self.research_observed_stalled_secs);
            let all_labs_dark = self.active_labs == Some(0) && self.total_labs.unwrap_or(0) > 0;
            let starved_labs = self.lab_utilization_degraded || self.missing_science_labs >= 4 || !self.stalled_research_packs.is_empty();
            let lv = if all_labs_dark {
                if secs >= 300 {
                    PressureLevel::Critical
                } else if secs >= 150 {
                    PressureLevel::Escalated
                } else if secs >= 60 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if starved_labs {
                if secs >= 420 {
                    PressureLevel::Critical
                } else if secs >= 240 {
                    PressureLevel::Escalated
                } else if secs >= 120 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 480 {
                PressureLevel::Escalated
            } else if secs >= 240 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let pct = (self.research_progress * 100.0).clamp(0.0, 100.0);
                let lab_desc = match (self.active_labs, self.total_labs) {
                    (Some(a), Some(t)) if t > 0 => format!(" ({a}/{t} labs active)"),
                    _ if self.missing_science_labs > 0 => {
                        format!(" ({} labs missing science packs)", self.missing_science_labs)
                    }
                    _ => String::new(),
                };
                if let Some(first_pack) = self.stalled_research_packs.first() {
                    let plist = self.stalled_research_packs.join(", ");
                    let cmd = format!(
                        "diagnose_product(item='{first_pack}') + trace_item_flow(item='{first_pack}')"
                    );
                    blockers.push(format!(
                        "RESEARCH_PROGRESS_STALLED ({}m frozen at {:.1}% on '{tech}'{lab_desc}): bottleneck pack(s) [{plist}] — run {cmd} to restore lab feed immediately!",
                        secs / 60,
                        pct
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!(
                            "Unblock starved science pack '{first_pack}' via {cmd} so '{tech}' ({pct:.1}%) finishes!"
                        ));
                    }
                } else {
                    blockers.push(format!(
                        "RESEARCH_PROGRESS_STALLED ({}m frozen at {:.1}% on '{tech}'{lab_desc}): run research_status() + diagnose_product on missing science pack(s) to unblock labs!",
                        secs / 60,
                        pct
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!(
                            "Call research_status() to inspect pack_diagnosis.bottleneck_packs and restore science feed for '{tech}' ({pct:.1}%)."
                        ));
                    }
                }
            }
        }

        // Channel C: Post-rocket-silo launch milestone stagnation (tracked independently of side-tech research!)
        if self.silo_researched
            && self.rocket_next_milestone.as_deref() != Some("ROCKET_OPERATIONAL")
            && let Some(since) = self.rocket_stalled_since
        {
            let secs = now.saturating_duration_since(since).as_secs();
            let calls = self.calls_since_rocket_progress;
            let lv = if secs >= 900 || calls >= 80 {
                PressureLevel::Critical
            } else if secs >= 480 || calls >= 45 {
                PressureLevel::Escalated
            } else if secs >= 180 || calls >= 20 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let ms = self
                    .rocket_next_milestone
                    .as_deref()
                    .unwrap_or("BUILD_ROCKET_SILO");
                let detail = if self.silo_count == 0 {
                    if self.rocket_missing_summary.is_empty() {
                        "0 silos built (materials ready — craft & place rocket-silo NOW)".into()
                    } else {
                        format!(
                            "0 silos built; missing BOM: {}",
                            self.rocket_missing_summary.join(", ")
                        )
                    }
                } else if !self.rocket_part_bottlenecks.is_empty() {
                    format!(
                        "{} silo(s) built, parts={}, bottleneck(s): {}",
                        self.silo_count,
                        self.rocket_parts_total,
                        self.rocket_part_bottlenecks.join(", ")
                    )
                } else {
                    format!(
                        "{} silo(s), parts={}, platforms={} — load payload & launch!",
                        self.silo_count, self.rocket_parts_total, self.space_platforms_count
                    )
                };
                blockers.push(format!(
                    "ROCKET_MILESTONE_STALLED ({}m / {} calls without macro progress, milestone={ms}): {detail} — STOP looping on mall upgrades or minor belt polish!",
                    secs / 60,
                    calls
                ));
                if required_action.is_none() {
                    required_action = Some(format!(
                        "Suspend non-P0 side-quests (mall/belt polish) and execute rocket milestone {ms}: {detail}."
                    ));
                }
            }
        }

        // Channel D2: Core raw-material foundation deficits & depleted mining drills
        if let Some(since) = self.foundation_deficit_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let lv = if secs >= 600 {
                PressureLevel::Escalated
            } else if secs >= 240 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let mut fparts = self.foundation_deficits.clone();
                if self.depleted_drills >= 15 {
                    fparts.push(format!("{} depleted mining drills", self.depleted_drills));
                }
                blockers.push(format!(
                    "FOUNDATION_DEFICIT ({}m): {} — stabilize raw ore/smelting/coal supply & check belt overload (`scan_belt_lines(anomalies_only=true)` + `diagnose_product` producer_clusters/belt_limits) BEFORE expanding downstream lines!",
                    secs / 60,
                    fparts.join(", ")
                ));
                if required_action.is_none() {
                    required_action = Some(
                        "Recycle depleted drills & fix deficient/belt-overloaded smelting lines (`scan_belt_lines(anomalies_only=true)` + `diagnose_product`) before new tech expansion."
                            .into(),
                    );
                }
            }
        }

        // Channel G: Empty roboport network (roboports powered/deployed but 0 construction bots while ghosts pile up)
        if let Some(since) = self.empty_roboport_since
            && self.empty_roboport_count > 0
            && self.empty_roboport_ghosts >= 10
        {
            let secs = now.saturating_duration_since(since).as_secs();
            let lv = if secs >= 300 && self.empty_roboport_ghosts >= 60 {
                PressureLevel::Critical
            } else if secs >= 240 && self.empty_roboport_ghosts >= 30 {
                PressureLevel::Escalated
            } else if secs >= 90 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let u_hint = self
                    .empty_roboport_unit
                    .map(|u| format!(" (e.g. unit_number={u})"))
                    .unwrap_or_default();
                blockers.push(format!(
                    "EMPTY_ROBOPORT_NETWORK ({}m): {} roboport(s) deployed with 0 construction-robots while {} ghost(s) sit unbuilt — insert construction-robot(s) into a roboport{u_hint} so bots build & auto-repair!",
                    secs / 60,
                    self.empty_roboport_count,
                    self.empty_roboport_ghosts
                ));
                if required_action.is_none() {
                    required_action = Some(format!(
                        "Craft or fetch construction-robot(s) and insert them into a roboport{u_hint} via ai_transfer to unlock automated ghost construction & repair."
                    ));
                }
            }
        }

        // Channel E: Commute ping-pong waste (long walks doing only 1-2 ops per trip!)
        let walk_trips = self.recent_walks.len() as u64;
        let walk_tiles: f64 = self.recent_walks.iter().map(|(_, d)| *d).sum();
        let total_ops: u64 = self.recent_ops.iter().map(|(_, n)| *n).sum();
        let ops_per_walk = if walk_trips > 0 {
            total_ops as f64 / walk_trips as f64
        } else {
            99.0
        };
        if walk_trips >= 5 && walk_tiles >= 120.0 && ops_per_walk < 2.2 {
            let lv = if walk_trips >= 9 && walk_tiles >= 240.0 && ops_per_walk < 1.5 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            level = level.max(lv);
            blockers.push(format!(
                "COMMUTE_PING_PONG_WASTE (last 6m: walked {:.0} tiles across {} trips, only {:.1} ops/trip): STOP walking across the base for 1-2 actions! If logistic-robotics is unlocked, configure `ai_personal_logistics(action='set', ...)` so logistic robots auto-restock staples & auto-trash ore/wood; otherwise fetch the ENTIRE zone BOM in ONE ai_fetch_items(round_to_stacks=true) trip, batch ALL nearby builds/repairs/wiring in ONE code_mode script, and use ai_walk_to(wait=false) + ai_craft(wait=false).",
                walk_tiles, walk_trips, ops_per_walk
            ));
            if required_action.is_none() {
                required_action = Some(
                    "Set up ai_personal_logistics (once logistic-robotics is unlocked) or fetch full zone BOM + building staples in ONE ai_fetch_items(round_to_stacks=true) call and execute the whole zone in ONE batched code_mode script."
                        .into(),
                );
            }
        }

        // Channel D: General macro-velocity stagnation (long call streak with zero research/rocket advance)
        let macro_stall_secs = now
            .saturating_duration_since(self.last_macro_progress_at)
            .as_secs();
        if level == PressureLevel::None
            && macro_stall_secs >= 900
            && self.calls_since_macro_progress >= 50
            && now.saturating_duration_since(self.started_at) >= Duration::from_secs(900)
        {
            level = if macro_stall_secs >= 1500 && self.calls_since_macro_progress >= 90 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            blockers.push(format!(
                "LOW_MACRO_VELOCITY ({}m / {} calls with 0 tech or rocket milestone advances) — stop micro-tweaking and finish the next strategic milestone!",
                macro_stall_secs / 60,
                self.calls_since_macro_progress
            ));
            required_action = Some(
                "Run factory_snapshot() + research_status() and push the next tech tier or rocket launch instead of minor side-quests."
                    .into(),
            );
        }

        if level == PressureLevel::None || blockers.is_empty() {
            return None;
        }

        // Cadence gate: anti-spam at Warning, frequent at Escalated, EVERY call at Critical!
        let since_emit_secs = self
            .last_emit_at
            .map(|t| now.saturating_duration_since(t).as_secs())
            .unwrap_or(u64::MAX);
        let should_emit = match level {
            PressureLevel::None => false,
            PressureLevel::Warning => self.calls_since_last_emit >= 4 || since_emit_secs >= 45,
            PressureLevel::Escalated => self.calls_since_last_emit >= 2 || since_emit_secs >= 20,
            PressureLevel::Critical => true,
        };
        if !should_emit {
            return None;
        }

        self.calls_since_last_emit = 0;
        self.last_emit_at = Some(now);

        Some(json!({
            "level": level.as_str(),
            "stagnation_secs": macro_stall_secs,
            "calls_since_macro_progress": self.calls_since_macro_progress,
            "blockers": blockers,
            "required_action": required_action.unwrap_or_else(|| "Execute the highest-priority blocker above immediately.".into()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escalates_on_idle_labs_with_ready_current_pack_techs_and_clears_on_start() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let rs = json!({
            "researched_count": 95,
            "current_research": null,
            "research_progress": 0.0,
            "researchable_with_current_packs": [
                {"name": "battery-mk2-equipment"},
                {"name": "personal-roboport-equipment"}
            ]
        });
        wd.observe("research_status", &rs, t0);
        assert!(wd.maybe_pressure("ai_status", t0 + Duration::from_secs(10)).is_none());

        // 70s idle with ready current-pack techs -> WARNING with exact ai_research command
        let p1 = wd
            .maybe_pressure("ai_walk_to", t0 + Duration::from_secs(70))
            .expect("expected WARNING pressure");
        assert_eq!(p1["level"], "WARNING");
        assert!(p1["required_action"]
            .as_str()
            .unwrap()
            .contains("battery-mk2-equipment"));

        // 400s idle -> CRITICAL on every call
        let p3 = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(400))
            .expect("expected CRITICAL pressure");
        assert_eq!(p3["level"], "CRITICAL");
        let p3_next = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(401))
            .expect("CRITICAL must fire on every call");
        assert_eq!(p3_next["level"], "CRITICAL");

        // Starting research immediately clears research-idle pressure
        wd.observe(
            "ai_research",
            &json!({"ok": true, "current_research": "battery-mk2-equipment"}),
            t0 + Duration::from_secs(405),
        );
        assert!(wd.maybe_pressure("ai_place", t0 + Duration::from_secs(406)).is_none());
    }

    #[test]
    fn escalates_when_rocket_silo_unlocked_but_zero_silos_across_many_calls() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let snap = json!({
            "research": {"researched_count": 95, "current_research": "mining-productivity-2", "research_progress": 0.1},
            "rocket_progression": {
                "silo_researched": true,
                "silo_count": 0,
                "space_platforms_count": 0,
                "next_milestone": "COLLECT_ROCKET_SILO_BOM",
                "silo_missing_summary": ["steel-plate -500", "concrete -1000"]
            }
        });
        wd.observe("factory_snapshot", &snap, t0);

        // Simulate 82 side-quest calls PLUS side-tech progress ticks — rocket stall must NOT be masked!
        for i in 0..82 {
            wd.observe("ai_place", &json!({"ok": true}), t0 + Duration::from_secs(30));
            if i == 40 {
                wd.observe(
                    "research_status",
                    &json!({"researched_count": 96, "current_research": "weapon-shooting-speed-3", "research_progress": 0.25}),
                    t0 + Duration::from_secs(35),
                );
            }
        }
        let crit = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(60))
            .expect("expected CRITICAL rocket stagnation pressure");
        assert_eq!(crit["level"], "CRITICAL");
        assert!(crit["blockers"][0]
            .as_str()
            .unwrap()
            .contains("ROCKET_MILESTONE_STALLED"));

        // Building a rocket silo resets macro progress & clears CRITICAL stall
        let snap_built = json!({
            "rocket_progression": {
                "silo_researched": true,
                "silo_count": 1,
                "space_platforms_count": 0,
                "next_milestone": "SCALE_ROCKET_PARTS"
            }
        });
        wd.observe("factory_snapshot", &snap_built, t0 + Duration::from_secs(65));
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(70))
            .is_none());
    }

    #[test]
    fn flags_commute_ping_pong_waste_and_foundation_deficits() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // 6 long walks with only 1 op total -> COMMUTE_PING_PONG_WASTE
        for i in 0..6 {
            wd.observe(
                "ai_walk_to",
                &json!({"arrived": true, "walk_distance_tiles": 35.0}),
                t0 + Duration::from_secs(10 * i),
            );
        }
        wd.observe("ai_place", &json!({"placed_count": 1}), t0 + Duration::from_secs(65));
        let p = wd
            .maybe_pressure("ai_walk_to", t0 + Duration::from_secs(70))
            .expect("expected commute waste pressure");
        assert!(p["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("COMMUTE_PING_PONG_WASTE")));

        // Sustained core deficit + depleted drills -> FOUNDATION_DEFICIT
        wd.observe(
            "production_stats",
            &json!({"items": [{"name": "iron-plate", "produced_per_min": 500.0, "consumed_per_min": 640.0, "net_per_min": -140.0}]}),
            t0,
        );
        wd.observe(
            "factory_snapshot",
            &json!({"factory": {"issues_by_status": {"no_minable_resources": 31}}}),
            t0,
        );
        let p2 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(300))
            .expect("expected foundation deficit pressure");
        assert!(p2["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("FOUNDATION_DEFICIT")));
    }

    #[test]
    fn escalates_when_active_research_is_frozen_due_to_missing_science_packs() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let rs = json!({
            "researched_count": 96,
            "current_research": "worker-robots-speed-3",
            "research_progress": 0.98,
            "stalled_seconds": 2580.0,
            "pack_diagnosis": {
                "lab_count": 14,
                "active_labs": 0,
                "missing_pack_labs": 14,
                "lab_utilization_degraded": true,
                "bottleneck_packs": [{"name": "chemical-science-pack", "labs_missing": 14, "total_labs": 14, "in_labs": 0, "prod_1m": 0.0}]
            }
        });
        wd.observe("research_status", &rs, t0);
        // Even 1s after MCP restart, Factorio-persisted stalled_seconds=2580s triggers IMMEDIATE CRITICAL naming chemical-science-pack!
        let p_imm = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(1))
            .expect("expected immediate CRITICAL from persisted stalled_seconds");
        assert_eq!(p_imm["level"], "CRITICAL");
        assert!(p_imm["blockers"][0]
            .as_str()
            .unwrap()
            .contains("RESEARCH_PROGRESS_STALLED"));
        assert!(p_imm["required_action"]
            .as_str()
            .unwrap()
            .contains("chemical-science-pack"));

        // Progress advances + labs recover -> clears pressure
        let rs_ok = json!({
            "researched_count": 96,
            "current_research": "worker-robots-speed-3",
            "research_progress": 0.995,
            "stalled_seconds": 0.0,
            "pack_diagnosis": {
                "lab_count": 14,
                "active_labs": 12,
                "missing_pack_labs": 0,
                "lab_utilization_degraded": false,
                "bottleneck_packs": []
            }
        });
        wd.observe("research_status", &rs_ok, t0 + Duration::from_secs(5));
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(10))
            .is_none());
    }

    #[test]
    fn escalates_empty_roboport_network_with_pending_ghosts() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "factory_health_check",
            &json!({
                "machines": {"no_fuel_boilers": 0, "by_issue": []},
                "empty_turrets": {"total": 0},
                "empty_roboport_network": {
                    "roboports": 6,
                    "construction_bots": 0,
                    "logistic_bots": 0,
                    "pending_ghosts": 106,
                    "sample_roboport": {"unit_number": 9001}
                }
            }),
            t0,
        );
        let p1 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(120))
            .expect("expected empty roboport warning");
        assert_eq!(p1["level"], "WARNING");
        assert!(p1["blockers"][0]
            .as_str()
            .unwrap()
            .contains("EMPTY_ROBOPORT_NETWORK"));

        // Inserting construction robots clears the alert
        wd.observe(
            "logistic_networks",
            &json!({
                "networks": [{"cells_count": 6, "all_construction_robots": 25}]
            }),
            t0 + Duration::from_secs(130),
        );
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(135))
            .is_none());
    }

    #[test]
    fn immediate_critical_pressure_when_engineer_under_attack() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "ai_status",
            &json!({
                "active": true,
                "health": 180.0,
                "max_health": 250.0,
                "under_attack": true,
                "combat_alert": {
                    "seconds_ago": 0.5,
                    "last_damage": 24.0,
                    "evading": true,
                    "retreat_position": {"x": -160.0, "y": -140.0}
                }
            }),
            t0,
        );
        // Must fire CRITICAL immediately on the very next read-only call (e.g. audit_belt_network)!
        let p = wd
            .maybe_pressure("audit_belt_network", t0 + Duration::from_secs(1))
            .expect("expected immediate combat survival pressure");
        assert_eq!(p["level"], "CRITICAL");
        assert!(p["blockers"][0]
            .as_str()
            .unwrap()
            .contains("AI_ENGINEER_UNDER_ATTACK"));
        assert!(p["required_action"]
            .as_str()
            .unwrap()
            .contains("-160.0"));

        // Full health clears alert
        wd.observe(
            "ai_status",
            &json!({"active": true, "health": 250.0, "max_health": 250.0, "under_attack": false}),
            t0 + Duration::from_secs(10),
        );
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(11))
            .is_none());
    }
}
