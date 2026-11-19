//! `cargo xtask licenses`: generates `src-tauri/resources/THIRD_PARTY_LICENSES.txt`.
//!
//! Lists every crate that ships in the Windows build (normal dependencies of the
//! `pingilot` app, no dev or build-only crates), the npm packages bundled into
//! the UI, the bundled badge font and the Ferdium recipes, with their full
//! licence texts. Identical texts are printed once. The file is committed and
//! CI runs `cargo xtask licenses --check` so it cannot go stale.
//!
//! Done with `cargo metadata` instead of `cargo about` so it adds no tool to
//! install and no dependency; the output is deterministic.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const APP_PACKAGE: &str = "pingilot";
const TARGET: &str = "x86_64-pc-windows-msvc";
const OUTPUT: &str = "src-tauri/resources/THIRD_PARTY_LICENSES.txt";
/// npm packages whose code is bundled into the UI build, plus their runtime deps.
const NPM_ROOTS: &[&str] = &["svelte", "@tauri-apps/api"];

/// One component that ships in the installer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Component {
    name: String,
    version: String,
    declared: String,
    text: String,
}

pub fn output_path(root: &Path) -> PathBuf {
    root.join(OUTPUT)
}

pub fn generate(root: &Path) -> Result<String, String> {
    let mut components = rust_components(root)?;
    components.extend(npm_components(&root.join("ui"))?);
    components.extend(extra_components(root)?);
    Ok(render(components))
}

fn rust_components(root: &Path) -> Result<Vec<Component>, String> {
    let out = Command::new("cargo")
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            TARGET,
        ])
        .output()
        .map_err(|err| format!("could not run cargo metadata: {err}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let meta: Value = serde_json::from_slice(&out.stdout)
        .map_err(|err| format!("cargo metadata output is not JSON: {err}"))?;
    components_from_metadata(&meta)
}

fn components_from_metadata(meta: &Value) -> Result<Vec<Component>, String> {
    let packages = meta["packages"]
        .as_array()
        .ok_or("metadata has no packages")?;
    let by_id: HashMap<&str, &Value> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let root_id = packages
        .iter()
        .find(|p| p["name"] == APP_PACKAGE && p["source"].is_null())
        .and_then(|p| p["id"].as_str())
        .ok_or_else(|| format!("package {APP_PACKAGE} not found"))?;

    let nodes = meta["resolve"]["nodes"]
        .as_array()
        .ok_or("metadata has no resolve graph")?;
    let deps_of: HashMap<&str, &Vec<Value>> = nodes
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, n["deps"].as_array()?)))
        .collect();

    // Walk normal (non-dev, non-build) edges only: that is what gets linked in.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut queue = VecDeque::from([root_id]);
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        for dep in deps_of.get(id).into_iter().flat_map(|d| d.iter()) {
            let normal = dep["dep_kinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|k| k["kind"].is_null()));
            if let (true, Some(pkg)) = (normal, dep["pkg"].as_str()) {
                queue.push_back(pkg);
            }
        }
    }

    let mut components = Vec::new();
    for id in seen {
        let Some(pkg) = by_id.get(id) else { continue };
        // Our own workspace crates have no `source`; they are not third-party.
        if pkg["source"].is_null() {
            continue;
        }
        let dir = pkg["manifest_path"]
            .as_str()
            .and_then(|p| Path::new(p).parent())
            .ok_or("package has no manifest path")?;
        components.push(Component {
            name: pkg["name"].as_str().unwrap_or_default().to_string(),
            version: pkg["version"].as_str().unwrap_or_default().to_string(),
            declared: pkg["license"].as_str().unwrap_or("unknown").to_string(),
            text: licence_files_in(dir),
        });
    }
    Ok(components)
}

/// Concatenates every licence-looking file directly inside `dir`.
fn licence_files_in(dir: &Path) -> String {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file() && is_licence_name(&p.file_name().unwrap_or_default().to_string_lossy())
        })
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| fs::read(p).ok())
        .map(|bytes| normalise(&String::from_utf8_lossy(&bytes)))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn is_licence_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["LICENSE", "LICENCE", "COPYING", "UNLICENSE", "NOTICE"]
        .iter()
        .any(|prefix| upper.starts_with(prefix))
}

fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

fn npm_components(ui: &Path) -> Result<Vec<Component>, String> {
    let modules = ui.join("node_modules");
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<PathBuf> = NPM_ROOTS.iter().map(|name| modules.join(name)).collect();
    while let Some(dir) = queue.pop_front() {
        let real = fs::canonicalize(&dir).map_err(|err| {
            format!(
                "npm package {} is not installed (run pnpm install): {err}",
                dir.display()
            )
        })?;
        if !seen.insert(real.clone()) {
            continue;
        }
        let manifest: Value = serde_json::from_str(
            &fs::read_to_string(real.join("package.json"))
                .map_err(|err| format!("{}: {err}", real.join("package.json").display()))?,
        )
        .map_err(|err| format!("{}: {err}", real.display()))?;
        let name = manifest["name"].as_str().unwrap_or_default().to_string();
        out.push(Component {
            name: format!("{name} (npm)"),
            version: manifest["version"].as_str().unwrap_or_default().to_string(),
            declared: manifest["license"]
                .as_str()
                .unwrap_or("unknown")
                .to_string(),
            text: licence_files_in(&real),
        });
        // pnpm puts a package's dependencies next to it, scoped ones one level up.
        let siblings = if name.starts_with('@') {
            real.parent().and_then(Path::parent)
        } else {
            real.parent()
        };
        if let (Some(siblings), Some(deps)) = (siblings, manifest["dependencies"].as_object()) {
            queue.extend(deps.keys().map(|dep| siblings.join(dep)));
        }
    }
    Ok(out)
}

/// The badge font and the Ferdium recipes ship in the binary too.
fn extra_components(root: &Path) -> Result<Vec<Component>, String> {
    let font = fs::read_to_string(root.join("src-tauri/icons/badge-font-OFL.txt"))
        .map_err(|err| format!("badge-font-OFL.txt: {err}"))?;
    let mut out = vec![Component {
        name: "badge font".into(),
        version: String::new(),
        declared: "OFL-1.1".into(),
        text: normalise(&font),
    }];
    let mut recipes: Vec<PathBuf> = fs::read_dir(root.join("recipes"))
        .map_err(|err| format!("recipes: {err}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    recipes.sort();
    for dir in recipes {
        let id = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(dir.join("LICENSE"))
            .map_err(|err| format!("recipes/{id}/LICENSE: {err}"))?;
        out.push(Component {
            name: format!("{id} recipe (Ferdium)"),
            version: String::new(),
            declared: "MIT".into(),
            text: normalise(&text),
        });
    }
    Ok(out)
}

/// Groups components by identical licence text so each text prints once.
fn render(components: Vec<Component>) -> String {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in components {
        let label = if c.version.is_empty() {
            format!("{} [{}]", c.name, c.declared)
        } else {
            format!("{} {} [{}]", c.name, c.version, c.declared)
        };
        let text = if c.text.is_empty() {
            format!(
                "(no licence file shipped with the package; declared licence: {})",
                c.declared
            )
        } else {
            c.text
        };
        groups.entry(text).or_default().push(label);
    }
    let mut ordered: Vec<(String, Vec<String>)> = groups.into_iter().collect();
    for (_, labels) in &mut ordered {
        labels.sort();
        labels.dedup();
    }
    ordered.sort_by(|a, b| a.1.cmp(&b.1));

    let mut out = String::from(
        "Pingilot third-party licences\n\
         Generated by `cargo xtask licenses`. Do not edit by hand.\n\
         Each licence text is printed once, followed by the components it covers.\n",
    );
    for (text, labels) in ordered {
        out.push_str("\n================================================================\n\n");
        out.push_str(&text);
        out.push_str("\n\nCovers:\n");
        for label in labels {
            out.push_str("  - ");
            out.push_str(&label);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_licence_file_names() {
        for name in [
            "LICENSE",
            "LICENSE-MIT",
            "license.md",
            "COPYING",
            "NOTICE",
            "UNLICENSE",
        ] {
            assert!(is_licence_name(name), "{name}");
        }
        for name in ["Cargo.toml", "README.md", "src"] {
            assert!(!is_licence_name(name), "{name}");
        }
    }

    #[test]
    fn identical_texts_print_once_and_missing_texts_say_so() {
        let c = |name: &str, text: &str| Component {
            name: name.into(),
            version: "1.0.0".into(),
            declared: "MIT".into(),
            text: text.into(),
        };
        let out = render(vec![c("b", "MIT text"), c("a", "MIT text"), c("z", "")]);
        assert_eq!(out.matches("MIT text").count(), 1);
        assert!(out.contains("  - a 1.0.0 [MIT]\n  - b 1.0.0 [MIT]"));
        assert!(out.contains("no licence file shipped"));
        assert_eq!(
            render(vec![c("b", "t"), c("a", "t")]),
            render(vec![c("a", "t"), c("b", "t")])
        );
    }

    #[test]
    fn only_normal_edges_of_the_app_are_walked() {
        let meta = serde_json::json!({
            "packages": [
                {"id": "app", "name": "pingilot", "source": null, "manifest_path": "/x/Cargo.toml"},
                {"id": "dep", "name": "dep", "version": "1.0.0", "source": "registry", "license": "MIT",
                 "manifest_path": "/nonexistent/dep/Cargo.toml"},
                {"id": "devdep", "name": "devdep", "version": "1.0.0", "source": "registry", "license": "MIT",
                 "manifest_path": "/nonexistent/devdep/Cargo.toml"}
            ],
            "resolve": {"nodes": [
                {"id": "app", "deps": [
                    {"pkg": "dep", "dep_kinds": [{"kind": null}]},
                    {"pkg": "devdep", "dep_kinds": [{"kind": "dev"}]}
                ]},
                {"id": "dep", "deps": []},
                {"id": "devdep", "deps": []}
            ]}
        });
        let names: Vec<String> = components_from_metadata(&meta)
            .expect("metadata")
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["dep"]);
    }
}
