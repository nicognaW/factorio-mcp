//! Embeds the compiled Rune WebAssembly OBS deck (`web/obs-rune/`) into `factorio-mcp`
//! when present, so `factorio-mcp --obs-port <PORT>` serves the full GPU-shader Rune
//! deck (`/obs/pkg/app.js`, `/obs/pkg/app_bg.wasm`, `/obs/pkg/snippets/...`) from a single
//! self-contained binary with zero external runtime files.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if rel.ends_with(".d.ts") || rel.ends_with(".gitignore") || rel.starts_with('.') {
                continue;
            }
            out.push((rel, path));
        }
    }
}

fn mime_for(rel: &str) -> &'static str {
    if rel.ends_with(".wasm") {
        "application/wasm"
    } else if rel.ends_with(".js") || rel.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if rel.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if rel.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if rel.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let web_dir = manifest_dir.join("web").join("obs-rune");
    println!("cargo:rerun-if-changed={}", web_dir.display());

    let mut files = Vec::new();
    if web_dir.is_dir() {
        collect_files(&web_dir, &web_dir, &mut files);
    }

    let has_app_js = files.iter().any(|(rel, _)| rel == "app.js");
    let has_app_wasm = files.iter().any(|(rel, _)| rel == "app_bg.wasm");
    let available = has_app_js && has_app_wasm;

    let mut code = String::new();
    code.push_str(&format!(
        "pub const OBS_RUNE_AVAILABLE: bool = {available};\n\n"
    ));
    code.push_str(
        "pub fn get_obs_rune_asset(path: &str) -> Option<(&'static str, &'static [u8])> {\n",
    );
    code.push_str("    match path {\n");
    if available {
        for (rel, abs) in &files {
            println!("cargo:rerun-if-changed={}", abs.display());
            let abs_str = abs.to_string_lossy().replace('\\', "/");
            let mime = mime_for(rel);
            code.push_str(&format!(
                "        {rel:?} => Some(({mime:?}, include_bytes!({abs_str:?}))),\n"
            ));
        }
    }
    code.push_str("        _ => None,\n");
    code.push_str("    }\n");
    code.push_str("}\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("obs_rune_assets.rs"), code).expect("write obs_rune_assets.rs");
}
