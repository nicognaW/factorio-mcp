//! Zero-RCON static Factorio `data/` reader (achievement-safe `--offline` helper).
//!
//! Reads Factorio `.cfg` locale files (`data/*/locale/<lang>/*.cfg`) directly from disk so
//! offline blueprint workflows and `zh-CN` / `en` UI automation can translate prototype IDs
//! without ever executing `/sc` over RCON.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::error::{Error, Result};

/// Try to auto-detect a local Factorio `data/` folder on macOS, Linux, or Windows.
pub fn detect_factorio_data_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(env_p) = std::env::var("FACTORIO_DATA_DIR")
        && !env_p.trim().is_empty()
    {
        candidates.push(PathBuf::from(env_p.trim()));
    }
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        // macOS Steam
        candidates.push(home.join("Library/Application Support/Steam/steamapps/common/Factorio/factorio.app/Contents/data"));
        // Linux Steam
        candidates.push(home.join(".local/share/Steam/steamapps/common/Factorio/data"));
        candidates.push(home.join(".steam/steam/steamapps/common/Factorio/data"));
    }
    // Windows Steam / standalone
    candidates.push(PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\Factorio\data"));
    candidates.push(PathBuf::from(r"C:\Program Files\Factorio\data"));

    candidates
        .into_iter()
        .find(|p| p.join("base").join("locale").is_dir())
}

/// Parse all `.cfg` files under `<data_dir>/*/locale/<lang>/*.cfg` into `section -> key -> value`.
pub fn load_locale_map(data_dir: &Path, lang: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    if !data_dir.is_dir() {
        return Err(Error::Tool(format!(
            "Factorio data directory not found: {} (pass --factorio-data or set FACTORIO_DATA_DIR)",
            data_dir.display()
        )));
    }
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut mod_dirs: Vec<PathBuf> = fs::read_dir(data_dir)?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    mod_dirs.sort();

    for mdir in mod_dirs {
        let loc_dir = mdir.join("locale").join(lang);
        if !loc_dir.is_dir() {
            continue;
        }
        let mut cfg_files: Vec<PathBuf> = fs::read_dir(&loc_dir)?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("cfg"))
            .collect();
        cfg_files.sort();

        for cfg in cfg_files {
            let Ok(content) = fs::read_to_string(&cfg) else {
                continue;
            };
            let mut cur_section = String::new();
            for raw_line in content.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') && line.ends_with(']') {
                    cur_section = line[1..line.len() - 1].trim().to_owned();
                } else if let Some((k, v)) = line.split_once('=')
                    && !cur_section.is_empty()
                {
                    sections
                        .entry(cur_section.clone())
                        .or_default()
                        .insert(k.trim().to_owned(), v.trim().to_owned());
                }
            }
        }
    }
    Ok(sections)
}

/// Look up exact prototype keys or search localized text (e.g. `zh-CN` ↔ prototype ID).
pub fn lookup_locale(
    data_dir: &Path,
    lang: &str,
    keys: Option<&[String]>,
    query: Option<&str>,
    section_filter: Option<&str>,
    limit: usize,
) -> Result<Value> {
    let sections = load_locale_map(data_dir, lang)?;
    let default_sections = [
        "entity-name",
        "item-name",
        "recipe-name",
        "technology-name",
        "fluid-name",
        "tile-name",
    ];

    if let Some(ks) = keys
        && !ks.is_empty()
    {
        let mut resolved = serde_json::Map::new();
        for key in ks {
            let mut found = None;
            if let Some(sec) = section_filter {
                found = sections.get(sec).and_then(|m| m.get(key)).cloned();
            } else {
                for sec in default_sections {
                    if let Some(val) = sections.get(sec).and_then(|m| m.get(key)) {
                        found = Some(val.clone());
                        break;
                    }
                }
                if found.is_none() {
                    for m in sections.values() {
                        if let Some(val) = m.get(key) {
                            found = Some(val.clone());
                            break;
                        }
                    }
                }
            }
            resolved.insert(key.clone(), found.map_or(Value::Null, Value::String));
        }
        return Ok(json!({
            "lang": lang,
            "data_dir": data_dir.to_string_lossy(),
            "resolved": resolved,
        }));
    }

    let q = query.unwrap_or("").trim().to_ascii_lowercase();
    let mut matches = Vec::new();
    for (sec, entries) in &sections {
        if let Some(sf) = section_filter
            && sec != sf
        {
            continue;
        }
        if section_filter.is_none() && !default_sections.contains(&sec.as_str()) {
            continue;
        }
        for (k, v) in entries {
            if q.is_empty()
                || k.to_ascii_lowercase().contains(&q)
                || v.to_ascii_lowercase().contains(&q)
            {
                matches.push(json!({ "section": sec, "key": k, "text": v }));
                if matches.len() >= limit {
                    break;
                }
            }
        }
        if matches.len() >= limit {
            break;
        }
    }
    Ok(json!({
        "lang": lang,
        "data_dir": data_dir.to_string_lossy(),
        "count": matches.len(),
        "matches": matches,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_locale_cfg_and_supports_bidirectional_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = tmp.path().join("base/locale/zh-CN");
        fs::create_dir_all(&loc).unwrap();
        fs::write(
            loc.join("base.cfg"),
            "[entity-name]\nassembling-machine-2=组装机2型\niron-chest=铁箱\n\n[technology-name]\nlogistic-system=物流系统\n",
        )
        .unwrap();

        let by_key = lookup_locale(
            tmp.path(),
            "zh-CN",
            Some(&["assembling-machine-2".into(), "logistic-system".into()]),
            None,
            None,
            20,
        )
        .unwrap();
        assert_eq!(by_key["resolved"]["assembling-machine-2"], "组装机2型");
        assert_eq!(by_key["resolved"]["logistic-system"], "物流系统");

        let by_zh = lookup_locale(tmp.path(), "zh-CN", None, Some("组装机"), None, 20).unwrap();
        assert_eq!(by_zh["count"], 1);
        assert_eq!(by_zh["matches"][0]["key"], "assembling-machine-2");
    }
}
