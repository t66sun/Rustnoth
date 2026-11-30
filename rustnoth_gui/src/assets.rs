//! Resolve desktop interface art and labels from Wesnoth's preprocessed WML.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use engine_lite::wml::{self, Node};
use engine_lite::scenario_bundle::BundleSources;

/// Original presentation data and local image paths indexed by WML identifier.
#[derive(Debug, Default)]
pub struct AssetCatalog {
    image_dirs: Vec<PathBuf>,
    terrain_rules: Vec<Node>,
    fallback: PathBuf,
    units: BTreeMap<String, UnitAssets>,
    terrain: BTreeMap<String, Option<PathBuf>>,
    terrain_names: BTreeMap<String, String>,
    terrain_types: BTreeMap<String, Node>,
    unit_heights: BTreeMap<String, i32>,
    minimap_symbols: BTreeMap<String, PathBuf>,
    aliases: Option<engine_lite::terrain_aliases::TerrainAliases>,
    color_ranges: BTreeMap<String, [u8; 3]>,
    villages: BTreeSet<String>,
}

#[derive(Debug)]
struct UnitAssets {
    help_text: Node,
    flying: bool,
    image: Option<PathBuf>,
    portrait: Option<PathBuf>,
    dialogue_profile: Option<String>,
    name: Option<String>,
    race_name: Option<String>,
    abilities: Vec<String>,
    weapons: Vec<(Option<String>, Option<PathBuf>)>,
    ellipse: String,
    bars: UnitBars,
    standing: Vec<Node>,
    combat: Vec<(String, Node)>,
    moving: Vec<Node>,
}

#[derive(Clone, Copy, Debug)]
pub struct UnitBars {
    pub offset: Option<[i32; 2]>,
    pub hp_scale: f32,
    pub xp_scale: f32,
    pub level: i32,
    /// Some(true) for a major advancement, Some(false) for AMLA only.
    pub advancement: Option<bool>,
}

impl UnitBars {
    fn from_unit(unit: &Node) -> Self {
        let x = unit.attribute("bar_offset_x");
        let y = unit.attribute("bar_offset_y");
        let advances_to = unit.attribute("advances_to")
            .is_some_and(|ids| ids.split(',').map(str::trim).any(|id| !id.is_empty() && id != "null"));
        let mut advancement = advances_to.then_some(true);
        for (_, advance) in unit.children.iter().filter(|(tag, _)| tag == "advancement") {
            let major = matches!(advance.attribute("major_amla"), Some("yes" | "true" | "1" | "on"));
            advancement = Some(advancement.unwrap_or(false) || major);
        }
        Self {
            offset: (x.is_some() || y.is_some()).then(|| [x, y].map(|v| v.and_then(|s| s.parse().ok()).unwrap_or(0))),
            hp_scale: unit.attribute("hp_bar_scaling").and_then(|s| s.parse().ok()).unwrap_or(0.6),
            xp_scale: unit.attribute("xp_bar_scaling").and_then(|s| s.parse().ok()).unwrap_or(0.5),
            level: unit.attribute("level").and_then(|s| s.parse().ok()).unwrap_or(0),
            advancement,
        }
    }
}

impl AssetCatalog {
    /// Authored, translatable name and description for the unit's help page.
    pub fn unit_help_text(&self, id: &str) -> Option<&Node> {
        self.units.get(id).map(|unit| &unit.help_text)
    }

    /// Reads core definitions before custom scenario definitions.
    pub fn parse(wesnoth_root: &Path, core: &[u8], bundle: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        Self::from_config(wesnoth_root, core, bundle, true)
    }

    /// Load presentation metadata for the map and leader previews in multiplayer setup.
    pub fn for_setup(root: &Path, core: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        Self::from_config(root, core, &[], false)
    }

    /// Read the original desktop artwork from the shared board WML inputs.
    pub fn from_board(wesnoth_root: &Path, sources: BundleSources<'_>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::from_resolved(wesnoth_root, [sources.core, sources.bundle], sources.units, true)
    }

    fn from_config(wesnoth_root: &Path, core: &[u8], bundle: &[u8], terrain_graphics: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let mut sources = [wml::parse(core)?, wml::parse(bundle)?];
        let mut units = Node::default();
        for source in &mut sources {
            source.children.retain_mut(|(tag, node)| {
                if tag == "units" {
                    units.children.append(&mut node.children);
                    return false;
                }
                true
            });
        }
        engine_lite::unit_type::resolve_base_units(&mut units)?;
        let [core, bundle] = &mut sources;
        Self::from_resolved(wesnoth_root, [core, bundle], &units, terrain_graphics)
    }

    fn from_resolved(wesnoth_root: &Path, mut sources: [&mut Node; 2], units: &Node, terrain_graphics: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let mut prefixes = BTreeSet::from([String::new(), "data/core".into()]);
        let mut catalog = Self::default();
        let mut core_graphics = Vec::new();
        for (source, graphics) in sources.iter_mut().zip([&mut core_graphics, &mut catalog.terrain_rules]) {
            source.children.retain_mut(|(tag, node)| {
                match tag.as_str() {
                    "terrain_graphics" => {
                        if terrain_graphics { graphics.push(std::mem::take(node)); }
                        return false;
                    }
                    "binary_path" => {
                        if let Some(path) = node.attribute("path").map(|s| s.trim_end_matches('/'))
                            && !path.contains("..") && safe_relative_path(Path::new(path))
                        {
                            prefixes.insert(path.to_owned());
                        }
                    }
                    _ => {}
                }
                true
            });
        }
        if terrain_graphics && core_graphics.is_empty() && wesnoth_root.join("data/core/terrain-graphics.cfg").is_file() {
            core_graphics = crate::terrain_wml::stock_rules(wesnoth_root)?;
        }
        catalog.terrain_rules.extend(core_graphics);
        catalog.image_dirs = prefixes.iter().map(|prefix| wesnoth_root.join(prefix).join("images")).collect();
        catalog.image_dirs.push(wesnoth_root.to_owned());
        catalog.fallback = wesnoth_root.join("data/core/images");
        catalog.aliases = Some(engine_lite::terrain_aliases::TerrainAliases::from_wml_sources(
            sources.iter().map(|node| &**node)
        ));
        for source in sources {
            catalog.read_definitions(source.children.iter().map(|(tag, node)| (tag.as_str(), node)));
        }
        catalog.read_definitions([("units", units)]);
        if let Ok(bytes) = std::fs::read(wesnoth_root.join("data/core/team-colors.cfg"))
            && let Ok(colors) = wml::parse(bytes) {
            catalog.read_definitions(colors.children.iter().map(|(tag, node)| (tag.as_str(), node)));
        }
        Ok(catalog)
    }

    pub fn combat_animations(&self, id: &str) -> &[(String, Node)] {
        self.units.get(id).map_or(&[], |unit| &unit.combat)
    }

    pub fn movement_animations(&self, id: &str) -> &[Node] {
        self.units.get(id).map_or(&[], |unit| unit.moving.as_slice())
    }

    pub fn standing_animations(&self, id: &str) -> &[Node] {
        self.units.get(id).map_or(&[], |unit| unit.standing.as_slice())
    }

    pub fn unit_race_name(&self, id: &str) -> Option<&str> {
        self.units.get(id)?.race_name.as_deref()
    }

    pub fn unit_ability_names(&self, id: &str) -> &[String] {
        self.units.get(id).map_or(&[], |u| u.abilities.as_slice())
    }

    pub fn unit_bars(&self, id: &str) -> Option<UnitBars> {
        self.units.get(id).map(|unit| unit.bars)
    }

    pub fn terrain_rules(&self) -> &[Node] { &self.terrain_rules }

    pub fn image_roots(&self) -> &[PathBuf] { &self.image_dirs }

    pub fn ellipse_prefix(&self, id: &str) -> Option<&str> {
        let prefix = self.units.get(id)?.ellipse.as_str();
        (prefix != "none" && safe_relative_path(Path::new(prefix))).then_some(prefix)
    }

    /// Returns the original sprite path of a unit type.
    pub fn unit_image(&self, id: &str) -> Option<PathBuf> {
        self.resolve_image(self.units.get(id)?.image.as_deref()?)
    }

    /// Original sidebar portrait. A missing profile or `unit_image` uses the team's board sprite.
    pub fn unit_portrait(&self, id: &str) -> Option<PathBuf> {
        self.resolve_image(self.units.get(id)?.portrait.as_deref()?)
    }

    /// Full-size portrait used when a campaign speaker has no explicit profile.
    pub fn dialogue_portrait(&self, id: &str) -> Option<PathBuf> {
        let image = self.dialogue_profile(id).filter(|value| *value != "unit_image")?;
        self.resolve_image(Path::new(image_filename(image)?))
    }

    /// The original WML expression, including the profile's default orientation.
    pub fn dialogue_profile(&self, id: &str) -> Option<&str> {
        self.units.get(id)?.dialogue_profile.as_deref()
    }

    /// Returns the unit type's display name from its WML definition.
    pub fn unit_name(&self, id: &str) -> Option<&str> {
        self.units.get(id)?.name.as_deref()
    }

    /// Returns the display name at the referee's zero-based weapon index.
    pub fn weapon_name(&self, id: &str, index: usize) -> Option<&str> {
        self.units.get(id)?.weapons.get(index)?.0.as_deref()
    }

    pub fn weapon_icon(&self, id: &str, index: usize) -> Option<PathBuf> {
        self.resolve_image(self.units.get(id)?.weapons.get(index)?.1.as_deref()?)
    }

    fn terrain_height(&self, code: &str) -> i32 {
        if self.terrain.contains_key(code) {
            self.unit_heights.get(code)
        } else {
            code.find('^').and_then(|split| self.unit_heights.get(&code[split..])
                .or_else(|| self.unit_heights.get(&code[..split])))
        }.copied().unwrap_or(0)
    }

    /// Original 72-pixel sprite elevation at this point in a walk or attack.
    pub fn unit_elevation(&self, unit: &str, from: &str, to: &str, offset: f32) -> i32 {
        let start = self.terrain_height(from);
        let height = if offset == 0.0 || from == to { start } else {
            let end = self.terrain_height(to);
            (start as f32 * (1.0 - offset) + end as f32 * offset) as i32
        };
        if self.units.get(unit).is_some_and(|u| u.flying) { height.max(0) } else { height }
    }

    /// Name of the highlighted tile as displayed in the terrain report.
    pub fn terrain_name(&self, code: &str) -> Option<&str> {
        self.terrain_names.get(code).or_else(|| {
            let (base, overlay) = code.split_at(code.find('^')?);
            self.terrain_names.get(overlay).or_else(|| self.terrain_names.get(base))
        }).map(String::as_str)
    }

    pub fn terrain_type(&self, code: &str) -> Option<&Node> {
        self.terrain_types.get(code)
    }

    pub fn terrain_aliases(&self) -> Option<&engine_lite::terrain_aliases::TerrainAliases> {
        self.aliases.as_ref()
    }

    /// Returns an exact terrain image or the known base and overlay in draw order.
    pub fn terrain_images(&self, code: &str) -> Vec<PathBuf> {
        if let Some(Some(image)) = self.terrain.get(code) {
            return self.resolve_image(image).into_iter().collect();
        }
        let Some(caret) = code.find('^') else {
            return Vec::new();
        };
        let (base, overlay) = code.split_at(caret);
        [base, overlay]
            .into_iter()
            .filter_map(|layer| self.resolve_image(self.terrain.get(layer)?.as_deref()?))
            .collect()
    }

    /// Native terrain symbols (distinct from editor previews) and village classification.
    pub fn minimap_terrain(&self, code: &str) -> (Vec<PathBuf>, bool) {
        let layers = if self.terrain.contains_key(code) {
            vec![code]
        } else if let Some(caret) = code.find('^') {
            vec![&code[..caret], &code[caret..]]
        } else {
            vec![code]
        };
        let village = layers.iter().any(|layer| self.villages.contains(*layer));
        let paths = layers.iter().map_while(|layer| self.resolve_image(self.minimap_symbols.get(*layer)?)).collect();
        (paths, village)
    }

    pub fn minimap_color(&self, code: &str) -> [u8;3] {
        let Some(aliases) = &self.aliases else { return [0;3] };
        let colors = aliases.underlying_ids(code).into_iter()
            .filter_map(|id| self.color_ranges.get(id).copied());
        colors.reduce(|a,b| std::array::from_fn(|i| {
            let left = i16::from(a[i]);
            (left - (left - i16::from(b[i])) / 2) as u8
        })).or_else(|| aliases.terrain_id(code).and_then(|id| self.color_ranges.get(id).copied()))
            .unwrap_or([0;3])
    }

    pub fn resolve_image(&self, image: &Path) -> Option<PathBuf> {
        // Native terrain image lookup treats "../" as a reset to the image directory.
        let text = image.to_str()?;
        let path = Path::new(text.rsplit("../").next()?);
        if path.as_os_str().is_empty() || !safe_relative_path(path) { return None; }
        Some(self.image_dirs.iter().map(|dir| dir.join(path)).find(|p| p.is_file())
            .unwrap_or_else(|| self.fallback.join(path)))
    }

    fn read_definitions<'a>(&mut self, definitions: impl IntoIterator<Item = (&'a str, &'a Node)>) {
        for (tag, node) in definitions {
            match tag {
                "color_range" => {
                    if let (Some(id), Some(rgb)) = (node.attribute("id"), node.attribute("rgb")) {
                        let mut values = rgb.split(',').map(str::trim);
                        if let Some(first) = values.next()
                            && let Ok(color) = u32::from_str_radix(values.nth(2).unwrap_or(first), 16) {
                            let [_, r, g, b] = color.to_be_bytes();
                            self.color_ranges.entry(id.into()).or_insert([r,g,b]);
                        }
                    }
                }
                "terrain_type" => {
                    let Some(code) = node.attribute("string").filter(|code| !code.is_empty()) else {
                        continue;
                    };
                    if let Some(height) = node.attribute("unit_height_adjust").and_then(|v| v.parse().ok()) {
                        self.unit_heights.entry(code.to_owned()).or_insert(height);
                    }
                    if let Some(symbol) = node.attribute("symbol_image").and_then(image_filename) {
                        let mut path = Path::new("terrain").join(symbol);
                        if path.extension().is_none() { path.set_extension("png"); }
                        self.minimap_symbols.entry(code.to_owned()).or_insert(path);
                    }
                    if matches!(node.attribute("gives_income"), Some("yes" | "true" | "on" | "1")) {
                        self.villages.insert(code.to_owned());
                    }
                    if let Some(name) = display_name(node, "name") {
                        self.terrain_names.entry(code.to_owned()).or_insert_with(|| name.to_owned());
                    }
                    self.terrain_types.entry(code.to_owned()).or_insert_with(|| Node {
                        attributes: ["name", "editor_name", "editor_image", "symbol_image", "icon_image",
                            "help_topic_text", "hidden", "default_base"].into_iter()
                            .filter_map(|key| node.attributes.get(key).map(|v| (key.to_owned(), v.clone()))).collect(),
                        children: Vec::new(),
                    });
                    self.terrain.entry(code.to_owned()).or_insert_with(|| {
                        terrain_image(node).map(|image| Path::new("terrain").join(image))
                    });
                }
                "units" => {
                    let flying: BTreeSet<_> = node.children.iter()
                        .filter(|(tag, kind)| tag == "movetype" && flying_override(kind) == Some(true))
                        .filter_map(|(_, kind)| kind.attribute("name")).collect();
                    let races: BTreeMap<_, _> = node.children.iter().filter(|(tag, _)| tag == "race")
                        .filter_map(|(_, race)| {
                            let label = |name| display_name(race, name).map(|s| s.rsplit('^').next().unwrap_or(s));
                            let shared_name = label("name").or_else(|| {
                                let male = label("male_name")?;
                                label("female_name").is_none_or(|female| female == male).then_some(male)
                            })?;
                            Some((race.attribute("id")?, shared_name))
                        }).collect();
                    for (_, unit) in node.children.iter().filter(|(tag, _)| tag == "unit_type") {
                        let Some(id) = unit.attribute("id").filter(|id| !id.is_empty()) else {
                            continue;
                        };
                        self.units.entry(id.to_owned()).or_insert_with(|| UnitAssets {
                            help_text: Node {
                                attributes: ["name", "description"].into_iter()
                                    .filter_map(|k| unit.attributes.get(k).map(|v| (k.to_owned(), v.clone())))
                                    .collect(),
                                children: Vec::new(),
                            },
                            flying: flying_override(unit).unwrap_or_else(||
                                unit.attribute("movement_type").is_some_and(|name| flying.contains(name))),
                            combat: unit.children.iter().filter(|(tag, _)| matches!(tag.as_str(), "attack_anim" | "defend"))
                                .cloned().collect(),
                            moving: unit.children.iter().filter(|(tag, _)| tag == "movement_anim")
                                .map(|(_, definition)| definition.clone()).collect(),
                            standing: unit.children.iter().filter(|(tag, _)| tag == "standing_anim")
                                .map(|(_, definition)| definition.clone()).collect(),
                            image: unit
                                .attribute("image")
                                .and_then(image_filename)
                                .map(PathBuf::from),
                            dialogue_profile: display_name(unit, "profile").map(str::to_owned),
                            portrait: display_name(unit, "small_profile")
                                .or_else(|| display_name(unit, "profile"))
                                .filter(|value| *value != "unit_image")
                                .and_then(image_filename)
                                .map(PathBuf::from),
                            name: display_name(unit, "name").map(str::to_owned),
                            race_name: unit.attribute("race").and_then(|race| races.get(race)).map(|s| (*s).to_owned()),
                            abilities: unit.children.iter().filter(|(tag, _)| tag == "abilities")
                                .flat_map(|(_, list)| &list.children)
                                .filter_map(|(_, ability)| display_name(ability, "name"))
                                .map(|s| s.rsplit('^').next().unwrap_or(s).to_owned()).collect(),
                            bars: UnitBars::from_unit(unit),
                            ellipse: unit.attribute("ellipse").filter(|s| !s.is_empty()).unwrap_or("misc/ellipse").into(),
                            weapons: unit
                                .children
                                .iter()
                                .filter(|(tag, _)| tag == "attack")
                                .map(|(_, weapon)| {
                                    let name = display_name(weapon, "description").or_else(|| display_name(weapon, "name"));
                                    let image = display_name(weapon, "icon").and_then(image_filename).map(PathBuf::from)
                                        .or_else(|| Some(PathBuf::from(format!("attacks/{}.png", display_name(weapon, "name")?))));
                                    (name.map(str::to_owned), image)
                                })
                                .collect(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

// The current WML spelling takes precedence over the older "flies" on both tags.
fn flying_override(node: &Node) -> Option<bool> {
    ["flying", "flies"].iter().find_map(|key| match node.attribute(key) {
        Some("yes" | "true") => Some(true),
        Some("no" | "false") => Some(false),
        _ => None,
    })
}

fn safe_relative_path(path: &Path) -> bool {
    path.components().all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

fn display_name<'a>(node: &'a Node, attribute: &str) -> Option<&'a str> {
    node.attribute(attribute).filter(|value| !value.trim().is_empty())
}

fn terrain_image(node: &Node) -> Option<PathBuf> {
    let filename = node
        .attribute("editor_image")
        .and_then(image_filename)
        .or_else(|| node.attribute("symbol_image").and_then(image_filename))?;
    let mut path = PathBuf::from(filename);
    if path.extension().is_none() {
        path.set_extension("png");
    }
    Some(path)
}

fn image_filename(value: &str) -> Option<&str> {
    let filename = value.split_once('~').map_or(value, |(path, _)| path).trim();
    (!filename.is_empty()).then_some(filename)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_elevates_the_unit_and_only_explicit_overlays_replace_the_base_height() {
        let core = br#"
[terrain_type]
string=Kh
unit_height_adjust=20
[/terrain_type]
[terrain_type]
string=^Vh
[/terrain_type]
[terrain_type]
string=^Flat
unit_height_adjust=0
[/terrain_type]
[terrain_type]
string=Ds
unit_height_adjust=-4
[/terrain_type]
[units]
[movetype]
name=winged
flying=yes
[/movetype]
[unit_type]
id=Bat
movement_type=winged
[/unit_type]
[/units]"#;
        let art = AssetCatalog::parse(Path::new("wesnoth"), core, b"").unwrap();
        let standing = |terrain, unit| art.unit_elevation(unit, terrain, terrain, 0.0);
        assert_eq!(standing("Kh", "Fighter"), 20);
        assert_eq!(standing("Kh^Vh", "Fighter"), 20);
        assert_eq!(standing("Kh^Flat", "Fighter"), 0);
        assert_eq!(standing("Ds", "Fighter"), -4);
        assert_eq!(standing("Ds", "Bat"), 0);
        assert_eq!(art.unit_elevation("Bat", "Kh", "Ds", 0.5), 8);
        assert_eq!(art.unit_elevation("Bat", "Ds", "Kh", 0.125), 0);
        assert_eq!(art.unit_elevation("Fighter", "Ds", "Kh", 0.125), -1);
    }

    #[test]
    fn unit_flight_overrides_the_movement_type_on_low_terrain() {
        let core = b"[terrain_type]\nstring=Ds\nunit_height_adjust=-4\n[/terrain_type]\n\
[units]\n[movetype]\nname=ground\nflies=yes\nflying=no\n[/movetype]\n\
[movetype]\nname=winged\nflies=yes\n[/movetype]\n[/units]";
        for (movetype, attributes, expected) in [
            ("ground", "", -4), ("winged", "", 0),
            ("ground", "flying=yes", 0), ("winged", "flying=no", -4),
            ("", "flying=true", 0), ("ground", "flies=yes", 0),
            ("winged", "flies=yes\nflying=false", -4),
        ] {
            let custom = format!("[units]\n[unit_type]\nid=Student\nmovement_type={movetype}\n{attributes}\n[/unit_type]\n[/units]");
            let art = AssetCatalog::parse(Path::new("wesnoth"), core, custom.as_bytes()).unwrap();
            assert_eq!(art.unit_elevation("Student", "Ds", "Ds", 0.0), expected, "{movetype} {attributes}");
        }
    }

    #[test]
    fn minimap_flat_terrain_uses_the_representative_color_of_its_alias() {
        let core = b"[color_range]\nid=flat\nrgb=89C236,D9FF62,023B02,73973F\n[/color_range]\n\
            [terrain_type]\nstring=Gt\nid=flat\n[/terrain_type]\n\
            [terrain_type]\nstring=Gg\nid=grassland\naliasof=Gt\n[/terrain_type]";
        let catalog = AssetCatalog::parse(Path::new("wesnoth"), core, b"").unwrap();
        assert_eq!(catalog.minimap_color("Gg"), [0x73, 0x97, 0x3f]);
    }

    #[test]
    fn minimap_uses_symbol_art_and_identifies_neutral_village_overlays() {
        let core = b"[terrain_type]\nstring=Gg\nsymbol_image=grass/green-symbol\neditor_image=grass/green\n[/terrain_type]\n[terrain_type]\nstring=^Vh\nsymbol_image=village/human\ngives_income=yes\n[/terrain_type]";
        let root = Path::new("wesnoth");
        let catalog = AssetCatalog::parse(root, core, b"").unwrap();
        let terrain = root.join("data/core/images/terrain");
        assert_eq!(catalog.minimap_terrain("Gg^Vh"),
            (vec![terrain.join("grass/green-symbol.png"), terrain.join("village/human.png")], true));
        assert_eq!(catalog.minimap_terrain("Gg"), (vec![terrain.join("grass/green-symbol.png")], false));
    }

    #[test]
    fn original_campaign_art_is_resolved_from_the_declared_binary_path() {
        use std::{fs, time::{SystemTime, UNIX_EPOCH}};
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("rustnoth-campaign-art-{}-{nonce}", std::process::id()));
        let sprite = root.join("data/campaigns/Guard/images/units/veteran.png");
        fs::create_dir_all(sprite.parent().unwrap()).unwrap();
        fs::write(&sprite, []).unwrap();
        let bundle = b"[binary_path]\npath=data/campaigns/Guard\n[/binary_path]\n[units]\n[unit_type]\nid=Veteran\nimage=units/veteran.png\n[/unit_type]\n[/units]";
        let catalog = AssetCatalog::parse(&root, b"", bundle).unwrap();
        assert_eq!(catalog.unit_image("Veteran"), Some(sprite));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn campaign_units_can_use_a_core_base_units_sprite_and_weapon_names() {
        let core = b"[units]\n[unit_type]\nid=Bowman\nimage=units/human/bow.png\n[attack]\ndescription=longbow\n[/attack]\n[/unit_type]\n[/units]";
        let scenario = b"[units]\n[unit_type]\nid=Hero\n[base_unit]\nid=Bowman\n[/base_unit]\n[/unit_type]\n[/units]";
        let catalog = AssetCatalog::parse(Path::new("wesnoth"), core, scenario).unwrap();
        assert_eq!(catalog.unit_image("Hero"), Some(Path::new("wesnoth/data/core/images/units/human/bow.png").into()));
        assert_eq!(catalog.weapon_name("Hero", 0), Some("longbow"));
    }

    #[test]
    fn sidebar_prefers_small_profile_then_profile_and_honors_unit_image() {
        let units = br#"[units]
[unit_type]
id=Guard
small_profile=portraits/guard-small.png
profile=portraits/guard.webp
[/unit_type]
[unit_type]
id=Knight
profile=portraits/knight.webp
[/unit_type]
[unit_type]
id=Scout
small_profile=unit_image
profile=portraits/scout.webp
[/unit_type]
[/units]"#;
        let dir = Path::new("wesnoth");
        let catalog = AssetCatalog::parse(dir, units, b"").unwrap();
        let portraits = dir.join("data/core/images/portraits");
        assert_eq!(catalog.unit_portrait("Guard"), Some(portraits.join("guard-small.png")));
        assert_eq!(catalog.unit_portrait("Knight"), Some(portraits.join("knight.webp")));
        assert_eq!(catalog.unit_portrait("Scout"), None);
    }

    #[test]
    fn preserves_original_unit_names_and_weapons_in_referee_order() {
        let core = br#"
[units]
    [unit_type]
        id=Bowman
        name= _ "Bowman"
        [attack]
            name=bow
            description= _ "longbow"
        [/attack]
        [attack]
            name="short sword"
            description=""
        [/attack]
        [attack]
        [/attack]
        [attack]
            name=dagger
        [/attack]
    [/unit_type]
[/units]
"#;
        let bundle = br#"
[units]
    [unit_type]
        id=Bowman
        name="Custom Bowman"
        [attack]
            name=spear
        [/attack]
    [/unit_type]
    [unit_type]
        id=Scout
        name="Dune Scout"
    [/unit_type]
[/units]
"#;
        let catalog = AssetCatalog::parse(Path::new("wesnoth_src"), core, bundle).unwrap();

        assert_eq!(catalog.unit_name("Bowman"), Some("Bowman"));
        assert_eq!(catalog.unit_name("Scout"), Some("Dune Scout"));
        assert_eq!(catalog.unit_name("Missing"), None);
        assert_eq!(catalog.weapon_name("Bowman", 0), Some("longbow"));
        assert_eq!(catalog.weapon_name("Bowman", 1), Some("short sword"));
        assert_eq!(catalog.weapon_name("Bowman", 2), None);
        assert_eq!(catalog.weapon_name("Bowman", 3), Some("dagger"));
        assert_eq!(catalog.weapon_name("Bowman", 4), None);
    }

    #[test]
    fn uses_core_sprites_and_draws_exact_or_layered_terrain_from_the_source_tree() {
        let root = Path::new("wesnoth_src");
        let images = root.join("data/core/images");
        let core = br#"
[terrain_type]
    string=Gg
    name=Grassland
    editor_image=grass/green
    symbol_image=grass/green-symbol
[/terrain_type]
[terrain_type]
    string=^Vh
    name=Village
    symbol_image="village/human-tile~O(0.5)"
[/terrain_type]
[terrain_type]
    string=Ch
    symbol_image=castle/castle-tile
[/terrain_type]
[units]
    [unit_type]
        id=Bowman
        image="units/human-loyalists/bowman.png~RC(magenta>red)"
    [/unit_type]
[/units]
"#;
        let bundle = br#"
[terrain_type]
    string=Gg
    editor_image=grass/custom
[/terrain_type]
[terrain_type]
    string=Ch^Vh
    editor_image=castle/village.png
[/terrain_type]
[units]
    [unit_type]
        id=Bowman
        image=units/custom/bowman.png
    [/unit_type]
    [unit_type]
        id=Scout
        image=units/custom/scout.png
        bar_offset_x=3
        hp_bar_scaling=0.8
        level=2
        [advancement]
            id=amla
        [/advancement]
    [/unit_type]
[/units]
"#;
        let catalog = AssetCatalog::parse(root, core, bundle).unwrap();

        assert_eq!(catalog.terrain_name("Gg"), Some("Grassland"));
        assert_eq!(catalog.terrain_name("Gg^Vh"), Some("Village"));
        assert_eq!(
            catalog.unit_image("Bowman"),
            Some(images.join("units/human-loyalists/bowman.png")),
        );
        assert_eq!(
            catalog.unit_image("Scout"),
            Some(images.join("units/custom/scout.png")),
        );
        let bars = catalog.unit_bars("Scout").unwrap();
        assert_eq!(bars.offset, Some([3, 0]));
        assert_eq!((bars.level, bars.hp_scale, bars.xp_scale), (2, 0.8, 0.5));
        assert_eq!(bars.advancement, Some(false));
        assert_eq!(catalog.unit_image("Missing"), None);
        assert_eq!(
            catalog.terrain_images("Gg^Vh"),
            [
                images.join("terrain/grass/green.png"),
                images.join("terrain/village/human-tile.png"),
            ],
        );
        assert_eq!(
            catalog.terrain_images("Ch^Vh"),
            [images.join("terrain/castle/village.png")],
        );
        assert_eq!(
            catalog.terrain_images("Ch^Missing"),
            [images.join("terrain/castle/castle-tile.png")],
        );
    }
}
