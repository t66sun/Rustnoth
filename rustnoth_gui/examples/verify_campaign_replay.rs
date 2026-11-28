//! Verify the playable South Guard victory archive against one native capture.
use engine_lite::{audit_actions, audit_compare, fixed_match::{MatchState, carryover::CampaignCarryover}, scenario_bundle::Bundle, wml};
use rustnoth_gui::{save_replay::Event, session::{Players, Session, replay_audit}};
use std::{env, error::Error, fs, path::Path};
use engine_lite::audit_replay::campaign::{children, veterans};

fn transfer(native: &Path, seed: u32, starting: &wml::Node, session: &Session<'_>) -> Result<(), Box<dyn Error>> {
    let file = native.parent().ok_or("missing campaign directory")?.join("incoming-native.cfg");
    let original = wml::parse(fs::read(file)?)?;
    let incoming = children(&original, "carryover_sides_start").next().ok_or("missing original transfer")?;
    let native_side = children(incoming, "side").find(|side| side.attribute("save_id") == Some("Deoran")).ok_or("missing native veterans")?;
    let next_seed = u32::from_str_radix(incoming.attribute("random_seed").ok_or("missing native seed")?, 16)?;
    let mut outgoing = CampaignCarryover::default();
    session.store_campaign_survivors(&mut outgoing);
    let roster = match native.file_name().and_then(|s| s.to_str()) {
        Some("01_Born_to_the_Banner") => {
            let native_gold: i64 = native_side.attribute("gold").ok_or("missing original settlement")?.parse()?;
            if seed != 5489 || outgoing.scenario_seed(seed) != next_seed || session.retained_gold() != Some(native_gold) {
                return Err(format!("desktop first-scenario settlement: seed {seed}, retained {:?} (original {native_gold}), successor {:08x} (original {next_seed:08x})", session.retained_gold(), outgoing.scenario_seed(seed)).into());
            }
            outgoing.replay_roster()
        }
        Some("02_Proven_by_the_Sword") if seed == next_seed => starting.clone(),
        Some("02_Proven_by_the_Sword") => return Err(format!("desktop incoming seed {seed:08x}, original {next_seed:08x}").into()),
        _ => return Err("expected one of the first two native South Guard scenario directories".into()),
    };
    let desktop_side = children(&roster, "side").find(|side| side.attribute("save_id") == Some("Deoran")).ok_or("missing desktop veterans")?;
    let (desktop, original) = (veterans(desktop_side)?, veterans(native_side)?);
    if desktop != original { return Err(format!("desktop transfer veterans {desktop:?}, original {original:?}").into()); }
    Ok(())
}

fn run(export: bool, archive: &Path, script_or_capture: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let record = wml::parse(fs::read(archive.join("replay.cfg"))?)?;
    if !matches!(record.attribute("format"), Some("5" | "6")) || record.attribute("players") != Some("campaign")
        || record.attribute("kind").is_some() {
        return Err("expected a completed campaign replay saved by the acceptance release (format 5 or 6)".into());
    }
    let seed = record.attribute("seed").ok_or("desktop seed missing")?.parse()?;
    let starting = wml::parse(fs::read(archive.join("starting-roster.cfg"))?)?;
    let mut roster = CampaignCarryover::from_replay_roster(&starting).ok_or("invalid starting roster")?;
    let mut history = Vec::new();
    for (tag, node) in &record.children {
        if tag != "step" { return Err(format!("unexpected archive entry {tag}").into()); }
        history.push(Event::decode(node)?);
    }
    let bundle = Bundle::parse_with_core(&fs::read(archive.join("scenario.cfg"))?, &fs::read(archive.join("rules.cfg"))?)?;
    let game = bundle.start_with_controllers(seed, |_| fs::read_to_string(archive.join("board.map")), Some(&mut roster), true)?;
    let mut session = Session::with_players(game, Players::Campaign);
    let expected = if export { None } else {
        Some(audit_actions::parse(&fs::read_to_string(script_or_capture.join("actions.tsv"))?)?)
    };
    let replay = replay_audit::write_steps(&mut session, &history, expected.as_deref(), fs::File::create(output)?);
    if export {
        let actions = replay?;
        if session.state() != MatchState::CampaignVictory { return Err("incomplete desktop victory".into()); }
        audit_actions::write(fs::File::create(script_or_capture)?, &actions)?;
        println!("{} desktop actions exported", actions.len());
    } else {
        let trace = fs::read_to_string(output)?;
        let comparison = audit_compare::compare(&trace, &fs::read_to_string(script_or_capture.join("native.stdout"))?);
        let actions = replay.map_err(|cause| match &comparison {
            Err(first) => format!("{first}\n{cause}"),
            Ok(_) => cause.to_string(),
        })?;
        let frames = comparison?;
        if session.state() != MatchState::CampaignVictory { return Err("incomplete desktop victory".into()); }
        if frames != actions.len() + 1 { return Err("incomplete native trace".into()); }
        transfer(script_or_capture, seed, &starting, &session)?;
        println!("{} desktop actions, {frames} original frames, campaign transfer matched", actions.len());
    }
    println!("victory, remaining gold {:?}, retained {:?}",
        session.observation().and_then(|view| view.gold), session.retained_gold());
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [mode, archive, target, out] if mode == "export" || mode == "verify" =>
            run(mode == "export", archive.as_ref(), target.as_ref(), out.as_ref()),
        _ => Err("verify_campaign_replay export <victory.rnsave> <actions.tsv> <desktop.tsv> | verify <victory.rnsave> <native scenario directory> <desktop.tsv>".into()),
    }
}
