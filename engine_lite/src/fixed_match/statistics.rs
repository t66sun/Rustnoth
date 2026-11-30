//! The per-side scenario counters used by the desktop Statistics dialog.
use crate::{combat::ResolvedBlow, unit_type::UnitType};
use super::FixedMatch;
use std::collections::BTreeMap;

#[derive(Default)]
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

#[derive(Default)]
pub struct CombatCounts {
    pub damage: i64,
    /// Hundredths, from the capped potential damage of each attempted strike.
    pub expected_damage: i64,
    /// Chance to hit, mapped to (strikes, hits).
    pub chances: BTreeMap<u8, (u32, u32)>,
}

#[derive(Default)]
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

impl FixedMatch<'_> {
    pub fn enable_statistics(&mut self) {
        self.statistics.resize_with(self.scenario.sides.len(), Default::default);
    }

    pub fn statistics(&self, viewer: usize) -> Option<&SideStatistics> {
        self.statistics.get(viewer.checked_sub(1)?)
    }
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
