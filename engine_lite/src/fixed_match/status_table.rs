//! The public side settings and economic totals shown by Wesnoth's game_stats dialog.
use super::FixedMatch;
use crate::{income::{DEFAULT_BASE_INCOME, net_income}, observation::Observation, scenario_sides::{ShareVision, SideController}};

#[derive(Debug, PartialEq, Eq)]
pub struct StatusEconomy {
    pub gold: i64,
    pub villages: usize,
    pub map_villages: Option<usize>,
    pub units: usize,
    pub upkeep: i32,
    pub income: i64,
}

pub struct SideStatus {
    pub side: usize,
    pub controller: SideController,
    pub team: String,
    pub economy: Option<StatusEconomy>,
    pub starting_gold: i32,
    pub base_income: i32,
    pub village_gold: i32,
    pub village_support: i32,
    pub fog: bool,
    pub shroud: bool,
}

impl FixedMatch<'_> {
    pub fn status_table(&self, view: &Observation, controller: impl Fn(usize) -> SideController) -> Vec<SideStatus> {
        let Some(viewer) = view.side.checked_sub(1).and_then(|i| self.scenario.sides.get(i)) else { return Vec::new() };
        let clear = !viewer.fog && !viewer.shroud;
        let map_villages = clear.then(|| view.tiles.iter().filter(|t| self.rules.terrain.features(&t.terrain).village).count());
        self.scenario.sides.iter().filter(|team| !team.hidden).map(|team| {
            let controller = controller(team.side);
            // team::knows_upkeep gates the whole group of financial columns.
            let known = viewer.side == team.side || clear || !viewer.is_enemy(team)
                && (controller == SideController::Human
                    || viewer.share_vision != ShareVision::None && team.shroud
                    || viewer.share_vision == ShareVision::All && team.fog);
            let economy = known.then(|| {
                let (villages, upkeep) = self.side_costs(team.side);
                StatusEconomy {
                    gold: self.gold[team.side - 1], villages, map_villages,
                    units: self.scenario.board.units().filter(|(_, u)| u.side == team.side).count(),
                    upkeep, income: net_income(team, DEFAULT_BASE_INCOME, villages, upkeep),
                }
            });
            let team_name = if team.user_team_name.is_empty() {
                if team.team_names.is_empty() { team.side.to_string() } else { team.team_names.join(",") }
            } else { team.user_team_name.clone() };
            SideStatus {
                side: team.side, controller, team: team_name, economy, starting_gold: team.starting_gold,
                base_income: DEFAULT_BASE_INCOME + team.income_bonus, village_gold: team.village_gold,
                village_support: team.village_support, fog: team.fog, shroud: team.shroud,
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario_bundle::Bundle;

    #[test]
    fn status_table_respects_fog_and_the_current_hidden_side_flag() {
        let source = |fog: &str| format!(r#"
[units]
[unit_type]
id=Guard
hitpoints=30
level=1
movement=0
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,2 Gg,Gg,3 Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
side=1
type=Guard
team_name=one
user_team_name=North
fog={fog}
[/side]
[side]
side=2
type=Guard
team_name=two
gold=234
hidden=yes
[/side]
[side]
side=3
type=Guard
gold=321
hidden=yes
[/side]
[event]
name=start
[modify_side]
side=2
hidden=no
gold=123
[/modify_side]
[/event]
[/scenario]"#);
        for fog in ["yes","no"] {
            let bundle = Bundle::parse(source(fog).as_bytes()).unwrap();
            let game = bundle.start(7, |_| unreachable!()).unwrap();
            let view = game.observation_for(1).unwrap();
            let rows = game.status_table(&view, |_| SideController::Human);
            assert_eq!(rows.iter().map(|r| r.side).collect::<Vec<_>>(), [1, 2]);
            assert_eq!(rows[0].team, "North");
            assert_eq!(rows[0].economy.as_ref().unwrap().gold, 100);
            assert_eq!(rows[0].economy.as_ref().unwrap().map_villages, (fog=="no").then_some(0));
            assert_eq!(rows[1].starting_gold, 234);
            assert_eq!(rows[1].economy.as_ref().map(|e| (e.gold,e.units)), (fog=="no").then_some((123,1)));
        }
    }
}
