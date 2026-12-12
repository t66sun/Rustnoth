//! The per-side scenario counters used by the desktop Statistics dialog.
use crate::{combat::ResolvedBlow, unit_type::UnitType};
use super::FixedMatch;
use crate::wml::Node;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitCounts {
    pub kinds: BTreeMap<String, u32>,
    pub value: i64,
}

impl UnitCounts {
    pub(super) fn add(&mut self, unit: &UnitType) {
        *self.kinds.entry(unit.id.clone()).or_default() += 1;
        self.value += i64::from(unit.cost);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CombatCounts {
    pub damage: i64,
    /// Hundredths, from the capped potential damage of each attempted strike.
    pub expected_damage: i64,
    /// Chance to hit, mapped to (strikes, hits).
    pub chances: BTreeMap<u8, (u32, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideStatistics {
    pub recruits: UnitCounts,
    pub recalls: UnitCounts,
    pub advancements: UnitCounts,
    pub losses: UnitCounts,
    pub kills: UnitCounts,
    /// Inflicted, taken.
    pub overall: [CombatCounts; 2],
    pub turn: [CombatCounts; 2],
}

impl SideStatistics {
    /// Combine counts before computing percentages. A campaign has no current turn.
    pub fn total<'a>(levels: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut total = Self::default();
        for level in levels {
            for (dst, src) in [
                (&mut total.recruits, &level.recruits),
                (&mut total.recalls, &level.recalls),
                (&mut total.advancements, &level.advancements),
                (&mut total.losses, &level.losses),
                (&mut total.kills, &level.kills),
            ] {
                dst.value += src.value;
                for (kind, count) in &src.kinds {
                    *dst.kinds.entry(kind.clone()).or_default() += count;
                }
            }
            for (dst, src) in total.overall.iter_mut().zip(&level.overall) {
                dst.damage += src.damage;
                dst.expected_damage += src.expected_damage;
                for (&chance, &(attempts, hits)) in &src.chances {
                    let entry = dst.chances.entry(chance).or_default();
                    entry.0 += attempts;
                    entry.1 += hits;
                }
            }
        }
        total
    }
}

pub(super) struct LevelStatistics {
    pub name: String,
    pub save_id: String,
    pub stats: SideStatistics,
}

// Only completed scenarios enter the starting roster. Current counters are
// reconstructed from commands, including undo and replay, as before.
impl LevelStatistics {
    pub fn write(&self) -> Node {
        let mut node = Node::default();
        node.set_literal("name", &self.name);
        node.set_literal("save_id", &self.save_id);
        let s = &self.stats;
        for (tag, counts) in [("recruits", &s.recruits), ("recalls", &s.recalls),
            ("advancements", &s.advancements), ("losses", &s.losses), ("kills", &s.kills)]
        {
            let mut group = Node::default();
            group.set_literal("value", counts.value);
            for (id, count) in &counts.kinds {
                let mut kind = Node::default();
                kind.set_literal("type", id);
                kind.set_literal("count", count);
                group.children.push(("unit".into(), kind));
            }
            node.children.push((tag.into(), group));
        }
        for (tag, counts) in ["inflicted", "taken"].into_iter().zip(&s.overall) {
            let mut group = Node::default();
            group.set_literal("damage", counts.damage);
            group.set_literal("expected", counts.expected_damage);
            for (chance, (attempts, hits)) in &counts.chances {
                let mut bucket = Node::default();
                bucket.set_literal("chance", chance);
                bucket.set_literal("attempts", attempts);
                bucket.set_literal("hits", hits);
                group.children.push(("strike".into(), bucket));
            }
            node.children.push((tag.into(), group));
        }
        node
    }

    pub fn read(node: &Node) -> Option<Self> {
        let mut stats = SideStatistics::default();
        let child = |tag: &str| node.children.iter().find(|(key, _)| key == tag).map(|(_, n)| n);
        for (tag, counts) in [("recruits", &mut stats.recruits), ("recalls", &mut stats.recalls),
            ("advancements", &mut stats.advancements), ("losses", &mut stats.losses), ("kills", &mut stats.kills)]
        {
            let group = child(tag)?;
            counts.value = group.attribute("value")?.parse().ok()?;
            for (_, unit) in &group.children {
                counts.kinds.insert(unit.attribute("type")?.into(), unit.attribute("count")?.parse().ok()?);
            }
        }
        for (tag, counts) in ["inflicted", "taken"].into_iter().zip(&mut stats.overall) {
            let group = child(tag)?;
            counts.damage = group.attribute("damage")?.parse().ok()?;
            counts.expected_damage = group.attribute("expected")?.parse().ok()?;
            for (_, strike) in &group.children {
                let chance: u8 = strike.attribute("chance")?.parse().ok()?;
                let attempts = strike.attribute("attempts")?.parse().ok()?;
                let hits = strike.attribute("hits")?.parse().ok()?;
                if chance > 100 || hits > attempts { return None; }
                counts.chances.insert(chance, (attempts, hits));
            }
        }
        Some(Self { name: node.attribute("name")?.into(), save_id: node.attribute("save_id")?.into(), stats })
    }
}

impl FixedMatch<'_> {
    pub fn enable_statistics(&mut self) {
        self.statistics.resize_with(self.scenario.sides.len(), Default::default);
    }

    pub fn statistics(&self, viewer: usize) -> Option<&SideStatistics> {
        self.statistics.get(viewer.checked_sub(1)?)
    }
}

#[test]
fn campaign_totals_keep_unit_costs_and_combine_strikes_by_chance_after_loading() {
    let mut first = SideStatistics::default();
    first.recruits.kinds.insert("Elvish Archer".into(), 2);
    first.recruits.value = 34;
    first.overall[0].damage = 19;
    first.overall[0].expected_damage = 1725;
    first.overall[1].chances.insert(60, (5, 3));
    let level = LevelStatistics { name: "River".into(), save_id: "scouts".into(), stats: first };
    let mut bytes = Vec::new();
    crate::wml_emit::write_translatable_config(&mut bytes, &level.write()).unwrap();
    let restored = LevelStatistics::read(&crate::wml::parse(bytes).unwrap()).unwrap();
    assert_eq!(restored.stats, level.stats);
    let mut current = SideStatistics::default();
    current.recruits.kinds.insert("Elvish Archer".into(), 1);
    current.recruits.value = 17;
    current.turn[1].damage = 6;
    current.overall[1].chances.insert(60, (3, 1));
    current.overall[1].chances.insert(70, (1, 1));
    let total = SideStatistics::total([&restored.stats, &current]);
    assert_eq!(total.recruits.kinds["Elvish Archer"], 3);
    assert_eq!(total.recruits.value, 51);
    assert_eq!(total.overall[1].chances, BTreeMap::from([(60, (8,4)), (70, (1,1))]));
    assert_eq!(total.turn[1].damage, 0);
}

pub(super) fn record_fight(stats: &mut [SideStatistics], units: [(usize, &UnitType, u32); 2], blows: &[ResolvedBlow]) {
    let mut previous = units.map(|(_, _, hp)| hp);
    for blow in blows {
        let striker = usize::from(blow.retaliation);
        let target = 1-striker;
        let drain = i64::from(blow.remaining_hp[striker]) - i64::from(previous[striker]);
        for (index, &(side, _, _)) in units.iter().enumerate() {
            let direction = usize::from(index != striker);
            let s = &mut stats[side-1];
            for counters in [&mut s.turn, &mut s.overall] {
                let tally = &mut counters[direction];
                tally.damage += i64::from(blow.lost_hp);
                tally.expected_damage += i64::from(blow.potential_damage) * i64::from(blow.chance);
                let (strikes,hits) = tally.chances.entry(blow.chance).or_default();
                *strikes += 1;
                *hits += u32::from(blow.hit);
                counters[1-direction].damage -= drain;
            }
        }
        if blow.remaining_hp[target] == 0 {
            stats[units[target].0-1].losses.add(units[target].1);
            stats[units[striker].0-1].kills.add(units[target].1);
        }
        previous = blow.remaining_hp;
    }
}
