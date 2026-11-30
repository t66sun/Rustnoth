//! Terrain articles use the observed hex code and its public WML type definitions.
use super::book::{markup, Book, Span, Topic};
use crate::title_screen::locale::{Catalog, Locale};
use engine_lite::{terrain_aliases::{AliasKind, AliasTerm, TerrainAliases}, wml::Node};
use rustnoth_gui::assets::AssetCatalog;
use std::{collections::{BTreeMap, BTreeSet}, io, path::Path};

struct Articles<'a> {
    root: &'a Path,
    assets: &'a AssetCatalog,
    aliases: &'a TerrainAliases,
    locale: &'a mut Locale,
    labels: Catalog,
}

fn editor_name(root: &Path, locale: &mut Locale, def: &Node, code: &str) -> String {
    let key = if def.attribute("editor_name").is_some_and(|v| !v.is_empty()) { "editor_name" } else { "name" };
    locale.attribute(root, def, key, code)
}

fn preview(def: &Node) -> Option<String> {
    if matches!(def.attribute("hidden"), Some("yes" | "true")) { return None; }
    let name = def.attribute("editor_image").filter(|s| !s.is_empty()).or(def.attribute("symbol_image"))?;
    Some(format!("terrain/{name}.png"))
}

impl Articles<'_> {
    fn layers<'a>(&self, code: &'a str) -> Option<(&'a str, &'a str)> {
        if self.assets.terrain_type(code).is_some() { return None; }
        let (base, overlay) = code.split_at(code.find('^')?);
        self.assets.terrain_type(base)?;
        self.assets.terrain_type(overlay)?;
        Some((base, overlay))
    }

    fn name(&mut self, code: &str) -> String {
        if let Some(def) = self.assets.terrain_type(code) {
            editor_name(self.root, self.locale, def, code)
        } else if let Some((base, overlay)) = self.layers(code) {
            format!("{} / {}", self.name(base), self.name(overlay))
        } else {
            code.to_owned()
        }
    }

    fn types<'a>(&'a self, code: &'a str) -> BTreeSet<&'a str> {
        [AliasKind::Movement, AliasKind::Defense].into_iter()
            .flat_map(|kind| self.aliases.terms(code, kind))
            .filter_map(|term| match term {
                AliasTerm::Terrain(code) if code != "_bas" => Some(code),
                _ => None,
            }).collect()
    }

    fn group_id(&self, code: &str) -> String {
        format!("terrain_{}", self.aliases.terrain_id(code).unwrap_or(code))
    }

    fn id(&self, code: &str) -> String {
        if let Some((base, overlay)) = self.layers(code) {
            format!(".{}^{}", self.group_id(base), self.aliases.terrain_id(overlay).unwrap_or(overlay))
        } else if self.types(code).into_iter().eq([code]) {
            format!("..{}", self.group_id(code))
        } else {
            self.group_id(code)
        }
    }

    fn link(&mut self, code: &str) -> Span {
        Span::Link(self.name(code), self.id(code))
    }

    fn properties(&mut self, terms: &[AliasTerm<'_>]) -> String {
        // A mode change combines the preceding group with the following terms.
        let mut best = true;
        let mut names = Vec::new();
        let group = |names: &[String], best: bool, labels: &Catalog| match names {
            [] => String::new(),
            [one] => one.clone(),
            _ => format!("{} {}", labels.text(if best { "Best of" } else { "Worst of" }), names.join(", ")),
        };
        for &term in terms {
            match term {
                AliasTerm::Terrain("_bas") => names.push(self.labels.text("base terrain").to_owned()),
                AliasTerm::Terrain(code) => names.push(self.name(code)),
                AliasTerm::Best | AliasTerm::Worst => {
                    let new_best = term == AliasTerm::Best;
                    if new_best != best && names.len() > 1 {
                        let inner = group(&names, best, &self.labels);
                        names = vec![format!("({inner})")];
                    }
                    best = new_best;
                }
            }
        }
        group(&names, best, &self.labels)
    }

    fn topic(&mut self, code: &str, pending: &mut Vec<String>) -> Topic {
        let mut spans = Vec::new();
        let def = self.assets.terrain_type(code);
        if let Some((base, overlay)) = self.layers(code) {
            let images = [base, overlay].into_iter()
                .filter_map(|c| self.assets.terrain_type(c).and_then(preview)).collect::<Vec<_>>();
            let image = match images.as_slice() {
                [base, overlay] => Some(format!("{base}~BLIT({overlay})")),
                [one] => Some(one.clone()),
                _ => None,
            };
            if let Some(image) = image { spans.push(Span::Image(format!("terrain-art:{image}"))); }
            spans.extend([Span::Text("Base terrain: ".into()), self.link(base),
                Span::Text(", Overlay terrain: ".into()), self.link(overlay)]);
            pending.extend([base.to_owned(), overlay.to_owned()]);
        } else if let Some(def) = def {
            if let Some(icon) = def.attribute("icon_image") {
                spans.push(Span::Image(format!("terrain-art:terrain/{icon}_30.png")));
            }
            if let Some(image) = preview(def) { spans.push(Span::Image(format!("terrain-art:{image}"))); }
            spans.extend(markup(&self.locale.attribute(self.root, def, "help_topic_text", "")));
        }

        let features = self.aliases.features(code);
        let mut notes = Vec::new();
        if features.village {
            notes.push(self.labels.text("Villages allow any unit stationed therein to heal, or to be cured of poison.").to_owned());
        } else if features.healing > 0 {
            notes.push(self.labels.plural("This terrain allows units to be cured of poison, or to heal a single hitpoint.",
                "This terrain allows units to heal $amount hitpoints, or to be cured of poison, as if stationed in a village.",
                features.healing as u64).replace("$amount", &features.healing.to_string()));
        }
        if features.castle {
            notes.push(self.labels.text("This terrain is a castle — units can be recruited onto it from a connected keep.").to_owned());
        }
        if features.keep {
            notes.push(self.labels.text(if features.castle {
                "This terrain is a keep — a leader can recruit from this hex onto connected castle hexes."
            } else {
                "This unusual keep allows a leader to recruit while standing on it, but does not allow a leader on a connected keep to recruit onto this hex."
            }).to_owned());
        }
        if !notes.is_empty() {
            spans.push(Span::Heading(format!("\n\n{}\n", self.labels.text("Special Notes"))));
            for note in notes { spans.push(Span::Text(format!("• {note}\n"))); }
        }

        let types: Vec<_> = self.types(code).into_iter().map(str::to_owned).collect();
        if types.as_slice() != [code] {
            let label = self.labels.plural("Basic terrain type: $types", "Basic terrain types: $types", types.len() as u64);
            let (before, after) = label.split_once("$types").unwrap_or((label, ""));
            let after = after.to_owned();
            spans.push(Span::Text(format!("\n\n{before}")));
            for (i, base) in types.iter().enumerate() {
                if i > 0 { spans.push(Span::Text(", ".into())); }
                spans.push(self.link(base));
                pending.push(base.clone());
            }
            spans.push(Span::Text(after));
            if let Some(base) = def.and_then(|d| d.attribute("default_base")) {
                let label = self.labels.text("Typical base terrain: $type");
                let (before, after) = label.split_once("$type").unwrap_or((label, ""));
                let after = after.to_owned();
                spans.extend([Span::Text(format!("\n{before}")), self.link(base), Span::Text(after)]);
                pending.push(base.to_owned());
            }
            for (label, kind) in [("Movement properties: ", AliasKind::Movement), ("Defense properties: ", AliasKind::Defense)] {
                let properties = self.properties(&self.aliases.terms(code, kind));
                spans.push(Span::Text(format!("\n\n{}{properties}", self.labels.text(label))));
            }
        }
        Topic { title: self.name(code), spans }
    }
}

pub(super) fn populate(book: &mut Book, root: &Path, assets: &AssetCatalog, observed: &BTreeSet<&str>,
    locale: &mut Locale) -> io::Result<BTreeMap<String, String>> {
    let Some(aliases) = assets.terrain_aliases() else { return Ok(BTreeMap::new()) };
    let labels = Catalog::installed(root, &locale.effective, "wesnoth-help")?;
    let mut articles = Articles { root, assets, aliases, locale, labels };
    let mut pending: Vec<_> = observed.iter().map(|c| c.to_string()).collect();
    let mut ids = BTreeMap::new();
    // Referenced archetypes and component layers are public definitions of an explored terrain.
    while let Some(code) = pending.pop() {
        if ids.contains_key(&code) { continue; }
        let id = articles.id(&code);
        let topic = articles.topic(&code, &mut pending);
        let types: Vec<_> = articles.types(&code).into_iter().map(str::to_owned).collect();
        let groups = types.iter().map(|c| (articles.group_id(c), articles.name(c))).collect();
        book.insert_terrain(id.clone(), topic, groups);
        ids.insert(code, id);
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explored_terrain_opens_its_wml_article_with_layer_and_archetype_links() {
        let core = br#"[terrain_type]
id=flat
name=Flat
string=Gt
help_topic_text="<italic>text='Grassland'</italic> has little cover."
[/terrain_type]
[terrain_type]
id=grassland
name=Grassland
editor_name=Green Grass
string=Gg
aliasof=Gt
editor_image=grass/green
[/terrain_type]
[terrain_type]
id=trees
name=Trees
string=^Ft
aliasof=_bas
symbol_image=forest/trees
[/terrain_type]
[terrain_type]
id=secret
name=Unexplored terrain
string=Xx
[/terrain_type]"#;
        let root = Path::new(".");
        let assets = AssetCatalog::parse(root, core, &[]).unwrap();
        let mut book = Book::default();
        let ids = populate(&mut book, root, &assets, &BTreeSet::from(["Gg^Ft"]), &mut Locale::default()).unwrap();
        let page = &book.topics[&ids["Gg^Ft"]];
        assert_eq!(page.title, "Green Grass / Trees");
        assert!(page.spans.contains(&Span::Image("terrain-art:terrain/grass/green.png~BLIT(terrain/forest/trees.png)".into())));
        assert!(page.spans.contains(&Span::Link("Green Grass".into(), ids["Gg"].clone())));
        assert!(page.spans.contains(&Span::Link("Flat".into(), ids["Gt"].clone())));
        assert!(book.topics[&ids["Gt"]].spans.contains(&Span::Emphasis("Grassland".into())));
        assert!(!ids.contains_key("Xx"));
    }
}
