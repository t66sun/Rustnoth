//! Campaign treasury settlement and transfer between scenarios.

use std::collections::{BTreeMap, BTreeSet};
use crate::board::{Battlefield, BoardError, Veteran};
use crate::{hex::Hex, income::DEFAULT_BASE_INCOME, scenario_sides::bool_attribute, wml::{Node, Value}};
use super::FixedMatch;
use super::statistics::{LevelStatistics, SideStatistics};

/// Unclaimed treasuries for the current campaign route. Used by the scenario loader.
#[derive(Default)]
pub struct CampaignGold(BTreeMap<String, (i64, bool)>);

/// Referee-owned state of the current desktop campaign route.
#[derive(Default)]
pub struct CampaignCarryover {
    pub gold: CampaignGold,
    units: BTreeMap<String, Vec<Veteran>>,
    successor_seed: Option<u32>,
    statistics: Vec<LevelStatistics>,
}

impl CampaignCarryover {
    /// A checkpoint stores the current board's seed separately. Rotate only
    /// when the referee has actually settled its predecessor.
    pub fn scenario_seed(&self, opening_seed: u32) -> u32 {
        self.successor_seed.unwrap_or(opening_seed)
    }
    /// Matched gold is already baked into the selected scenario's WML. Save
    /// unclaimed treasuries for sides that rejoin the route in a later scenario.
    pub fn replay_roster(&self) -> Node {
        let mut roster = Node::default();
        for level in &self.statistics {
            roster.children.push(("statistics".into(), level.write()));
        }
        for (id, (amount, add)) in &self.gold.0 {
            let mut treasury = Node::default();
            treasury.set_literal("save_id", id);
            treasury.set_literal("amount", amount);
            treasury.set_literal("add", add);
            roster.children.push(("treasury".into(), treasury));
        }
        for (id, units) in &self.units {
            let mut side = Node::default();
            side.set_literal("save_id", id);
            side.children.extend(units.iter().map(|v| ("unit".into(), v.replay_config())));
            roster.children.push(("side".into(), side));
        }
        roster
    }

    pub fn from_replay_roster(roster: &Node) -> Option<Self> {
        let mut route = Self::default();
        for (tag, side) in &roster.children {
            if tag == "statistics" {
                route.statistics.push(LevelStatistics::read(side)?);
                continue;
            }
            if tag == "treasury" {
                route.gold.0.insert(side.attribute("save_id")?.into(),
                    (side.attribute("amount")?.parse().ok()?, side.attribute("add")?.parse().ok()?));
                continue;
            }
            if tag != "side" { return None; }
            let id = side.attribute("save_id")?;
            let mut units = Vec::new();
            for (tag, unit) in &side.children {
                if tag != "unit" { return None; }
                units.push(Veteran::read_replay(unit)?);
            }
            route.units.insert(id.into(), units);
        }
        Some(route)
    }

    pub(crate) fn restore_units(&self, scenario: &Node, board: &mut Battlefield<'_>) -> Result<BTreeSet<String>, BoardError> {
        let mut claimed = BTreeSet::new();
        for (index, (_, side)) in scenario.children.iter().filter(|(tag, _)| tag == "side").enumerate() {
            if let Some(id) = save_id(side) && let Some(veterans) = self.units.get(id)
                && claimed.insert(id.to_owned()) {
                board.restore_veterans(index + 1, veterans)?;
            }
        }
        Ok(claimed)
    }

    pub(crate) fn finish_transfer(&mut self, claimed: BTreeSet<String>) {
        for id in claimed { self.units.remove(&id); }
    }
}

fn save_id(side: &Node) -> Option<&str> {
    side.attribute("save_id").filter(|id| !id.is_empty())
        .or_else(|| side.attribute("id").filter(|id| !id.is_empty()))
        .or_else(|| side.children.iter().find(|(tag, _)| tag == "leader")
            .and_then(|(_, leader)| leader.attribute("id")).filter(|id| !id.is_empty()))
}

impl CampaignGold {
    /// Consume each matching record before the next scenario's opening events.
    pub fn transfer_to(&mut self, scenario: &mut Node) {
        for (_, side) in scenario.children.iter_mut().filter(|(tag, _)| tag == "side") {
            let Some((retained, add)) = save_id(side).and_then(|id| self.0.remove(id)) else { continue };
            let minimum = side.attribute("gold").filter(|s| !s.is_empty())
                .map_or(100, |s| s.trim().parse::<i32>().unwrap_or(0)) as i64;
            let gold = if add && retained > 0 { minimum.saturating_add(retained) } else { minimum.max(retained) };
            side.attributes.insert("gold".into(), Value {
                text: gold.clamp(i32::MIN.into(), i32::MAX.into()).to_string(), translations: vec![],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wml;

    #[test]
    fn absent_sides_keep_their_treasury_and_transfer_once_above_the_minimum() {
        let mut gold = CampaignGold([("ally".into(), (67, false)), ("hero".into(), (-4, true))].into());
        let mut first = wml::parse("[side]\nid=hero\ngold=30\n[/side]").unwrap();
        gold.transfer_to(&mut first);
        assert_eq!(first.children[0].1.attribute("gold"), Some("30"));
        let mut later = wml::parse("[side]\ngold=20\n[leader]\nid=ally\n[/leader]\n[/side]\n[side]\nid=ally\ngold=5\n[/side]").unwrap();
        gold.transfer_to(&mut later);
        assert_eq!(later.children[0].1.attribute("gold"), Some("67"));
        assert_eq!(later.children[1].1.attribute("gold"), Some("5"));
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GoldOverride {
    percentage: Option<i32>,
    add: Option<bool>,
    bonus: Option<f64>,
}

fn bonus(raw: &str) -> Option<f64> {
    match raw {
        "yes" | "true" => Some(1.0),
        "no" | "false" => Some(0.0),
        _ => raw.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
    }
}

impl GoldOverride {
    pub(crate) fn endlevel(cfg: &Node, sides: usize) -> Vec<Self> {
        let mut settings = Vec::with_capacity(sides);
        for side in 1..=sides {
            // The final [result] for a side takes precedence over the global command.
            let specific = cfg.children.iter().rev().find(|(tag, child)| tag == "result" &&
                child.attribute("side").and_then(|id| id.trim().parse().ok()) == Some(side));
            let value = |key| specific.and_then(|(_, child)| child.attribute(key)).or_else(|| cfg.attribute(key));
            settings.push(Self {
                percentage: value("carryover_percentage").and_then(|s| s.trim().parse().ok()),
                add: value("carryover_add").and_then(|s| match s {
                    "yes" | "true" => Some(true), "no" | "false" => Some(false), _ => None,
                }),
                bonus: value("bonus").and_then(bonus),
            });
        }
        settings
    }
}

#[derive(Debug)]
pub(crate) struct Treasury {
    save_id: Option<String>,
    statistics_id: Option<String>,
    percentage: i32,
    add: bool,
    bonus: f64,
    remove_on_defeat: bool,
}

impl Treasury {
    pub(crate) fn read(scenario: &Node, side: &Node) -> Self {
        let persistent = bool_attribute(side, "persistent", side.attribute("controller") == Some("human"));
        let fallback = |key| side.attribute(key).filter(|v| !v.is_empty()).or_else(|| scenario.attribute(key));
        Self {
            save_id: save_id(side).filter(|_| persistent && !bool_attribute(side, "lost", false)).map(str::to_owned),
            statistics_id: save_id(side).map(str::to_owned),
            percentage: fallback("carryover_percentage").and_then(|p| p.trim().parse().ok()).unwrap_or(80),
            add: matches!(fallback("carryover_add"), Some("yes" | "true")),
            bonus: side.attribute("carryover_bonus").and_then(bonus).unwrap_or(1.0),
            remove_on_defeat: bool_attribute(scenario, "remove_from_carryover_on_defeat", true),
        }
    }

    pub(crate) fn override_with(&mut self, settings: GoldOverride) {
        if let Some(value) = settings.percentage { self.percentage = value; }
        if let Some(value) = settings.add { self.add = value; }
        if let Some(value) = settings.bonus { self.bonus = value; }
    }
}

impl FixedMatch<'_> {
    fn statistics_id(&self, side: usize) -> String {
        self.scenario.treasuries[side-1].statistics_id.clone().unwrap_or_else(|| side.to_string())
    }

    pub fn prior_statistics<'a>(&self, route: &'a CampaignCarryover, viewer: usize)
        -> Vec<(&'a str, &'a SideStatistics)>
    {
        if self.statistics(viewer).is_none() { return Vec::new(); }
        let id = self.statistics_id(viewer);
        route.statistics.iter().filter(|level| level.save_id == id)
            .map(|level| (level.name.as_str(), &level.stats)).collect()
    }

    pub fn store_campaign_survivors(&self, campaign: &mut CampaignCarryover) {
        if self.next_scenario_after_victory().is_none() { return; }
        campaign.successor_seed = Some(self.rng.clone().next_u32());
        self.store_campaign_gold(&mut campaign.gold);
        for (side, treasury) in self.scenario.sides.iter().zip(&self.scenario.treasuries) {
            if side.controller == crate::scenario_sides::SideController::Human
                && let Some(stats) = self.statistics(side.side)
            {
                campaign.statistics.push(LevelStatistics {
                    name: self.scenario.name.clone(),
                    save_id: self.statistics_id(side.side),
                    stats: stats.clone(),
                });
            }
            let Some(id) = &treasury.save_id else { continue };
            if treasury.remove_on_defeat && !self.side_survives(side.side) { continue; }
            campaign.units.insert(id.clone(), self.scenario.board.surviving_veterans(side.side));
        }
    }

    /// The viewing side's settled gold, displayed only after a won scenario with a successor.
    pub fn retained_gold(&self, viewer: usize) -> Option<i64> {
        let treasury = self.scenario.treasuries.get(viewer.checked_sub(1)?)?;
        let id = treasury.save_id.as_ref()?;
        let mut settlement = CampaignGold::default();
        self.store_campaign_gold(&mut settlement);
        settlement.0.get(id).map(|&(amount, _)| amount)
    }

    /// Settle only when a player continues a won campaign scenario.
    pub fn store_campaign_gold(&self, campaign: &mut CampaignGold) {
        if self.next_scenario_after_victory().is_none() { return; }
        let map = self.scenario.board.map();
        let villages = (0..map.width()).flat_map(|x| (0..map.height()).map(move |y| Hex { x, y }))
            .filter(|&hex| map.terrain_at(hex).is_some_and(|code| self.rules.terrain.features(code).village))
            .count() as i64;
        let turns_left = self.scenario.last_round.map_or(0, |limit| limit.saturating_sub(self.current_round).max(0));
        for (side, treasury) in self.scenario.sides.iter().zip(&self.scenario.treasuries) {
            let Some(id) = &treasury.save_id else { continue };
            if treasury.remove_on_defeat && !self.side_survives(side.side) { continue; }
            let per_turn = villages * i64::from(side.village_gold) + i64::from(side.income_bonus) + i64::from(DEFAULT_BASE_INCOME);
            let early = (treasury.bonus * per_turn as f64 * f64::from(turns_left)) as i64;
            let scaled = (i128::from(self.gold[side.side - 1]) + i128::from(early)) * i128::from(treasury.percentage);
            let retained = (scaled + scaled.signum() * 50) / 100;
            campaign.0.insert(id.clone(), (retained.clamp(i64::MIN.into(), i64::MAX.into()) as i64, treasury.add));
        }
    }
}
