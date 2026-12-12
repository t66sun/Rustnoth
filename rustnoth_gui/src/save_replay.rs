//! Player commands needed to reconstruct a desktop game from its original seed.
use crate::session::Session;
use engine_lite::{
    board::AttackChoice,
    fixed_match::{Action, walk::MoveOrder},
    hex::Hex,
    wml::{Node, Value},
};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    ScenarioMenu(Hex, String),
    Rename(Hex, String),
    ChangeSide(Hex),
    DebugKill(Hex),
    DebugTeleport(Hex, Hex),
    DebugCreate(Hex, engine_lite::fixed_match::DebugUnit),
    Player(Action, Option<String>, Option<u32>),
    OrderedMove { from: Hex, to: Hex, order: MoveOrder, seed: Option<u32> },
    Computer(Option<u32>),
    Dismiss,
    ObjectivesSeen,
    ToggleShroudUpdates,
    UpdateShroudNow,
    TutorialUndoPrint(Value),
}

pub fn set(node: &mut Node, key: &str, value: impl ToString) {
    node.attributes.insert(
        key.into(),
        Value {
            text: value.to_string(),
            translations: Vec::new(),
        },
    );
}

pub fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

impl Event {
    pub fn movement(&self) -> Option<(Hex, Hex)> {
        match *self {
            Self::Player(Action::Move { from, to }, None, _) | Self::OrderedMove { from, to, .. } => Some((from, to)),
            _ => None,
        }
    }

    pub fn apply(&self, session: &mut Session<'_>) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::ScenarioMenu(at, id) => session.activate_scenario_menu(*at, id)?,
            Self::Rename(position, name) if session.rename_unit(*position, name) => {}
            Self::ChangeSide(position) if session.debug_change_side(*position)? => {}
            Self::DebugKill(position) if session.debug_kill(*position)? => {}
            Self::DebugTeleport(from, to) if session.debug_teleport(*from, *to)? => {}
            Self::DebugCreate(position, unit) if session.debug_create(*position, unit)? => {}
            Self::Player(action, choice, seed) => {
                session.apply_with_seed(action.clone(), choice.as_deref(), None, *seed, None)?;
            }
            Self::OrderedMove { from, to, order, seed } => {
                session.apply_with_seed(Action::Move { from: *from, to: *to }, None, None, *seed, Some(*order))?;
            }
            Self::Computer(seed) if session.play_computer_with_seed(*seed)? => {}
            Self::Dismiss if session.dialogue().is_some() => session.dismiss_dialogue(),
            Self::ObjectivesSeen if session.acknowledge_objectives() => {}
            Self::ToggleShroudUpdates if session.toggle_shroud_updates() => {}
            Self::UpdateShroudNow if session.update_shroud_now() => {}
            Self::TutorialUndoPrint(text) => session.restore_tutorial_print(text),
            _ => return Err(invalid("Saved command does not match the current turn").into()),
        }
        Ok(())
    }

    pub fn encode(&self) -> Node {
        let mut node = Node::default();
        if let Self::Player(_, _, Some(seed)) | Self::Computer(Some(seed)) | Self::OrderedMove { seed: Some(seed), .. } = self {
            set(&mut node, "command_seed", seed);
        }
        let at = |n: &mut Node, x, y, p: Hex| {
            set(n, x, p.x);
            set(n, y, p.y)
        };
        let kind = match self {
            Self::OrderedMove { from, to, order, .. } => {
                at(&mut node, "x", "y", *from);
                at(&mut node, "to_x", "to_y", *to);
                match order { MoveOrder::Continue => "continue_move", MoveOrder::Planned => "planned_move" }
            }
            Self::ScenarioMenu(position, id) => {
                at(&mut node, "x", "y", *position);
                set(&mut node, "id", id);
                "scenario_menu"
            }
            Self::Rename(position, name) => {
                at(&mut node, "x", "y", *position);
                set(&mut node, "name", name);
                "rename"
            }
            Self::ChangeSide(position) => {
                at(&mut node, "x", "y", *position);
                "change_side"
            }
            Self::DebugKill(position) => {
                at(&mut node, "x", "y", *position);
                "debug_kill"
            }
            Self::DebugTeleport(from, to) => {
                at(&mut node, "x", "y", *from);
                at(&mut node, "to_x", "to_y", *to);
                "debug_teleport"
            }
            Self::DebugCreate(position, unit) => {
                at(&mut node, "x", "y", *position);
                set(&mut node, "type", &unit.type_id);
                set(&mut node, "female", unit.female);
                set(&mut node, "variation", &unit.variation);
                "debug_create"
            }
            Self::Computer(_) => "computer",
            Self::Dismiss => "dismiss_dialogue",
            Self::ObjectivesSeen => "objectives_seen",
            Self::ToggleShroudUpdates => "toggle_shroud_updates",
            Self::UpdateShroudNow => "update_shroud",
            Self::TutorialUndoPrint(text) => {
                node.attributes.insert("text".into(), text.clone());
                "tutorial_undo_print"
            }
            Self::Player(action, choice, _) => {
                if let Some(id) = choice {
                    set(&mut node, "advance", id);
                }
                match action {
                    Action::EndTurn => "end_turn",
                    Action::Move { from, to } => {
                        at(&mut node, "x", "y", *from);
                        at(&mut node, "to_x", "to_y", *to);
                        "move"
                    }
                    Action::Attack(a) => {
                        at(&mut node, "x", "y", a.from);
                        at(&mut node, "to_x", "to_y", a.to);
                        set(&mut node, "weapon", a.weapon);
                        "attack"
                    }
                    Action::Recruit { to, unit_type } => {
                        at(&mut node, "x", "y", *to);
                        set(&mut node, "type", unit_type);
                        "recruit"
                    }
                    Action::Recall { to, unit_id } => {
                        at(&mut node, "x", "y", *to);
                        set(&mut node, "id", unit_id);
                        "recall"
                    }
                    Action::Disband { unit_id } => {
                        set(&mut node, "id", unit_id);
                        "disband"
                    }
                }
            }
        };
        set(&mut node, "kind", kind);
        node
    }

    pub fn decode(node: &Node) -> io::Result<Self> {
        let field = |key: &str| {
            node.attribute(key)
                .ok_or_else(|| invalid("Missing saved command field"))
        };
        let hex = |x, y| -> io::Result<Hex> {
            let coordinate = |key| {
                field(key)?
                    .parse()
                    .map_err(|_| invalid("Invalid saved map coordinate"))
            };
            Ok(Hex {
                x: coordinate(x)?,
                y: coordinate(y)?,
            })
        };
        let kind = field("kind")?;
        let seed = match (node.attribute("command_seed"), node.attribute("attack_seed")) {
            (Some(seed), None) if matches!(kind, "computer" | "attack" | "recruit" | "move" | "continue_move" | "planned_move") => Some(seed),
            (None, Some(seed)) if matches!(kind, "computer" | "attack") => Some(seed),
            (None, None) => None,
            _ => return Err(invalid("Unexpected seed on saved command")),
        }
        .map(|s| s.parse::<u32>()).transpose().map_err(|_| invalid("Invalid saved command seed"))?;
        let action = match kind {
            "scenario_menu" => return Ok(Self::ScenarioMenu(hex("x", "y")?, field("id")?.into())),
            "rename" => return Ok(Self::Rename(hex("x", "y")?, field("name")?.to_owned())),
            "change_side" => return Ok(Self::ChangeSide(hex("x", "y")?)),
            "debug_kill" => return Ok(Self::DebugKill(hex("x", "y")?)),
            "debug_teleport" => return Ok(Self::DebugTeleport(hex("x", "y")?, hex("to_x", "to_y")?)),
            "debug_create" => return Ok(Self::DebugCreate(hex("x", "y")?, engine_lite::fixed_match::DebugUnit {
                type_id: field("type")?.into(),
                female: field("female")?.parse().map_err(|_| invalid("Invalid unit gender"))?,
                variation: field("variation")?.into(),
            })),
            "computer" => return Ok(Self::Computer(seed)),
            "dismiss_dialogue" => return Ok(Self::Dismiss),
            "objectives_seen" => return Ok(Self::ObjectivesSeen),
            "toggle_shroud_updates" => return Ok(Self::ToggleShroudUpdates),
            "update_shroud" => return Ok(Self::UpdateShroudNow),
            "tutorial_undo_print" => return node.attributes.get("text").cloned().map(Self::TutorialUndoPrint)
                .ok_or_else(|| invalid("Missing tutorial undo prompt")),
            "end_turn" => Action::EndTurn,
            "continue_move" | "planned_move" => return Ok(Self::OrderedMove {
                from: hex("x", "y")?, to: hex("to_x", "to_y")?,
                order: if kind == "continue_move" { MoveOrder::Continue } else { MoveOrder::Planned },
                seed,
            }),
            "move" => Action::Move {
                from: hex("x", "y")?,
                to: hex("to_x", "to_y")?,
            },
            "attack" => Action::Attack(AttackChoice {
                from: hex("x", "y")?,
                to: hex("to_x", "to_y")?,
                weapon: field("weapon")?
                    .parse()
                    .map_err(|_| invalid("Invalid saved weapon"))?,
            }),
            "recruit" => Action::Recruit {
                to: hex("x", "y")?,
                unit_type: field("type")?.into(),
            },
            "recall" => Action::Recall {
                to: hex("x", "y")?,
                unit_id: field("id")?.into(),
            },
            "disband" => Action::Disband {
                unit_id: field("id")?.into(),
            },
            _ => return Err(invalid("Unknown saved command")),
        };
        Ok(Self::Player(
            action,
            node.attribute("advance").map(str::to_owned),
            seed,
        ))
    }
}
