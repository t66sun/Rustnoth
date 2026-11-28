//! Native and Rust campaign veteran fields used by the differential referee.
use crate::wml::Node;
use std::{collections::BTreeSet, error::Error};

pub fn children<'a>(node: &'a Node, name: &'a str) -> impl Iterator<Item = &'a Node> {
    node.children.iter().filter(move |(tag, _)| tag == name).map(|(_, child)| child)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Veteran { kind: String, experience: i32, gender: String, traits: Vec<String> }

pub fn veterans(side: &Node) -> Result<Vec<(String, Veteran)>, Box<dyn Error>> {
    let mut result = Vec::new();
    let mut ids = BTreeSet::new();
    for u in children(side, "unit") {
        let id = u.attribute("id").ok_or("veteran has no id")?;
        let traits = children(u, "modifications").flat_map(|m| children(m, "trait"))
            .filter_map(|t| t.attribute("id").map(str::to_owned)).collect();
        let veteran = Veteran {
            kind: u.attribute("type").ok_or("veteran has no type")?.to_owned(),
            experience: u.attribute("experience").unwrap_or("0").parse()?,
            gender: u.attribute("gender").unwrap_or("male").to_owned(), traits,
        };
        if !ids.insert(id) { return Err(format!("duplicate veteran {id}").into()); }
        result.push((id.to_owned(), veteran));
    }
    Ok(result)
}
