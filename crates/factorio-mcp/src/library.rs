//! Local file-based blueprint library (`<root>/<path>.txt`).

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tempfile::NamedTempFile;

use crate::blueprint as bp;
use crate::error::{Error, Result};

pub fn default_root() -> PathBuf {
    if let Ok(env) = std::env::var("FACTORIO_MCP_LIBRARY")
        && !env.trim().is_empty()
    {
        return expand_tilde(&env);
    }
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".factorio-mcp").join("blueprints"))
        .unwrap_or_else(|| PathBuf::from(".factorio-mcp/blueprints"))
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"))
        && let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())
    {
        return home.join(rest);
    }
    if path == "~"
        && let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf())
    {
        return home;
    }
    PathBuf::from(path)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_count: Option<usize>,
    pub size_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Entry {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

fn search_blob(rel_path: &str, obj: &Value) -> String {
    let mut tokens: Vec<String> = vec![rel_path.to_owned()];
    for (_, child) in bp::iter_blueprints(obj, "") {
        let Ok(k) = bp::kind_of(child) else { continue };
        let Some(body) = child.get(k).and_then(Value::as_object) else {
            continue;
        };
        if let Some(l) = body.get("label").and_then(Value::as_str)
            && !l.is_empty()
        {
            tokens.push(l.to_owned());
        }
        if let Some(d) = body.get("description").and_then(Value::as_str)
            && !d.is_empty()
        {
            tokens.push(d.to_owned());
        }
        if k == "blueprint"
            && let Some(ents) = body.get("entities").and_then(Value::as_array)
        {
            for e in ents {
                if let Some(n) = e.get("name").and_then(Value::as_str) {
                    tokens.push(n.to_owned());
                }
                if let Some(r) = e.get("recipe").and_then(Value::as_str) {
                    tokens.push(r.to_owned());
                }
            }
        }
    }
    tokens.join(" ").to_lowercase()
}

type CacheKey = (u128, u64);

pub struct Library {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, (CacheKey, Entry, String)>>,
}

impl Library {
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root: root.unwrap_or_else(default_root),
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn clean_parts(path: &str) -> Vec<String> {
        static SAFE_RE: OnceLock<Regex> = OnceLock::new();
        let re = SAFE_RE.get_or_init(|| {
            Regex::new(r"[^A-Za-z0-9_\-. \u{4e00}-\u{9fff}]+").expect("valid regex")
        });
        let mut parts = Vec::new();
        for raw in path.trim().split(['/', '\\']) {
            let seg = re.replace_all(raw.trim(), "_").trim().to_owned();
            if seg.is_empty() || seg == "." || seg == ".." {
                continue;
            }
            parts.push(seg);
        }
        parts
    }

    fn resolved_root(&self) -> PathBuf {
        fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone())
    }

    fn file_path(&self, path: &str) -> Result<PathBuf> {
        let mut parts = Self::clean_parts(path);
        if parts.is_empty() {
            return Err(Error::Library("empty library path".into()));
        }
        if let Some(last) = parts.last_mut() {
            if let Some(stripped) = last.strip_suffix(".txt") {
                *last = stripped.trim().to_owned();
            }
            if last.is_empty() || last == "." || last == ".." {
                return Err(Error::Library("empty library path".into()));
            }
            last.push_str(".txt");
        }
        let root = self.resolved_root();
        let mut f = root.clone();
        for p in &parts {
            f.push(p);
        }
        if !f.starts_with(&root) || f == root {
            return Err(Error::Library("path escapes the library root".into()));
        }
        Ok(f)
    }

    fn rel_path(&self, f: &Path) -> String {
        let root = self.resolved_root();
        let canon = fs::canonicalize(f).unwrap_or_else(|_| f.to_path_buf());
        let rel = canon.strip_prefix(&root).unwrap_or(&canon);
        let no_ext = rel.with_extension("");
        no_ext
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn entry_from_obj(rel: String, obj: &Value, size_bytes: usize) -> Result<(Entry, String)> {
        let kind = bp::kind_of(obj)?.to_owned();
        let body = obj
            .get(&kind)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new);
        let count = if kind == "blueprint" {
            Some(
                body.get("entities")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            )
        } else if kind == "blueprint_book" {
            Some(
                body.get("blueprints")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            )
        } else {
            None
        };
        let label = body
            .get("label")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let description = body
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let blob = search_blob(&rel, obj);
        Ok((
            Entry {
                path: rel,
                kind,
                label,
                description,
                entity_count: count,
                size_bytes,
                error: None,
            },
            blob,
        ))
    }

    fn file_sig(meta: &fs::Metadata) -> CacheKey {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        (mtime, meta.len())
    }

    fn cached_entry(&self, f: &Path) -> Result<(Entry, String)> {
        let meta = fs::metadata(f)?;
        let sig = Self::file_sig(&meta);
        {
            let guard = self.cache.lock().expect("library cache poisoned");
            if let Some((old_sig, entry, blob)) = guard.get(f)
                && *old_sig == sig
            {
                return Ok((entry.clone(), blob.clone()));
            }
        }
        let text = fs::read_to_string(f)?.trim().to_owned();
        let rel = self.rel_path(f);
        let (entry, blob) = match bp::decode(&text) {
            Ok(obj) => Self::entry_from_obj(rel.clone(), &obj, text.len()).unwrap_or_else(|e| {
                (
                    Entry {
                        path: rel.clone(),
                        kind: "invalid".into(),
                        label: None,
                        description: None,
                        entity_count: None,
                        size_bytes: text.len(),
                        error: Some(e.to_string()),
                    },
                    rel.to_lowercase(),
                )
            }),
            Err(e) => (
                Entry {
                    path: rel.clone(),
                    kind: "invalid".into(),
                    label: None,
                    description: None,
                    entity_count: None,
                    size_bytes: text.len(),
                    error: Some(e.to_string()),
                },
                rel.to_lowercase(),
            ),
        };
        let mut guard = self.cache.lock().expect("library cache poisoned");
        guard.insert(f.to_path_buf(), (sig, entry.clone(), blob.clone()));
        Ok((entry, blob))
    }

    fn collect_txt_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                Self::collect_txt_files(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("txt") {
                out.push(p);
            }
        }
    }

    pub fn list(
        &self,
        query: Option<&str>,
        folder: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Entry>> {
        let root = self.resolved_root();
        let base = if let Some(fld) = folder.filter(|s| !s.trim().is_empty()) {
            let parts = Self::clean_parts(fld);
            if parts.is_empty() {
                return Ok(Vec::new());
            }
            let mut b = root.clone();
            for p in parts {
                b.push(p);
            }
            if !b.starts_with(&root) {
                return Err(Error::Library("folder escapes the library root".into()));
            }
            b
        } else {
            root
        };
        if !base.exists() {
            return Ok(Vec::new());
        }
        let mut files = Vec::new();
        Self::collect_txt_files(&base, &mut files);
        files.sort();
        let q = query.unwrap_or("").trim().to_lowercase();
        let mut out = Vec::new();
        for f in files {
            if let Ok((entry, blob)) = self.cached_entry(&f) {
                if !q.is_empty() && !blob.contains(&q) {
                    continue;
                }
                out.push(entry);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn get(&self, path: &str) -> Result<String> {
        let f = self.file_path(path)?;
        if !f.exists() {
            return Err(Error::Library(format!(
                "no blueprint '{}' in library {}",
                path,
                self.root.display()
            )));
        }
        Ok(fs::read_to_string(f)?.trim().to_owned())
    }

    pub fn save(&self, path: &str, blueprint_string: &str, overwrite: bool) -> Result<Entry> {
        let cleaned = blueprint_string.trim();
        let obj = bp::decode(cleaned)?;
        bp::kind_of(&obj)?;
        let f = self.file_path(path)?;
        if f.exists() && !overwrite {
            return Err(Error::Library(format!(
                "'{path}' already exists (pass overwrite=true)"
            )));
        }
        if let Some(parent) = f.parent() {
            fs::create_dir_all(parent)?;
            let mut tmp = NamedTempFile::new_in(parent)?;
            writeln!(tmp, "{cleaned}")?;
            tmp.persist(&f).map_err(|e| Error::Io(e.error))?;
        }
        let rel = self.rel_path(&f);
        let (entry, blob) = Self::entry_from_obj(rel, &obj, cleaned.len())?;
        if let Ok(meta) = fs::metadata(&f) {
            let sig = Self::file_sig(&meta);
            let mut guard = self.cache.lock().expect("library cache poisoned");
            guard.insert(f, (sig, entry.clone(), blob));
        }
        Ok(entry)
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        let f = self.file_path(path)?;
        if !f.exists() {
            return Err(Error::Library(format!("no blueprint '{path}'")));
        }
        fs::remove_file(&f)?;
        self.cache.lock().expect("library cache poisoned").remove(&f);
        let root = self.resolved_root();
        let mut p = f.parent().map(Path::to_path_buf);
        while let Some(dir) = p {
            if dir == root || !dir.starts_with(&root) {
                break;
            }
            let empty = fs::read_dir(&dir)
                .map(|mut rd| rd.next().is_none())
                .unwrap_or(false);
            if !empty {
                break;
            }
            let _ = fs::remove_dir(&dir);
            p = dir.parent().map(Path::to_path_buf);
        }
        Ok(())
    }
}
