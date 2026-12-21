//! One mod jar on its own, as the launcher's mod browser installs it: what
//! of it Horizon runs, said before install (Works, Partly, Doesn't run),
//! from the jar itself. The jar is carried into a folder content mod or world
//! datapack, and its classes are read ([`crate::classes`]) for
//! what the carry can't take: block entities, entities, Mixins, behaviour.
//!
//! - **Works**: content only. Its blocks, items, recipes, loot, tags and
//!   worldgen port, and its code only registers them.
//! - **Partly**: the content ports; the code features listed don't.
//! - **Doesn't run**: nothing to port (everything it does is Java code), or
//!   the jar can't be carried at all.
use crate::{carry, classes, datapacks, jar};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Works,
    Partly,
    No,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Works => "Works",
            Verdict::Partly => "Partly",
            Verdict::No => "Doesn't run",
        }
    }
}

/// What checking a jar found. Written as `check.json` beside the carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub mod_id: String,
    pub name: String,
    pub version: String,
    /// `neoforge`, `forge`, `fabric`, `quilt`, or `` for a plain zip.
    pub loader: String,
    pub license: String,
    pub verdict: Verdict,
    /// One line: why this verdict.
    pub summary: String,
    /// What ports: "12 blocks", "40 recipes"...
    pub ports: Vec<String>,
    /// What doesn't, with why.
    pub skipped: Vec<String>,
    /// Required mods, by id.
    pub depends: Vec<String>,
    /// The folder mod's namespaces (its id first): two mods on at once may
    /// not share one.
    pub namespaces: Vec<String>,
    pub code: classes::Code,
    /// Installed as a world datapack instead of a folder mod.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub world_datapack: bool,
}

/// The loader a jar is made for, from its metadata file.
fn loader(names: &[String]) -> &'static str {
    let has = |n: &str| names.iter().any(|x| x == n);
    if has("META-INF/neoforge.mods.toml") {
        "neoforge"
    } else if has("META-INF/mods.toml") {
        "forge"
    } else if has("fabric.mod.json") {
        "fabric"
    } else if has("quilt.mod.json") {
        "quilt"
    } else {
        ""
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Checks `jar` and carries it over into `out/carry/` (`out/check.json`,
/// `out/carry-report.json` beside it). The carry is the folder mod an
/// install copies.
pub fn check(jar_path: &Path, out: &Path) -> Result<Check, String> {
    let (info, fabric_entrypoints) = jar::read_for_check(jar_path)?;
    let file = fs::File::open(jar_path).map_err(|e| format!("{}: {e}", jar_path.display()))?;
    let mut zip =
        crate::zip_intake::open(file).map_err(|e| format!("{}: {e}", jar_path.display()))?;
    let names: Vec<String> = zip
        .file_names()
        .map(|name| name.map(|name| name.into_owned()))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", jar_path.display()))?;
    // Each class under 16 MiB as before, and all of them under the jar's ceiling: many entries
    // just under the per-entry cap can't add up to more memory than that (crate::entry).
    let mut budget = crate::entry::Budget::archive();
    let mut bytes = Vec::new();
    for n in names.iter().filter(|n| n.ends_with(".class")) {
        let Ok(e) = zip.by_name(n) else {
            continue;
        };
        let declared = e.size();
        match budget.read(e, declared, (1 << 24) - 1) {
            Ok(b) => bytes.push(b),
            Err(e) if crate::entry::is_too_big(&e) && declared < 1 << 24 => {
                return Err(format!(
                    "{}: its classes unpack to more than 1 GiB",
                    jar_path.display()
                ));
            }
            Err(_) => {}
        }
    }
    let code = classes::census(bytes.iter().map(Vec::as_slice));
    let mut check = Check {
        mod_id: info.mod_id.clone(),
        name: info.name.clone(),
        version: info.version.clone(),
        loader: loader(&names).to_owned(),
        license: info.license.clone(),
        verdict: Verdict::No,
        summary: String::new(),
        ports: Vec::new(),
        skipped: Vec::new(),
        depends: info.depends.clone(),
        namespaces: Vec::new(),
        code,
        world_datapack: false,
    };
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let done = |check: Check| -> Result<Check, String> {
        crate::pipeline::write_json(&out.join("check.json"), &check)?;
        Ok(check)
    };
    if let Some(has_assets) =
        datapacks::check_fabric(jar_path, &names, &out.join(datapacks::CHECK_OUTPUT))?
    {
        check.world_datapack = true;
        check.verdict = if has_assets {
            Verdict::Partly
        } else {
            Verdict::Works
        };
        check.summary =
            "Installs as a world datapack for new worlds; existing worlds are unchanged.".into();
        check.ports.push("1 world datapack".into());
        if has_assets {
            check
                .skipped
                .push("Resource assets are not installed with the world datapack.".into());
        }
        return done(check);
    }
    if carry::old_layout(&names) {
        check.summary = carry::OLD_LAYOUT.into();
        return done(check);
    }
    let alone = |m: &str| m == info.mod_id || m == "minecraft";
    let pack = carry::Pack {
        loaded: &alone,
        mods: &alone,
    };
    let report = match carry::carry(
        jar_path,
        &info,
        out,
        None,
        &|_| true,
        &pack,
        &BTreeMap::new(),
    ) {
        Ok(r) => r,
        Err(e) => {
            check.summary = format!("Can't be carried over: {e}");
            return done(check);
        }
    };
    // The installed folder and its settings key are the folder mod's id.
    check.mod_id = carry::folder_id(&info.mod_id).unwrap_or_default();
    check.namespaces = std::iter::once(check.mod_id.clone())
        .chain(report.namespaces.iter().cloned())
        .collect();
    let c = &info.census;
    let recipes = report
        .recipes_upgraded
        .saturating_sub(report.recipes_unregistered.len());
    let loot = report.loot_tables;
    let machines = report.machine_recipes;
    let content = report.blocks.len()
        + report.items
        + recipes
        + machines
        + loot
        + report.advancements
        + report.paintings
        + report.enchantments
        + report.worldgen
        + report.functions
        + c.structures;
    for (n, one, many) in [
        (report.blocks.len(), "block", "blocks"),
        (report.items, "item", "items"),
        (recipes, "recipe", "recipes"),
        (machines, "machine recipe", "machine recipes"),
        (loot, "loot table", "loot tables"),
        (report.advancements, "advancement", "advancements"),
        (report.paintings, "painting", "paintings"),
        (report.enchantments, "enchantment", "enchantments"),
        (report.worldgen, "worldgen file", "worldgen files"),
        (report.functions, "function", "functions"),
        (c.textures, "texture", "textures"),
    ] {
        if n > 0 {
            check.ports.push(plural(n, one, many));
        }
    }
    if !report.blocks.is_empty() {
        check
            .ports
            .push("blocks take the closest vanilla block's shape, hardness and sounds".into());
    }
    let mut skipped = Vec::new();
    if fabric_entrypoints {
        // The class census does not read method bodies, so it cannot establish
        // that an initializer does nothing besides registering content.
        skipped.push(
            "Java entrypoints declared in fabric.mod.json (Horizon does not run them)".into(),
        );
    }
    if !report.blocks_unknown.is_empty() {
        skipped.push(plural(
            report.blocks_unknown.len(),
            "block with no vanilla block to copy (left out)",
            "blocks with no vanilla block to copy (left out)",
        ));
    }
    if !report.recipes_unregistered.is_empty() {
        skipped.push(plural(
            report.recipes_unregistered.len(),
            "recipe for a left-out block",
            "recipes for left-out blocks",
        ));
    }
    if !report.loot_tables_unregistered.is_empty() {
        skipped.push(plural(
            report.loot_tables_unregistered.len(),
            "loot table naming a left-out item",
            "loot tables naming left-out items",
        ));
    }
    if !report.recipes_kept.is_empty() {
        skipped.push(plural(
            report.recipes_kept.len(),
            "recipe of a type Horizon doesn't have",
            "recipes of types Horizon doesn't have",
        ));
    }
    if !report.unreadable.is_empty() {
        skipped.push(plural(
            report.unreadable.len(),
            "file the game can't read",
            "files the game can't read",
        ));
    }
    let wg = &report.worldgen_types;
    let dropped = wg.processors_dropped.values().sum::<usize>();
    if dropped > 0 {
        skipped.push(plural(
            dropped,
            "structure processor written in Java",
            "structure processors written in Java",
        ));
    }
    let unsupported = wg.unsupported.values().sum::<usize>();
    if unsupported > 0 {
        skipped.push(plural(
            unsupported,
            "worldgen file of a type written in Java",
            "worldgen files of types written in Java",
        ));
    }
    for (f, n) in &check.code.features {
        let mut line = f.describe(*n);
        if *f == classes::Feature::Events {
            let names: Vec<&str> = check
                .code
                .events
                .iter()
                .take(3)
                .map(String::as_str)
                .collect();
            line.push_str(&format!(" ({}", names.join(", ")));
            if check.code.events.len() > 3 {
                line.push_str(", ...");
            }
            line.push(')');
        }
        skipped.push(line);
    }
    check.skipped = skipped;
    let behaviour = check.code.behaviour();
    (check.verdict, check.summary) = if content == 0 {
        let what = if fabric_entrypoints || behaviour || check.code.classes > 0 {
            "everything it does is Java code, which Horizon doesn't run"
        } else {
            "it has no blocks, items, recipes, advancements, paintings, enchantments, functions or worldgen"
        };
        (Verdict::No, format!("Nothing to port: {what}."))
    } else if check.skipped.is_empty() {
        (
            Verdict::Works,
            format!(
                "Content only: {} port.",
                check.ports[..check.ports.len().min(3)].join(", ")
            ),
        )
    } else {
        (
            Verdict::Partly,
            format!(
                "{} port; not {}.",
                check.ports[..check.ports.len().min(2)].join(", "),
                check.skipped[..check.skipped.len().min(2)].join(", ")
            ),
        )
    };
    done(check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jar(dir: &Path, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let path = dir.join("m.jar");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    const TOML: &[u8] = br#"modLoader = "javafml"
license = "MIT"
[[mods]]
modId = "ruby"
version = "1.0"
displayName = "Ruby"
"#;
    const FABRIC_WITH_ENTRYPOINT: &[u8] = br#"{"schemaVersion": 1, "id": "ruby", "version": "1.0",
        "entrypoints": {"main": ["ruby.Init"]}}"#;
    const FABRIC_DATA: &[u8] = br#"{"schemaVersion": 1, "id": "ruby", "version": "1.0"}"#;
    const WORLD_META: (&str, &[u8]) = (
        "pack.mcmeta",
        br#"{"pack":{"description":"Recipes","min_format":129,"max_format":129}}"#,
    );
    const WORLD_RECIPE: (&str, &[u8]) = (
        "data/minecraft/recipe/stick.json",
        br#"{"type":"minecraft:crafting_shapeless","ingredients":["minecraft:oak_planks"],
            "result":{"id":"minecraft:stick"}}"#,
    );

    #[test]
    fn fabric_vanilla_replacements_install_as_world_datapacks() {
        let dir = temp("fabric-vanilla-world-pack");
        let source = jar(
            &dir,
            &[("fabric.mod.json", FABRIC_DATA), WORLD_META, WORLD_RECIPE],
        );
        let out = dir.join("out");
        let result = check(&source, &out).unwrap();
        assert_eq!(result.verdict, Verdict::Works);
        assert!(result.world_datapack);
        assert!(
            result
                .summary
                .contains("Installs as a world datapack for new worlds")
        );
        assert_eq!(
            fs::read(out.join("datapack").join(WORLD_RECIPE.0)).unwrap(),
            WORLD_RECIPE.1
        );
        assert!(!out.join("carry").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_empty_code_lists_and_component_descriptions_port() {
        let dir = temp("fabric-world-pack-component");
        let fabric = br#"{"id":"ruby","version":"1.0","entrypoints":{},
            "mixins":[],"jars":[],"languageAdapters":{}}"#;
        for (i, (desc, works)) in [
            (r#"{"translate":"pack.recipes"}"#, true),
            (r#"["Recipes",{"translate":"pack.recipes"}]"#, true),
            ("[]", false),
            ("42", false),
        ]
        .into_iter()
        .enumerate()
        {
            let meta = format!(r#"{{"pack":{{"description":{desc}}}}}"#);
            let source = jar(
                &dir,
                &[
                    ("fabric.mod.json", fabric),
                    ("pack.mcmeta", meta.as_bytes()),
                    WORLD_RECIPE,
                ],
            );
            let result = check(&source, &dir.join(format!("out{i}"))).unwrap();
            assert_eq!(result.world_datapack, works, "{desc}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_overlays_are_kept_and_only_matching_data_counts() {
        let dir = temp("fabric-overlay-world-pack");
        let meta = (
            "pack.mcmeta",
            br#"{"pack":{"description":"Recipes","min_format":129,"max_format":129},
                "overlays":{"entries":[{"directory":"future","min_format":130,"max_format":130},
                    {"directory":"current","min_format":[129,0],"max_format":[129,0]}]}}"#
                .as_slice(),
        );
        let future = ("future/data/ruby/recipe/stick.json", WORLD_RECIPE.1);
        let active = ("current/data/ruby/recipe/stick.json", WORLD_RECIPE.1);
        let source = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), meta, future]);
        let result = check(&source, &dir.join("inactive")).unwrap();
        assert!(!result.world_datapack);
        assert_eq!(result.verdict, Verdict::No);

        let source = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_DATA),
                ("META-INF/neoforge.mods.toml", TOML),
                meta,
                future,
                active,
            ],
        );
        let out = dir.join("out");
        let result = check(&source, &out).unwrap();
        assert_eq!(result.verdict, Verdict::Works);
        assert!(result.world_datapack);
        assert_eq!(result.loader, "neoforge");
        assert!(result.summary.contains("Installs as a world datapack"));
        for (file, bytes) in [meta, future, active] {
            assert_eq!(fs::read(out.join("datapack").join(file)).unwrap(), bytes);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_code_markers_and_bad_overlays_never_use_world_datapacks() {
        let dir = temp("fabric-refused-world-pack");
        let malformed = br#"{"pack":{"description":"Recipes"},
            "overlays":{"entries":[{"directory":"../bad","min_format":129,"max_format":129}]}}"#;
        for (i, (meta, marker)) in [
            (WORLD_META.1, ("fabric.mod.json", FABRIC_WITH_ENTRYPOINT)),
            (WORLD_META.1, ("ruby.class", b"stub".as_slice())),
            (
                WORLD_META.1,
                ("META-INF/jars/payload.jar", b"stub".as_slice()),
            ),
            (malformed.as_slice(), ("fabric.mod.json", FABRIC_DATA)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut files = vec![("pack.mcmeta", meta), WORLD_RECIPE, marker];
            if marker.0 != "fabric.mod.json" {
                files.push(("fabric.mod.json", FABRIC_DATA));
            }
            let source = jar(&dir, &files);
            let out = dir.join(format!("out{i}"));
            let result = check(&source, &out).unwrap();
            assert!(!result.world_datapack);
            assert_eq!(result.verdict, Verdict::No);
            assert!(!out.join("datapack").exists());
        }
        fs::remove_dir_all(&dir).unwrap();
    }
    const MODERN_ITEM: &[u8] =
        br#"{"model": {"type": "minecraft:model", "model": "minecraft:item/stick"}}"#;
    const BONUS_LOOT: &[u8] = br#"{"type":"minecraft:chest","pools":[]}"#;
    const MILESTONE: (&str, &[u8]) = (
        "data/ruby/advancement/milestone.json",
        br#"{"criteria":{"milestone":{"trigger":"minecraft:inventory_changed"}}}"#,
    );
    const MURAL: (&str, &[u8]) = (
        "data/ruby/painting_variant/mural.json",
        br#"{"asset_id":"ruby:mural","width":2.0,"height":1}"#,
    );
    const SWIFT: (&str, &[u8]) = (
        "data/ruby/enchantment/swift.json",
        br##"{"description":"Swift","supported_items":"#minecraft:enchantable/durability",
            "weight":5,"max_level":3,"min_cost":{"base":1,"per_level_above_first":1},
            "max_cost":{"base":10,"per_level_above_first":1},"anvil_cost":1,"slots":["any"],
            "effects":{"minecraft:item_damage":[{"effect":{"type":"multiply","factor":0.5}}]}}"##,
    );
    const GREET: (&str, &[u8]) = ("data/ruby/function/greet.mcfunction", b"say Hello\n");
    const LOAD_TAG: (&str, &[u8]) = (
        "data/minecraft/tags/function/load.json",
        br##"{"values":["#ruby:startup"]}"##,
    );

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("port-pack-check-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_jar_whose_metadata_unpacks_past_the_cap_is_refused_unread() {
        // A small jar whose mods.toml inflates to just past 16 MiB: refused from its declared size,
        // before anything is read (a lying declared size is stopped by crate::entry's reads).
        let dir = temp("bomb");
        let big = vec![b' '; (crate::entry::MAX_TEXT + 1) as usize];
        let path = jar(&dir, &[("META-INF/mods.toml", &big)]);
        assert!(
            fs::metadata(&path).unwrap().len() < 1 << 20,
            "the jar itself is small"
        );
        let refused = check(&path, &dir.join("out")).unwrap_err();
        assert!(refused.contains("unpacks to more than 16 MiB"), "{refused}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn content_only_works_and_code_makes_it_partly() {
        let dir = temp("content");
        let blockstate = br#"{"variants": {"": {"model": "ruby:block/ruby_block"}}}"#;
        let recipe = br#"{"type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:red_dye"], "result": {"id": "ruby:ruby"}}"#;
        let plain = [
            ("META-INF/neoforge.mods.toml", TOML),
            ("assets/ruby/blockstates/ruby_block.json", blockstate),
            ("assets/ruby/models/item/ruby.json", b"{}"),
            ("data/ruby/recipe/ruby.json", recipe),
        ];
        let c = check(&jar(&dir, &plain), &dir.join("out")).unwrap();
        assert_eq!(c.verdict, Verdict::Works, "{c:?}");
        assert_eq!(c.loader, "neoforge");
        assert_eq!(&c.ports[..3], ["1 block", "1 item", "1 recipe"]);
        assert!(dir.join("out/carry/horizon-mod.toml").is_file());
        assert!(dir.join("out/check.json").is_file());

        let tile = crate::classes::tests_support::class_file(
            "ruby/Tile",
            "net/minecraft/world/level/block/entity/BlockEntity",
        );
        let mut coded = plain.to_vec();
        coded.push(("ruby/Tile.class", &tile));
        let c = check(&jar(&dir, &coded), &dir.join("out")).unwrap();
        assert_eq!(c.verdict, Verdict::Partly);
        assert!(
            c.skipped[0].starts_with("1 block entity"),
            "{:?}",
            c.skipped
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    fn fabric_initializer() -> Vec<u8> {
        crate::classes::tests_support::class_with(
            "ruby/Init",
            "java/lang/Object",
            &["onInitialize"],
            &["java/nio/file/Files"],
            false,
        )
    }

    #[test]
    fn a_modern_fabric_item_definition_ports_without_a_local_model() {
        let dir = temp("modern-item");
        let asset = "assets/ruby/items/charm.json";
        let path = jar(
            &dir,
            &[("fabric.mod.json", FABRIC_DATA), (asset, MODERN_ITEM)],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 item"]);

        let carry = out.join("carry");
        assert_eq!(fs::read(carry.join(asset)).unwrap(), MODERN_ITEM);
        assert!(carry.join("data/ruby/horizon/item/charm.json").is_file());
        let package = horizon_mod_package::Package::read(&carry).unwrap();
        let content =
            horizon_mod_package::content::Content::read(&carry, &package.manifest).unwrap();
        let ids: Vec<_> = content.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["ruby:charm"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modern_fabric_item_model_variants_need_their_own_definition_to_port_as_items() {
        let dir = temp("modern-item-variants");
        let trim_model = "assets/ruby/models/item/chestplate_gold_trim.json";
        let trim_decl = "data/ruby/horizon/item/chestplate_gold_trim.json";
        let model = br#"{"parent":"minecraft:item/generated"}"#;
        let mut files: Vec<(&str, &[u8])> = vec![
            ("fabric.mod.json", FABRIC_DATA),
            (
                "assets/ruby/items/chestplate.json",
                br#"{"model":{"type":"minecraft:select","property":"minecraft:trim_material",
                    "cases":[{"when":"minecraft:gold",
                        "model":{"type":"minecraft:model","model":"ruby:item/chestplate_gold_trim"}}],
                    "fallback":{"type":"minecraft:model","model":"minecraft:item/iron_chestplate"}}}"#,
            ),
            (trim_model, model),
        ];
        for explicit in [false, true] {
            if explicit {
                files.push((
                    "assets/ruby/items/chestplate_gold_trim.json",
                    br#"{"model":{"type":"minecraft:model","model":"ruby:item/chestplate_gold_trim"}}"#,
                ));
            }
            let path = jar(&dir, &files);
            let out = dir.join("out");
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, Verdict::Works, "{check:?}");
            assert_eq!(check.ports, [if explicit { "2 items" } else { "1 item" }]);
            let carry = out.join("carry");
            assert!(
                carry
                    .join("data/ruby/horizon/item/chestplate.json")
                    .is_file()
            );
            assert_eq!(carry.join(trim_decl).is_file(), explicit);
            assert_eq!(
                carry
                    .join("assets/ruby/items/chestplate_gold_trim.json")
                    .is_file(),
                explicit
            );
            assert_eq!(fs::read(carry.join(trim_model)).unwrap(), model);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modern_item_definitions_skip_blocks_and_invalid_assets_and_keep_existing_items() {
        let dir = temp("modern-item-conflicts");
        let declared = "data/ruby/horizon/item/charm.json";
        let original = br#"{"template": "minecraft:paper"}"#;
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_DATA),
                ("assets/ruby/items/charm.json", MODERN_ITEM),
                ("assets/ruby/models/item/charm.json", b"{}"),
                (declared, original),
                ("assets/ruby/items/block.json", MODERN_ITEM),
                (
                    "assets/ruby/blockstates/block.json",
                    br#"{"variants": {"": {"model": "ruby:block/block"}}}"#,
                ),
                ("assets/ruby/items/bad.json", b"{"),
                ("assets/ruby/items/empty.json", b"{}"),
            ],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(&check.ports[..2], ["1 block", "1 item"]);

        let carry = out.join("carry");
        assert!(carry.join("data/ruby/horizon/block/block.json").is_file());
        for id in ["block", "bad", "empty"] {
            assert!(
                !carry
                    .join(format!("data/ruby/horizon/item/{id}.json"))
                    .exists()
            );
        }
        assert_eq!(fs::read(carry.join(declared)).unwrap(), original);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_modern_item_and_its_recipe_port_when_the_same_id_block_has_no_item() {
        let dir = temp("modern-item-block-without-item");
        let block = "data/ruby/horizon/block/charm.json";
        let recipe = "data/ruby/recipe/charm.json";
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_DATA),
                ("assets/ruby/items/charm.json", MODERN_ITEM),
                (block, br#"{"template":"minecraft:stone","item":false}"#),
                ("assets/ruby/items/covered.json", MODERN_ITEM),
                (
                    "data/ruby/horizon/block/covered.json",
                    br#"{"template":"minecraft:stone"}"#,
                ),
                (
                    recipe,
                    br#"{"type":"minecraft:crafting_shapeless","ingredients":["minecraft:red_dye"],
                        "result":{"id":"ruby:charm"}}"#,
                ),
            ],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 item", "1 recipe"]);
        let carry = out.join("carry");
        assert!(carry.join(recipe).is_file());
        let package = horizon_mod_package::Package::read(&carry).unwrap();
        let content =
            horizon_mod_package::content::Content::read(&carry, &package.manifest).unwrap();
        assert_eq!(content.blocks.len(), 2);
        assert!(!content.blocks[0].item);
        assert!(content.blocks[1].item);
        assert_eq!(content.items.len(), 1);
        assert_eq!(content.items[0].id, "ruby:charm");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modern_fabric_item_definitions_upgrade_renamed_vanilla_models() {
        let dir = temp("modern-item-rename");
        let asset = "assets/ruby/items/charm.json";
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_DATA),
                (
                    asset,
                    br#"{"model":{"type":"minecraft:select","property":"minecraft:custom_model_data",
                        "cases":[{"when":"item/chain",
                            "model":{"type":"minecraft:model","model":"minecraft:item/chain"}}],
                        "fallback":{"type":"minecraft:special","base":"minecraft:item/chain",
                            "model":{"type":"minecraft:trident"}}}}"#,
                ),
            ],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        let carried: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("carry").join(asset)).unwrap()).unwrap();
        let case = &carried["model"]["cases"][0];
        assert_eq!(case["model"]["model"], "minecraft:item/iron_chain");
        assert_eq!(case["when"], "item/chain");
        assert_eq!(
            carried["model"]["fallback"]["base"],
            "minecraft:item/iron_chain"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_owned_loot_tables_count_as_portable() {
        let dir = temp("fabric-loot-table");
        let loot = "data/ruby/loot_table/chests/bonus.json";
        let path = jar(
            &dir,
            &[("fabric.mod.json", FABRIC_DATA), (loot, BONUS_LOOT)],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 loot table"]);
        assert!(out.join("carry").join(loot).is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_loot_tables_left_out_do_not_count_as_portable() {
        let dir = temp("fabric-loot-table-left-out");
        let out = dir.join("out");
        for (loot, bytes) in [
            ("data/minecraft/loot_table/chests/bonus.json", BONUS_LOOT),
            ("data/ruby/loot_table/chests/bad.json", b"{".as_slice()),
            (
                "data/ruby/loot_table/chests/missing_item.json",
                br#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"ruby:missing"}]}]}"#.as_slice(),
            ),
        ] {
            let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), (loot, bytes)]);
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, Verdict::No, "{check:?}");
            assert!(check.ports.is_empty());
            assert!(!out.join("carry").join(loot).exists());
            assert!(out.join("outside").join(loot).is_file());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_declarative_enchantments_port_without_java() {
        let dir = temp("fabric-enchantment");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), SWIFT]);
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 enchantment"]);
        assert_eq!(fs::read(out.join("carry").join(SWIFT.0)).unwrap(), SWIFT.1);

        let mut without_effects: serde_json::Value = serde_json::from_slice(SWIFT.1).unwrap();
        without_effects.as_object_mut().unwrap().remove("effects");
        let bytes = serde_json::to_vec(&without_effects).unwrap();
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), (SWIFT.0, &bytes)]);
        let check = super::check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 enchantment"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn custom_effects_and_invalid_enchantments_do_not_count_as_portable() {
        let dir = temp("fabric-unportable-enchantment");
        let out = dir.join("out");
        for (from, to) in [
            ("minecraft:item_damage", "ruby:custom_effect"),
            ("multiply", "ruby:custom_effect"),
            ("\"weight\":5", "\"weight\":0"),
            ("\"slots\":[\"any\"]", "\"slots\":[\"unknown\"]"),
        ] {
            let invalid = std::str::from_utf8(SWIFT.1).unwrap().replace(from, to);
            let path = jar(
                &dir,
                &[
                    ("fabric.mod.json", FABRIC_DATA),
                    (SWIFT.0, invalid.as_bytes()),
                ],
            );
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, Verdict::No, "{check:?}");
            assert!(check.ports.is_empty());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_declarative_enchantments_port_but_their_java_entrypoint_does_not_run() {
        let dir = temp("fabric-enchantment-with-java");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_WITH_ENTRYPOINT), SWIFT]);
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(check.ports, ["1 enchantment"]);
        assert!(check.summary.contains("Java entrypoints"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_painting_variants_port_without_java() {
        let dir = temp("fabric-painting");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), MURAL]);
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 painting"]);
        assert_eq!(fs::read(out.join("carry").join(MURAL.0)).unwrap(), MURAL.1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_and_outside_painting_variants_do_not_count_as_portable() {
        let dir = temp("fabric-unportable-paintings");
        let out = dir.join("out");
        for entry in [
            (MURAL.0, b"{".as_slice()),
            (MURAL.0, br#"{"width":2,"height":1}"#.as_slice()),
            (
                MURAL.0,
                br#"{"asset_id":"ruby:mural","width":1.5,"height":1}"#.as_slice(),
            ),
            (
                MURAL.0,
                br#"{"asset_id":"ruby:mural","width":2,"height":17}"#.as_slice(),
            ),
            ("data/minecraft/painting_variant/mural.json", MURAL.1),
        ] {
            let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), entry]);
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, Verdict::No, "{check:?}");
            assert!(check.ports.is_empty());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_painting_variants_port_but_their_java_entrypoint_does_not_run() {
        let dir = temp("fabric-painting-with-java");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_WITH_ENTRYPOINT), MURAL]);
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(check.ports, ["1 painting"]);
        assert!(check.summary.contains("Java entrypoints"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_vanilla_advancements_port_without_java() {
        let dir = temp("fabric-advancement");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_DATA), MILESTONE]);
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 advancement"]);
        assert_eq!(
            fs::read(out.join("carry").join(MILESTONE.0)).unwrap(),
            MILESTONE.1
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_vanilla_advancements_port_but_their_java_entrypoint_does_not_run() {
        let dir = temp("fabric-advancement-with-java");
        let path = jar(
            &dir,
            &[("fabric.mod.json", FABRIC_WITH_ENTRYPOINT), MILESTONE],
        );
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(check.ports, ["1 advancement"]);
        assert!(check.summary.contains("Java entrypoints"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejected_and_custom_trigger_advancements_do_not_count_as_portable() {
        let dir = temp("fabric-unportable-advancement");
        let out = dir.join("out");
        for (bytes, kept) in [
            (
                br#"{"criteria":{"milestone":{"trigger":"ruby:milestone"}}}"#.as_slice(),
                true,
            ),
            (
                br#"{"criteria":{"milestone":{"trigger":"inventory_changed","conditions":{
                "items":[{"predicates":{"ruby:custom":{}}}]}}}}"#
                    .as_slice(),
                false,
            ),
            (b"{".as_slice(), false),
            (br#"{"criteria":{}}"#.as_slice(), true),
        ] {
            let path = jar(
                &dir,
                &[("fabric.mod.json", FABRIC_DATA), (MILESTONE.0, bytes)],
            );
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, Verdict::No, "{check:?}");
            assert!(check.ports.is_empty());
            assert_eq!(out.join("carry").join(MILESTONE.0).is_file(), kept);
            assert_eq!(out.join("outside").join(MILESTONE.0).is_file(), !kept);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_advancement_requirements_must_name_exactly_its_criteria() {
        let dir = temp("fabric-advancement-requirements");
        let out = dir.join("out");
        for (requirements, verdict) in [
            (r#"[["milestone","other"]]"#, Verdict::Works),
            (r#"[["milestone","other","missing"]]"#, Verdict::No),
            (r#"[["milestone"]]"#, Verdict::No),
            (r#"[["milestone","other"],[]]"#, Verdict::No),
            (r#"[["milestone","other",3]]"#, Verdict::No),
            (r#"["milestone","other"]"#, Verdict::No),
            ("{}", Verdict::No),
        ] {
            let json = format!(
                r#"{{"criteria":{{"milestone":{{"trigger":"minecraft:inventory_changed"}},
                    "other":{{"trigger":"minecraft:tick"}}}},"requirements":{requirements}}}"#
            );
            let path = jar(
                &dir,
                &[
                    ("fabric.mod.json", FABRIC_DATA),
                    (MILESTONE.0, json.as_bytes()),
                ],
            );
            let check = check(&path, &out).unwrap();
            assert_eq!(check.verdict, verdict, "{requirements}: {check:?}");
            if verdict == Verdict::Works {
                assert_eq!(check.ports, ["1 advancement"]);
            } else {
                assert!(check.ports.is_empty());
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_functions_and_their_tags_port_without_java() {
        let dir = temp("fabric-functions");
        let own_tag = (
            "data/ruby/tags/function/startup.json",
            br#"{"values":["ruby:greet"]}"#.as_slice(),
        );
        let path = jar(
            &dir,
            &[("fabric.mod.json", FABRIC_DATA), GREET, LOAD_TAG, own_tag],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::Works, "{check:?}");
        assert_eq!(check.ports, ["1 function"]);
        for (name, bytes) in [GREET, LOAD_TAG, own_tag] {
            assert_eq!(fs::read(out.join("carry").join(name)).unwrap(), bytes);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_functions_port_but_their_java_entrypoint_does_not_run() {
        let dir = temp("fabric-functions-with-java");
        let path = jar(&dir, &[("fabric.mod.json", FABRIC_WITH_ENTRYPOINT), GREET]);
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(check.ports, ["1 function"]);
        assert!(check.summary.contains("Java entrypoints"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tags_and_functions_outside_the_carried_function_directory_do_not_count() {
        let dir = temp("fabric-no-carried-functions");
        let foreign = "data/minecraft/function/greet.mcfunction";
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_DATA),
                LOAD_TAG,
                (foreign, GREET.1),
                ("data/ruby/function/Invalid.mcfunction", GREET.1),
                ("assets/ruby/function/greet.mcfunction", GREET.1),
            ],
        );
        let out = dir.join("out");
        let check = check(&path, &out).unwrap();
        assert_eq!(check.verdict, Verdict::No, "{check:?}");
        assert!(check.ports.is_empty());
        assert!(out.join("outside").join(foreign).is_file());
        assert!(out.join("carry").join(LOAD_TAG.0).is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_fabric_jar_with_only_an_entrypoint_does_not_run() {
        let dir = temp("fabric-code");
        let class = fabric_initializer();
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_WITH_ENTRYPOINT),
                ("ruby/Init.class", &class),
            ],
        );
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::No, "{check:?}");
        assert!(check.ports.is_empty());
        assert!(check.summary.contains("Java code"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fabric_content_ports_but_its_java_entrypoint_does_not_run() {
        let dir = temp("fabric-mixed");
        let class = fabric_initializer();
        let path = jar(
            &dir,
            &[
                ("fabric.mod.json", FABRIC_WITH_ENTRYPOINT),
                ("ruby/Init.class", &class),
                ("assets/ruby/models/item/ruby.json", b"{}"),
            ],
        );
        let check = check(&path, &dir.join("out")).unwrap();
        assert_eq!(check.verdict, Verdict::Partly, "{check:?}");
        assert_eq!(check.ports, ["1 item"]);
        assert!(check.summary.contains("Java entrypoints"));
        assert!(check.summary.contains("Horizon does not run them"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dual_loader_content_reports_declared_fabric_entrypoints() {
        let dir = temp("dual-loader");
        let class = fabric_initializer();
        let empty = br#"{"id": "ruby", "entrypoints": {"main": []}}"#;
        for (metadata, verdict) in [
            (FABRIC_WITH_ENTRYPOINT, Verdict::Partly),
            (empty.as_slice(), Verdict::Works),
            (b"{".as_slice(), Verdict::Works),
        ] {
            let path = jar(
                &dir,
                &[
                    ("META-INF/neoforge.mods.toml", TOML),
                    ("fabric.mod.json", metadata),
                    ("ruby/Init.class", &class),
                    ("assets/ruby/models/item/ruby.json", b"{}"),
                ],
            );
            let check = check(&path, &dir.join("out")).unwrap();
            assert_eq!(check.verdict, verdict, "{check:?}");
            assert_eq!(check.loader, "neoforge");
            assert_eq!(check.ports, ["1 item"]);
            assert_eq!(
                check.summary.contains("Java entrypoints"),
                verdict == Verdict::Partly
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Fabric allows `-` in a mod id: its folder mod's id has `_`, its files keep the namespace.
    #[test]
    fn a_hyphenated_fabric_id_carries_with_its_namespace() {
        let dir = temp("hyphen");
        let meta = br#"{"schemaVersion": 1, "id": "a-little-furniture", "version": "1.0", "name": "A Little Furniture"}"#;
        let blockstate = br#"{"variants": {"": {"model": "a-little-furniture:block/chair"}}}"#;
        let files = [
            ("fabric.mod.json", meta.as_slice()),
            (
                "assets/a-little-furniture/blockstates/chair.json",
                blockstate,
            ),
            ("assets/a-little-furniture/models/item/cushion.json", b"{}"),
        ];
        let c = check(&jar(&dir, &files), &dir.join("out")).unwrap();
        assert_eq!(c.verdict, Verdict::Works, "{c:?}");
        assert_eq!(c.mod_id, "a_little_furniture");
        assert_eq!(c.namespaces, ["a_little_furniture", "a-little-furniture"]);
        let carried = dir.join("out/carry");
        assert!(
            carried
                .join("assets/a-little-furniture/blockstates/chair.json")
                .is_file()
        );
        let package = horizon_mod_package::Package::read(&carried).unwrap();
        assert_eq!(package.manifest.id, "a_little_furniture");
        assert_eq!(package.manifest.namespaces, ["a-little-furniture"]);
        let content = horizon_mod_package::Content::read(&carried, &package.manifest).unwrap();
        let blocks: Vec<&str> = content.blocks.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(blocks, ["a-little-furniture:chair"]);
        let items: Vec<&str> = content.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(items, ["a-little-furniture:cushion"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recipes_for_left_out_blocks_are_left_out_too() {
        let dir = temp("left-out");
        let odd = br#"{"variants": {"wobble=1": {"model": "ruby:block/odd"}}}"#;
        let plain = br#"{"variants": {"": {"model": "ruby:block/ruby_block"}}}"#;
        let recipe = |result: &str| {
            format!(
                r#"{{"type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:red_dye"], "result": {{"id": "{result}"}}}}"#
            )
        };
        let (odd_recipe, block_recipe) = (recipe("ruby:odd"), recipe("ruby:ruby_block"));
        let files = [
            ("META-INF/neoforge.mods.toml", TOML),
            ("assets/ruby/blockstates/odd.json", odd.as_slice()),
            ("assets/ruby/blockstates/ruby_block.json", plain.as_slice()),
            ("data/ruby/recipe/odd.json", odd_recipe.as_bytes()),
            ("data/ruby/recipe/ruby_block.json", block_recipe.as_bytes()),
        ];
        let c = check(&jar(&dir, &files), &dir.join("out")).unwrap();
        assert_eq!(c.verdict, Verdict::Partly);
        assert!(c.ports.contains(&"1 recipe".to_string()), "{:?}", c.ports);
        assert!(
            c.skipped
                .contains(&"1 recipe for a left-out block".to_string()),
            "{:?}",
            c.skipped
        );
        assert!(!dir.join("out/carry/data/ruby/recipe/odd.json").exists());
        assert!(dir.join("out/outside/data/ruby/recipe/odd.json").exists());
        assert!(
            dir.join("out/carry/data/ruby/recipe/ruby_block.json")
                .exists()
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn code_only_and_old_layouts_dont_run() {
        let dir = temp("code");
        let tile = crate::classes::tests_support::class_file("ruby/Mixin", "java/lang/Object");
        let c = check(
            &jar(
                &dir,
                &[
                    ("META-INF/neoforge.mods.toml", TOML),
                    ("ruby/A.class", &tile),
                ],
            ),
            &dir.join("out"),
        )
        .unwrap();
        assert_eq!(c.verdict, Verdict::No);
        assert!(c.summary.starts_with("Nothing to port"), "{}", c.summary);
        let c = check(
            &jar(
                &dir,
                &[
                    ("META-INF/mods.toml", TOML),
                    ("data/ruby/recipes/ruby.json", b"{}"),
                ],
            ),
            &dir.join("out"),
        )
        .unwrap();
        assert_eq!(c.verdict, Verdict::No);
        assert!(c.summary.contains("1.20 or older"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
