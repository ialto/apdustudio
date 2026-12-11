// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `init`: the API's declarations for an editor.

use super::*;

/// The declarations of the API (`apdustudio.d.ts`), for editors and agents.
pub const DTS: &str = include_str!("../js/apdustudio.d.ts");

pub(super) const JSCONFIG: &str = r#"{
  "compilerOptions": {
    "checkJs": true,
    "module": "es2022",
    "target": "es2022",
    "moduleResolution": "bundler",
    "lib": ["es2022"],
    "types": []
  },
  "include": ["**/*.js", "apdustudio.d.ts"]
}
"#;

/// Writes `apdustudio.d.ts`, and `jsconfig.json` if there is none, in `dir`: the files written,
/// and the `jsconfig.json` kept. With library folders, `jsconfig.json` maps the imports that
/// aren't files to them (`compilerOptions.paths`), as ApduStudio looks them up.
pub(super) fn init(
    dir: &Path,
    libs: &[PathBuf],
) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    let mut written = Vec::new();
    let dts = dir.join("apdustudio.d.ts");
    std::fs::write(&dts, DTS).map_err(|e| format!("can't write {}: {e}", dts.display()))?;
    written.push(dts);
    let cfg = dir.join("jsconfig.json");
    if cfg.exists() {
        return Ok((written, Some(cfg)));
    }
    std::fs::write(&cfg, jsconfig(dir, libs))
        .map_err(|e| format!("can't write {}: {e}", cfg.display()))?;
    written.push(cfg);
    Ok((written, None))
}

/// `jsconfig.json`, its `paths` listing the library folders: relative to `dir` when inside it,
/// else whole.
pub(super) fn jsconfig(dir: &Path, libs: &[PathBuf]) -> String {
    if libs.is_empty() {
        return JSCONFIG.to_string();
    }
    let base = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let places: Vec<String> = libs
        .iter()
        .map(|l| {
            let full = std::path::absolute(l).unwrap_or_else(|_| l.clone());
            let shown = match full.strip_prefix(&base) {
                Ok(inside) => format!("./{}", inside.display()),
                Err(_) => full.display().to_string(),
            };
            let shown = shown.replace('\\', "/");
            let shown = shown.trim_end_matches('/');
            serde_json::Value::from(format!("{shown}/*")).to_string()
        })
        .collect();
    JSCONFIG.replace(
        "    \"types\": []\n",
        &format!(
            "    \"types\": [],\n    \"paths\": {{ \"*\": [{}] }}\n",
            places.join(", ")
        ),
    )
}
