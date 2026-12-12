//! Compare a desktop archive against the original referee's ordered commands.
use super::Session;
use crate::save_replay::Event;
use engine_lite::{audit_trace::write_snapshot, fixed_match::Action};
use std::{error::Error, io};

/// Reconstruct the desktop session normally, including each choice made by
/// the real computer player. Presentation acknowledgements do not advance the
/// native action index. Only the referee export receives hidden state.
pub fn write_steps(
    session: &mut Session<'_>, history: &[Event], expected: Option<&[Action]>, mut out: impl io::Write,
) -> Result<Vec<Action>, Box<dyn Error>> {
    let mut recorded = Vec::new();
    write_snapshot(&mut out, 0, &session.game.audit_snapshot_with_visibility(true))?;
    for event in history {
        let step = recorded.len();
        let command = match event {
            Event::Computer(seed) => Some(session.play_computer_display(*seed, None)?
                .ok_or_else(|| format!("step {}: desktop has no pending computer action", step + 1))?),
            _ => {
                event.apply(session).map_err(|cause| format!("desktop event {event:?} after step {step}: {cause}"))?;
                match event {
                    Event::Player(action, ..) => Some(action.clone()),
                    Event::OrderedMove { from, to, .. } => Some(Action::Move { from: *from, to: *to }),
                    _ => None,
                }
            }
        };
        if let Some(action) = command {
            if let Some(actions) = expected {
                let native = actions.get(step).ok_or_else(|| format!("step {}: extra desktop command {action:?}", step + 1))?;
                if native != &action {
                    return Err(format!("step {}: original {native:?}, desktop {action:?}", step + 1).into());
                }
            }
            recorded.push(action);
            write_snapshot(&mut out, recorded.len(), &session.game.audit_snapshot_with_visibility(true))?;
        }
    }
    if let Some(actions) = expected && recorded.len() != actions.len() {
        return Err(format!("desktop replay ended at step {}; original has {} actions", recorded.len(), actions.len()).into());
    }
    if session.state() == engine_lite::fixed_match::MatchState::CampaignVictory && session.dialogue().is_some() {
        return Err("desktop victory replay ends before its final dialogue was dismissed".into());
    }
    Ok(recorded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Players;
    use engine_lite::{board::AttackChoice, hex::Hex, scenario_bundle::Bundle};

    #[test]
    fn checks_the_actual_ai_choice_and_rejects_incomplete_archives() {
        let bundle = Bundle::parse(b"[units]\n[unit_type]\nid=Guard\nhitpoints=25\n[attack]\nrange=melee\ndamage=1\nnumber=1\n[/attack]\n[/unit_type]\n[/units]\n[scenario]\nmap_data=\"Xv,Xv,Xv,Xv\nXv,1 Gg,2 Gg,Xv\nXv,Xv,Xv,Xv\"\n[side]\ntype=Guard\n[/side]\n[side]\ntype=Guard\n[/side]\n[/scenario]").unwrap();
        let start = || Session::with_players(bundle.start(1, |_| unreachable!()).unwrap(), Players::VersusComputer);
        let events = [Event::Player(Action::EndTurn, None, None), Event::Computer(None)];
        let attack = Action::Attack(AttackChoice { from: Hex { x: 1, y: 0 }, to: Hex { x: 0, y: 0 }, weapon: 0 });
        let actions = [Action::EndTurn, attack];
        let mut bytes = Vec::new();
        assert_eq!(write_steps(&mut start(), &events, Some(&actions), &mut bytes).unwrap(), actions);
        assert_eq!(write_steps(&mut start(), &events, None, io::sink()).unwrap(), actions);
        let trace = String::from_utf8(bytes).unwrap();
        assert_eq!(trace.lines().filter(|l| l.starts_with("step\t")).count(), 3);
        assert!(trace.contains("view\t2\t1\t"));
        let wrong = [Action::EndTurn, Action::EndTurn];
        assert!(write_steps(&mut start(), &events, Some(&wrong), io::sink()).unwrap_err().to_string().contains("step 2: original EndTurn, desktop Attack"));
        assert!(write_steps(&mut start(), &events[..1], Some(&actions), io::sink()).unwrap_err().to_string().contains("ended at step 1"));

        let mut blocked = start();
        blocked.apply(Action::EndTurn).unwrap();
        blocked.computer_action = Some(Action::Recruit { unit_type: "Guard".into(), to: Hex { x: 0, y: 0 } });
        assert_eq!(write_steps(&mut blocked, &events[1..], None, io::sink()).unwrap(), [Action::EndTurn]);
    }

    #[test]
    fn victory_requires_the_last_scenario_dialogue_to_be_closed() {
        let source = "[units]\n[unit_type]\nid=Guard\nhitpoints=25\n[/unit_type]\n[/units]\n\
            [scenario]\nmap_data=\"Xv,Xv,Xv,Xv\nXv,1 Gg,2 Gg,Xv\nXv,Xv,Xv,Xv\"\n\
            [side]\ntype=Guard\n[/side]\n[side]\ntype=Guard\n[/side]\n\
            [event]\nname=side 2 turn\n[message]\nspeaker=narrator\nmessage=Victory!\n[/message]\n\
            [endlevel]\nresult=victory\n[/endlevel]\n[/event]\n[/scenario]";
        let bundle = Bundle::parse(source.as_bytes()).unwrap();
        let start = || Session::new(bundle.start(5489, |_| unreachable!()).unwrap());
        let events = [Event::Player(Action::EndTurn, None, None), Event::Dismiss];
        assert!(write_steps(&mut start(), &events[..1], None, io::sink()).unwrap_err().to_string().contains("final dialogue"));
        assert_eq!(write_steps(&mut start(), &events, None, io::sink()).unwrap(), [Action::EndTurn]);
    }
}
