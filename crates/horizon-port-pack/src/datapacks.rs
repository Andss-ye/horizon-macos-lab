//! Jars that are only a data pack: no classes, a `pack.mcmeta` and a `data/` folder. They register
//! nothing a content mod could carry, and a content mod may not hold what they often exist for
//! (`data/minecraft`: a void world's noise settings and biomes). So they stay data packs: upgraded
//! to 26.3 into the profile's folder of packs for new worlds, which the game copies into each
//! world it creates (`horizon_client::datapack::NEW_WORLD_PACKS`). A world made earlier is left
//! as it is: its terrain was generated without them.
use crate::{inventory::Record, pipeline, pipeline::Log, upgrade};
use horizon_assets::pack_metadata::{DATA_PACK_FORMAT, overlays_for};
use horizon_assets::resource_source::stays_inside;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const REPORT: &str = "datapacks.json";
pub const NEW_WORLD_PACKS: &str = "new-world-datapacks";
pub const CHECK_OUTPUT: &str = "datapack";

/// The profile's packs for new worlds, in the profile's game folder (`<work>/home`).
pub fn folder(work: &Path) -> PathBuf {
    work.join("home").join(NEW_WORLD_PACKS)
}

/// A Fabric data pack that needs its own world pack layer rather than mod namespaces.
pub(crate) fn check_fabric(
    jar: &Path,
    names: &[String],
    out: &Path,
) -> Result<Option<bool>, String> {
    if !names.iter().any(|n| n == "fabric.mod.json")
        || !names.iter().any(|n| n == "pack.mcmeta")
        || !names.iter().any(|n| n.contains("data/"))
        || names.iter().any(|n| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".class") || n.ends_with(".jar") || n.starts_with("meta-inf/jars/")
        })
    {
        return Ok(None);
    }
    let files = upgrade::read_pack(jar)?;
    let Some(fabric) = files
        .get("fabric.mod.json")
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
    else {
        return Ok(None);
    };
    if fabric.get("accessWidener").is_some()
        || ["entrypoints", "languageAdapters"].iter().any(|key| {
            fabric
                .get(key)
                .is_some_and(|v| !v.as_object().is_some_and(serde_json::Map::is_empty))
        })
        || ["mixins", "jars"].iter().any(|key| {
            fabric
                .get(key)
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        })
    {
        return Ok(None);
    }
    let Some(meta) = files.get("pack.mcmeta").and_then(|bytes| {
        serde_json::Deserializer::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .into_iter::<Value>()
            .next()?
            .ok()
    }) else {
        return Ok(None);
    };
    if !pack_description(&meta["pack"]["description"]) {
        return Ok(None);
    }
    let Ok(overlays) = overlays_for(&meta, DATA_PACK_FORMAT) else {
        return Ok(None);
    };
    let portable = |name: &str, bytes: &[u8], overlay: bool| {
        let Some((ns, rest)) = name.strip_prefix("data/").and_then(|p| p.split_once('/')) else {
            return false;
        };
        let Some((kind, _)) = rest.split_once('/') else {
            return false;
        };
        (overlay || (ns == "minecraft" && kind != "tags"))
            && match kind {
                "function" => rest.ends_with(".mcfunction") && std::str::from_utf8(bytes).is_ok(),
                "advancement" | "dimension" | "dimension_type" | "enchantment" | "loot_table"
                | "painting_variant" | "predicate" | "recipe" | "structure" | "tags"
                | "worldgen" => {
                    (kind == "structure" && rest.ends_with(".nbt"))
                        || (rest.ends_with(".json")
                            && serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v.is_object()))
                }
                _ => false,
            }
    };
    let prefixes: Vec<_> = overlays.iter().map(|dir| format!("{dir}/")).collect();
    let mut visible = BTreeMap::new();
    for (name, bytes) in &files {
        if name.starts_with("data/") {
            visible.insert(name.as_str(), (bytes.as_slice(), false));
        }
    }
    for prefix in &prefixes {
        for (name, bytes) in files.range(prefix.clone()..) {
            if !name.starts_with(prefix) {
                break;
            }
            let name = &name[prefix.len()..];
            if name.starts_with("data/") {
                visible.insert(name, (bytes.as_slice(), true));
            }
        }
    }
    if !visible
        .into_iter()
        .any(|(name, (bytes, overlay))| portable(name, bytes, overlay))
    {
        return Ok(None);
    }
    let in_tree = |name: &str, tree: &str| {
        name.starts_with(tree)
            || name.split_once('/').is_some_and(|(dir, rest)| {
                rest.starts_with(tree)
                    && meta["overlays"]["entries"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|entry| entry["directory"].as_str() == Some(dir))
            })
    };
    let has_assets = files.keys().any(|name| in_tree(name, "assets/"));
    let payload = files
        .into_iter()
        .filter(|(name, _)| {
            name == "pack.mcmeta"
                || name == "pack.png"
                || (stays_inside(name) && in_tree(name, "data/"))
        })
        .collect();
    upgrade::write_pack(payload, out)?;
    Ok(Some(has_assets))
}

fn pack_description(value: &Value) -> bool {
    match value {
        Value::String(_) => true,
        Value::Array(parts) => !parts.is_empty() && parts.iter().all(pack_description),
        Value::Object(fields) => {
            ["text", "translate", "selector", "keybind", "nbt"]
                .iter()
                .any(|k| fields.get(*k).is_some_and(Value::is_string))
                || fields.get("score").is_some_and(Value::is_object)
                || fields.get("object").is_some_and(Value::is_string)
        }
        _ => false,
    }
}

/// What became of one data-only jar.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Installed {
    /// Why it could not be installed; empty when it was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// What the upgrade could not keep faithfully, or does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The jar also has `assets/`, which a data pack cannot load.
    #[serde(default)]
    pub assets: bool,
}

/// `<work>/datapacks.json`: what happened to each data-only jar, by record key.
pub fn load(work: &Path) -> BTreeMap<String, Installed> {
    pipeline::read_json(&work.join(REPORT)).unwrap_or_default()
}

/// How a pack of this Minecraft version becomes a 26.3 data pack, if one can.
fn upgrades(minecraft: &str) -> Option<bool> {
    let series = |s: &str| minecraft == s || minecraft.starts_with(&format!("{s}."));
    if series("26.2") {
        Some(true)
    } else if series("26.3") || series("26.4") {
        Some(false)
    } else {
        None
    }
}

/// Whether this record's jar is a data pack this pack's version can bring over. Older versions keep
/// the content mod carry-over, which upgrades their recipes and loot tables from 1.21.1.
pub fn is_data_only(r: &Record, minecraft: &str) -> bool {
    upgrades(minecraft).is_some()
        && r.class == "content"
        && r.tier == "data"
        && r.jar.is_some()
        && r.info.as_ref().is_some_and(|i| {
            i.census.classes == 0 && i.census.pack_mcmeta && i.census.data_files > 0
        })
}

/// A record key is a folder name here, and it comes from the jar's own metadata: one plain name
/// only, never a path.
fn plain_name(key: &str) -> bool {
    !key.is_empty()
        && key != "."
        && key != ".."
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// The content mod an older build carried from the same jar, which would load beside the pack.
fn drop_carry(work: &Path, key: &str) -> Result<(), String> {
    let carried = work.join("mods").join(key);
    if carried.exists() {
        fs::remove_dir_all(&carried).map_err(|e| format!("{}: {e}", carried.display()))?;
    }
    Ok(())
}

/// Drops the packs of jars that are no longer data-only in this pack (gone from it, or read again
/// with classes), so new worlds stop getting them.
fn prune(work: &Path, keys: &[&str], managed: &BTreeMap<String, Installed>) -> Result<(), String> {
    for (name, entry) in managed {
        let path = folder(work).join(name);
        if entry.error.is_empty()
            && plain_name(name)
            && !keys.contains(&name.as_str())
            && path.exists()
        {
            fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// One jar into `out`. A pack installed before is replaced: worlds keep their own copies.
fn install_one(jar: &Path, out: &Path, upgrade_it: bool) -> Result<Vec<String>, String> {
    if out.exists() {
        fs::remove_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    let written = if upgrade_it {
        upgrade::upgrade_into(jar, out).map(Some)
    } else {
        upgrade::copy_into(jar, out).map(|()| None)
    };
    // Half a pack must not reach new worlds.
    let report = match written {
        Ok(Some(report)) => report,
        Ok(None) => return Ok(Vec::new()),
        Err(e) => {
            let _ = fs::remove_dir_all(out);
            return Err(e);
        }
    };
    let lossy = report
        .lossy
        .iter()
        .map(|(what, n)| format!("{what} ({n}x)"));
    let unknown = report.unknown.keys().map(|t| format!("left as it is: {t}"));
    Ok(lossy.chain(unknown).collect())
}

/// Every data-only jar of `records` into [`folder`]. A jar that fails is reported and the others go
/// on. A content mod an older build carried from the same jar goes, or both would load. Returns
/// how many are installed.
pub fn install(
    work: &Path,
    records: &[Record],
    minecraft: &str,
    log: Log,
) -> Result<usize, String> {
    let mut report = BTreeMap::new();
    let keys: Vec<&str> = records
        .iter()
        .filter(|r| is_data_only(r, minecraft))
        .map(|r| r.key.as_str())
        .collect();
    let managed = load(work);
    prune(work, &keys, &managed)?;
    for r in records.iter().filter(|r| is_data_only(r, minecraft)) {
        let (Some(jar), Some(info)) = (&r.jar, &r.info) else {
            continue;
        };
        let mut installed = Installed {
            assets: info.census.textures + info.census.languages > 0,
            ..Installed::default()
        };
        let upgrade_it = upgrades(minecraft) == Some(true);
        let target = folder(work).join(&r.key);
        let result = if !plain_name(&r.key) {
            Err(format!("{:?} is not a plain folder name", r.key))
        } else if target.exists()
            && !managed
                .get(&r.key)
                .is_some_and(|entry| entry.error.is_empty())
        {
            Err(format!(
                "{} already exists and is not managed by this modpack",
                target.display()
            ))
        } else {
            drop_carry(work, &r.key).and_then(|()| install_one(jar, &target, upgrade_it))
        };
        match result {
            Ok(notes) => {
                log(format!(
                    "{}: data pack for new worlds ({} notes)",
                    r.key,
                    notes.len()
                ));
                installed.notes = notes;
            }
            Err(e) => {
                log(format!("{}: {e}", r.key));
                installed.error = e;
            }
        }
        report.insert(r.key.clone(), installed);
    }
    let done = report.values().filter(|i| i.error.is_empty()).count();
    pipeline::write_json(&work.join(REPORT), &report)?;
    Ok(done)
}

/// The packs in [`folder`], the ones new worlds in this profile start with.
pub fn installed(work: &Path) -> usize {
    fs::read_dir(folder(work)).map_or(0, |dir| {
        dir.flatten()
            .filter(|e| e.path().join("pack.mcmeta").is_file())
            .count()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jar::{Census, JarInfo};
    use std::io::Write;

    /// A jar holding `files`, named by the test so parallel tests stay apart.
    fn jar(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
        fs::create_dir_all(root).unwrap();
        let path = root.join(format!("{name}.jar"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (file, text) in files {
            zip.start_file(*file, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn record(key: &str, jar: PathBuf) -> Record {
        let info = crate::jar::read(&jar).unwrap();
        Record {
            key: key.into(),
            class: "content".into(),
            tier: "data".into(),
            jar: Some(jar),
            info: Some(info),
            ..Record::default()
        }
    }

    const META: &str = r#"{"pack": {"description": "Void", "pack_format": 107}}"#;
    const NOISE: &str = r#"{"firstOctave": -7, "amplitudes": [1.0]}"#;

    fn root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("port-pack-datapacks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn only_a_jar_with_no_classes_and_a_data_pack_of_a_new_enough_pack_counts() {
        let info = |classes, pack_mcmeta, data_files| JarInfo {
            census: Census {
                classes,
                pack_mcmeta,
                data_files,
                ..Census::default()
            },
            ..JarInfo::default()
        };
        let r = |info| Record {
            class: "content".into(),
            tier: "data".into(),
            jar: Some(PathBuf::from("x.jar")),
            info: Some(info),
            ..Record::default()
        };
        assert!(is_data_only(&r(info(0, true, 3)), "26.2"));
        assert!(is_data_only(&r(info(0, true, 3)), "26.2.1"));
        assert!(is_data_only(&r(info(0, true, 3)), "26.3"));
        assert!(is_data_only(&r(info(0, true, 3)), "26.4"));
        assert!(!is_data_only(&r(info(0, true, 3)), "1.21.1"));
        assert!(!is_data_only(&r(info(0, true, 3)), "26.21"));
        assert!(!is_data_only(&r(info(1, true, 3)), "26.2"));
        assert!(!is_data_only(&r(info(0, false, 3)), "26.2"));
        assert!(!is_data_only(&r(info(0, true, 0)), "26.2"));
    }

    #[test]
    fn a_26_2_jar_keeps_its_vanilla_overrides_in_26_3_form_and_replaces_its_old_carry() {
        let root = root("upgrade");
        let work = root.join("work");
        let carried = work.join("mods/void/carry");
        fs::create_dir_all(&carried).unwrap();
        let jar = jar(
            &root,
            "void",
            &[
                ("pack.mcmeta", META),
                ("fabric.mod.json", "{}"),
                ("data/minecraft/worldgen/noise/ice.json", NOISE),
                ("assets/void/lang/en_us.json", "{}"),
            ],
        );
        let records = [record("void", jar)];
        assert_eq!(install(&work, &records, "26.2", &|_| {}), Ok(1));
        let pack = folder(&work).join("void");
        let noise: serde_json::Value =
            pipeline::read_json(&pack.join("data/minecraft/worldgen/noise/ice.json")).unwrap();
        assert_eq!(noise["base_octave"], -7);
        let meta: serde_json::Value = pipeline::read_json(&pack.join("pack.mcmeta")).unwrap();
        assert_eq!(meta["pack"]["pack_format"], upgrade::PACK_FORMAT);
        assert!(!carried.exists());
        assert_eq!(installed(&work), 1);
        assert!(load(&work)["void"].assets);
        // Run again: the same result, not "already exists".
        assert_eq!(install(&work, &records, "26.2", &|_| {}), Ok(1));
        // A jar no longer in the pack stops coming into new worlds.
        assert_eq!(install(&work, &[], "26.2", &|_| {}), Ok(0));
        assert!(!pack.exists());
        assert_eq!(installed(&work), 0);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_26_3_jar_is_already_in_the_game_s_form() {
        let root = root("as-is");
        let work = root.join("work");
        let files = [
            ("pack.mcmeta", META),
            ("data/m/worldgen/noise/ice.json", NOISE),
        ];
        let records = [record("void", jar(&root, "void", &files))];
        assert_eq!(install(&work, &records, "26.3", &|_| {}), Ok(1));
        let pack = folder(&work).join("void");
        assert_eq!(
            fs::read_to_string(pack.join("data/m/worldgen/noise/ice.json")).unwrap(),
            NOISE
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reporting_and_pruning_do_not_claim_unmanaged_packs() {
        let root = root("unmanaged");
        let work = root.join("work");
        let files = [("pack.mcmeta", META), ("data/m/function/a.mcfunction", "")];
        let records = [record("browser", jar(&root, "browser", &files))];
        let browser = folder(&work).join("browser");
        fs::create_dir_all(&browser).unwrap();
        fs::write(browser.join("pack.mcmeta"), "browser data").unwrap();
        assert_eq!(install(&work, &[], "26.4", &|_| {}), Ok(0));
        for _ in 0..2 {
            assert_eq!(install(&work, &records, "26.4", &|_| {}), Ok(0));
            assert!(load(&work)["browser"].error.contains("not managed"));
            assert_eq!(
                fs::read_to_string(browser.join("pack.mcmeta")).unwrap(),
                "browser data"
            );
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_jar_that_cannot_be_read_is_reported_and_the_others_still_come_over() {
        let root = root("bad");
        let work = root.join("work");
        let files = [("pack.mcmeta", META), ("data/m/function/a.mcfunction", "")];
        let good = record("good", jar(&root, "good", &files));
        let mut bad = record("bad", jar(&root, "bad", &files));
        bad.jar = Some(root.join("gone.jar"));
        // A mod id that is a path must not reach outside the work folder.
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        let escape = record("../../outside", jar(&root, "escape", &files));
        assert_eq!(install(&work, &[bad, good, escape], "26.2", &|_| {}), Ok(1));
        assert!(outside.is_dir());
        let report = load(&work);
        assert!(!report["../../outside"].error.is_empty());
        assert!(!report["bad"].error.is_empty());
        assert!(report["good"].error.is_empty());
        assert_eq!(installed(&work), 1);
        fs::remove_dir_all(&root).unwrap();
    }
}
