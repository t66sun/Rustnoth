//! Authored context commands. Visibility predicates only inspect the player's projection.
use super::{BoardChange, EventAction, EventState, ScenarioEvents, read_actions};
use crate::{hex::Hex, observation::Observation, wml::{Node, Value}};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Item {
    attributes: BTreeMap<String, Value>,
    filters: BTreeMap<String, Node>,
    actions: Option<Vec<Command>>,
}

#[derive(Clone, Debug)]
enum Command {
    Action(EventAction),
    PlaceAtClick(Box<crate::starting_units::AuthoredStartingUnit>, crate::starting_units::StartingRoll),
}

fn commands(node: &Node, scenario: &Node, sides: usize) -> Option<Vec<Command>> {
    let mut result = Vec::new();
    for child in &node.children {
        let (tag, cfg) = child;
        if !matches!(tag.as_str(), "unit" | "message" | "set_menu_item" | "clear_menu_item"
            | "gold" | "set_variable" | "clear_variable" | "terrain") { return None; }
        if tag == "message" && crate::fixed_match::dialogue::Message::read(cfg).is_none() { return None; }
        if tag == "unit" && cfg.attribute("x") == Some("$x1") && cfg.attribute("y") == Some("$y1") {
            let mut literal = cfg.clone();
            literal.set_literal("x", 1);
            literal.set_literal("y", 1);
            let unit = crate::starting_units::read_event_unit(&literal, sides)?;
            let roll = crate::starting_units::StartingRoll::read(&literal, &unit);
            result.push(Command::PlaceAtClick(Box::new(unit), roll));
        } else {
            result.extend(read_actions(std::iter::once(child), scenario, sides)?.into_iter().map(Command::Action));
        }
    }
    Some(result)
}

#[derive(Clone, Debug)]
pub(crate) struct Update {
    id: String,
    fields: Item,
    replaces_command: bool,
}

impl Update {
    pub(super) fn read(cfg: &Node, scenario: &Node, sides: usize) -> Option<Self> {
        let id = cfg.attribute("id")?;
        if id.is_empty() || id.contains('$') { return None; }
        let mut fields = Item { attributes: cfg.attributes.clone(), ..Item::default() };
        let mut replaces_command = false;
        for (name, node) in &cfg.children {
            match name.as_str() {
                "command" => {
                    replaces_command = true;
                    fields.actions = commands(node, scenario, sides);
                }
                "default_hotkey" => {}
                _ => { fields.filters.insert(name.clone(), node.clone()); }
            }
        }
        Some(Self { id: id.into(), fields, replaces_command })
    }

    pub(crate) fn install(self, items: &mut BTreeMap<String, Item>) {
        let item = items.entry(self.id).or_default();
        item.attributes.extend(self.fields.attributes);
        item.filters.extend(self.fields.filters);
        if self.replaces_command { item.actions = self.fields.actions; }
    }
}

impl Item {
    pub(crate) fn available_types(&self, supports: impl Fn(&str, &str) -> bool) -> bool {
        self.actions.as_ref().is_some_and(|actions| actions.iter().all(|cmd| match cmd {
            Command::PlaceAtClick(unit, _) | Command::Action(EventAction::Board(BoardChange::PlaceUnit(unit, _))) =>
                supports(&unit.type_id, &unit.variation),
            _ => true,
        }))
    }

    pub(crate) fn presentation(&self, view: &Observation, at: Hex) -> Option<(&Value, &str)> {
        self.actions.as_ref()?;
        let attr = |name| self.attributes.get(name).map(|v| v.text.as_str());
        if attr("use_hotkey") == Some("only")
            || !matches!(attr("needs_select"), None | Some("no" | "false" | "0")) {
            return None;
        }
        for (name, node) in &self.filters {
            let matches = match name.as_str() {
                "show_if" => condition(node, view, at)?,
                "filter_location" => location(node, view, at)?,
                _ => return None,
            };
            if !matches { return None; }
        }
        let description = self.attributes.get("description")?;
        if description.text.contains('$') { return None; }
        Some((description, attr("image").unwrap_or("")))
    }
}

fn selector(value: &str, variable: &str, reference: i32) -> Option<i32> {
    if value == variable { Some(reference) } else { value.parse().ok() }
}

fn units(node: &Node, view: &Observation, at: Hex, clicked_only: bool) -> Option<bool> {
    if !node.children.is_empty() { return None; }
    let (mut x, mut y, mut side, mut types) = (None, None, None, None);
    for (key, v) in &node.attributes {
        match key.as_str() {
            "x" => x = Some(selector(&v.text, "$x1", at.x + 1)?),
            "y" => y = Some(selector(&v.text, "$y1", at.y + 1)?),
            "side" => side = Some(if v.text == "$side_number" { view.side } else { v.text.parse().ok()? }),
            "type" if !v.text.contains(['$', '*', '?']) => types = Some(v.text.as_str()),
            _ => return None,
        }
    }
    Some(view.units.iter().any(|u| u.hitpoints > 0 && (!clicked_only || u.position == at)
        && side.is_none_or(|s| u.side == s)
        && x.is_none_or(|n| n == u.position.x + 1) && y.is_none_or(|n| n == u.position.y + 1)
        && types.is_none_or(|list| list.split(',').any(|t| t.trim() == u.type_id))))
}

fn location(node: &Node, view: &Observation, at: Hex) -> Option<bool> {
    let mut matched = true;
    for (key, v) in &node.attributes {
        matched &= match key.as_str() {
            "x" => selector(&v.text, "$x1", at.x + 1)? == at.x + 1,
            "y" => selector(&v.text, "$y1", at.y + 1)? == at.y + 1,
            _ => return None,
        };
    }
    for (tag, child) in &node.children {
        matched &= match tag.as_str() {
            "filter" => units(child, view, at, true)?,
            "not" => !location(child, view, at)?,
            _ => return None,
        };
    }
    Some(matched)
}

fn condition(node: &Node, view: &Observation, at: Hex) -> Option<bool> {
    if !node.attributes.is_empty() { return None; }
    let mut matched = true;
    for (tag, child) in &node.children {
        matched &= match tag.as_str() {
            "and" => condition(child, view, at)?,
            "not" => !condition(child, view, at)?,
            "have_unit" => units(child, view, at, false)?,
            _ => return None,
        };
    }
    Some(matched)
}

impl ScenarioEvents {
    pub(crate) fn run_menu(&mut self, id: &str, at: Hex, state: &mut EventState<'_>) {
        if let Some(actions) = self.menus[id].actions.as_ref() {
            for command in actions {
                match command {
                    Command::Action(action) => action.apply(state, &mut self.items, &mut self.variables, Some(at), None, self.active_side),
                    Command::PlaceAtClick(unit, roll) => {
                        let mut unit = unit.clone();
                        unit.position = Some(at);
                        state.board_changes.push(BoardChange::PlaceUnit(unit, roll.clone()));
                    }
                }
            }
        }
    }
}
