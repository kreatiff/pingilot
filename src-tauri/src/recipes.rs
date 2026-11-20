//! Runtime recipe catalog and injected-script assembly (M2).
//!
//! SPEC: "Recipes" & "Injection layer and bridge". Bundled recipes are
//! embedded at compile time so the app works regardless of working directory;
//! user recipes in `app_data_dir()/recipes/` override bundled ones by id.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use pingilot_core::config::ServiceConfig;
use pingilot_core::recipe::{RecipeManifest, validate_webview_js};
use serde::Serialize;

use crate::bridge::{
    BRIDGE_JS, FERDIUM_SHIM_JS, LOGIN_DETECT_JS, MEDIA_JS, NOTIFICATION_SHIM_JS, RECIPE_WRAPPER_JS,
};

macro_rules! bundled_recipe {
    ($id:literal) => {
        (
            $id,
            include_str!(concat!("../../recipes/", $id, "/package.json")),
            include_str!(concat!("../../recipes/", $id, "/webview.js")),
            include_str!(concat!("../../recipes/", $id, "/icon.svg")),
        )
    };
}

const BUNDLED_RECIPES: &[(&str, &str, &str, &str)] = &[
    bundled_recipe!("whatsapp"),
    bundled_recipe!("slack"),
    bundled_recipe!("gmail"),
    bundled_recipe!("googlecalendar"),
    bundled_recipe!("outlook"),
    bundled_recipe!("msteams"),
    bundled_recipe!("discord"),
    bundled_recipe!("telegram"),
    bundled_recipe!("messenger"),
    bundled_recipe!("googlechat"),
];

#[derive(Debug, Clone)]
pub struct LoadedRecipe {
    pub manifest: RecipeManifest,
    pub webview_js: String,
    pub icon_svg: String,
    pub assets: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct RecipeCatalog {
    order: Vec<String>,
    by_id: HashMap<String, LoadedRecipe>,
}

impl Default for RecipeCatalog {
    fn default() -> Self {
        Self::load(None)
    }
}

impl RecipeCatalog {
    /// Load all bundled recipes, then overlay any valid user recipes in
    /// `user_recipes_dir`.
    pub fn load(user_recipes_dir: Option<&Path>) -> Self {
        let mut order = Vec::new();
        let mut by_id = HashMap::new();

        for &(id, pkg_json, webview_js, icon_svg) in BUNDLED_RECIPES {
            match RecipeManifest::from_json(pkg_json) {
                Ok(manifest) => {
                    order.push(id.to_string());
                    by_id.insert(
                        id.to_string(),
                        LoadedRecipe {
                            manifest,
                            webview_js: webview_js.to_string(),
                            icon_svg: icon_svg.to_string(),
                            assets: BTreeMap::new(),
                        },
                    );
                }
                Err(err) => {
                    tracing::error!(recipe_id = id, ?err, "failed to parse bundled recipe");
                }
            }
        }

        if let Some(dir) = user_recipes_dir.filter(|d| d.is_dir()) {
            load_user_recipes(dir, &mut order, &mut by_id);
        }

        Self { order, by_id }
    }

    pub fn get(&self, id: &str) -> Option<&LoadedRecipe> {
        self.by_id.get(id)
    }

    pub fn list(&self) -> Vec<&LoadedRecipe> {
        self.order
            .iter()
            .filter_map(|id| self.by_id.get(id))
            .collect()
    }
}

fn load_user_recipes(
    dir: &Path,
    order: &mut Vec<String>,
    by_id: &mut HashMap<String, LoadedRecipe>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<(String, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    for (id, path) in dirs {
        match load_recipe_dir(&id, &path) {
            Ok(loaded) => {
                if !by_id.contains_key(&id) {
                    order.push(id.clone());
                }
                by_id.insert(id, loaded);
            }
            Err(err) => {
                tracing::warn!(recipe_id = %id, err, "skipping invalid user recipe");
            }
        }
    }
}

fn load_recipe_dir(id: &str, dir: &Path) -> Result<LoadedRecipe, String> {
    let pkg_json = fs::read_to_string(dir.join("package.json"))
        .map_err(|err| format!("read package.json: {err}"))?;
    let manifest = RecipeManifest::from_json(&pkg_json).map_err(|err| err.to_string())?;
    manifest.validate(id).map_err(|err| err.to_string())?;

    let webview_js = fs::read_to_string(dir.join("webview.js"))
        .map_err(|err| format!("read webview.js: {err}"))?;
    validate_webview_js(&webview_js).map_err(|err| err.to_string())?;

    let icon_svg =
        fs::read_to_string(dir.join("icon.svg")).map_err(|err| format!("read icon.svg: {err}"))?;

    let mut assets = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.filter_map(Result::ok) {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(name.as_str(), "webview.js" | "index.js") {
                continue;
            }
            if (name.ends_with(".css") || name.ends_with(".js"))
                && let Ok(content) = fs::read_to_string(&p)
            {
                assets.insert(name, content);
            }
        }
    }

    Ok(LoadedRecipe {
        manifest,
        webview_js,
        icon_svg,
        assets,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecipeSettings<'a> {
    team_id: Option<&'a str>,
}

/// Assemble the ordered main-frame `AddScriptToExecuteOnDocumentCreated`
/// scripts for one service webview (SPEC "Injection layer and bridge").
pub fn assemble_init_scripts(
    recipe: Option<&LoadedRecipe>,
    service: &ServiceConfig,
    login_detect: bool,
) -> Vec<String> {
    let mut scripts = Vec::new();

    let assets_json = recipe
        .and_then(|r| serde_json::to_string(&r.assets).ok())
        .unwrap_or_else(|| "{}".to_string());
    scripts.push(format!(
        "window.__pingilotAssets = {assets_json};\n{BRIDGE_JS}"
    ));
    scripts.push(FERDIUM_SHIM_JS.to_string());
    scripts.push(MEDIA_JS.to_string());
    scripts.push(NOTIFICATION_SHIM_JS.to_string());
    if login_detect {
        scripts.push(LOGIN_DETECT_JS.to_string());
    }

    if let Some(recipe) = recipe {
        if recipe.assets.contains_key("service.css") {
            scripts.push(dom_ready_script(
                "window.Ferdium && window.Ferdium.injectCSS('service.css');",
            ));
        }
        scripts.push(render_recipe_wrapper(recipe, service));
    }

    if let Some(css) = service
        .custom_css
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        if let Ok(css_json) = serde_json::to_string(css) {
            let body = format!(
                "try {{ const s = new CSSStyleSheet(); s.replaceSync({css_json}); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; }} catch (_) {{}}"
            );
            scripts.push(dom_ready_script(&body));
        }
    }

    if let Some(js) = service
        .custom_js
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        scripts.push(dom_ready_script(js));
    }

    scripts
}

fn render_recipe_wrapper(recipe: &LoadedRecipe, service: &ServiceConfig) -> String {
    let settings_json = serde_json::to_string(&RecipeSettings {
        team_id: service.team_id.as_deref(),
    })
    .unwrap_or_else(|_| "{}".to_string());
    // Substitute metadata and settings before embedding the recipe source so
    // nothing inside `webview.js` can trigger placeholder replacement.
    let rendered = RECIPE_WRAPPER_JS
        .replace("__RECIPE_ID__", &recipe.manifest.id)
        .replace("__RECIPE_VERSION__", &recipe.manifest.version)
        .replace("/*__SETTINGS__*/ {}", &settings_json)
        .replace("/*__SETTINGS__*/", &settings_json);
    rendered.replace("/*__RECIPE_SOURCE__*/", &recipe.webview_js)
}

fn dom_ready_script(body: &str) -> String {
    format!(
        "(() => {{ const run = () => {{ {body} }}; if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run, {{ once: true }}); else run(); }})();"
    )
}

/// Precedence (SPEC "User agent"): `service.user_agent`, then
/// `recipe.pingilot.userAgent`, then `None` (WebView2 default Edge UA).
pub fn effective_user_agent(
    recipe: Option<&LoadedRecipe>,
    service: &ServiceConfig,
) -> Option<String> {
    service
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            recipe
                .and_then(|r| r.manifest.pingilot.as_ref()?.user_agent.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_ten_bundled_recipes_in_order() {
        let catalog = RecipeCatalog::load(None);
        let ids: Vec<&str> = catalog
            .list()
            .into_iter()
            .map(|r| r.manifest.id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "whatsapp",
                "slack",
                "gmail",
                "googlecalendar",
                "outlook",
                "msteams",
                "discord",
                "telegram",
                "messenger",
                "googlechat",
            ]
        );
    }

    #[test]
    fn user_recipe_overrides_bundled_and_loads_assets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let override_dir = dir.path().join("slack");
        fs::create_dir_all(&override_dir).expect("mkdir");
        fs::write(
            override_dir.join("package.json"),
            r#"{"id":"slack","name":"Slack Custom","version":"2.0.0","config":{"serviceURL":"https://{teamId}.slack.com","hasTeamId":true}}"#,
        )
        .expect("pkg");
        fs::write(
            override_dir.join("webview.js"),
            "module.exports = (Ferdium) => { Ferdium.setBadge(5, 0); };",
        )
        .expect("js");
        fs::write(override_dir.join("icon.svg"), "<svg id='u'/>").expect("svg");
        fs::write(override_dir.join("service.css"), "body { opacity: 1; }").expect("css");
        fs::write(override_dir.join("extra.js"), "window.__extra = true;").expect("extra");

        let catalog = RecipeCatalog::load(Some(dir.path()));
        let slack = catalog.get("slack").expect("slack");
        assert_eq!(slack.manifest.name, "Slack Custom");
        assert_eq!(
            slack.assets.get("service.css").map(String::as_str),
            Some("body { opacity: 1; }")
        );
        assert_eq!(
            slack.assets.get("extra.js").map(String::as_str),
            Some("window.__extra = true;")
        );
    }

    #[test]
    fn assemble_init_scripts_substitutes_placeholders_in_order() {
        let catalog = RecipeCatalog::load(None);
        let slack = catalog.get("slack").expect("slack");
        let mut svc = ServiceConfig::new("slack", "Acme", "https://acme.slack.com");
        svc.team_id = Some("acme".into());
        svc.custom_css = Some("h1 { color: red; }".into());
        svc.custom_js = Some("window.__after = 1;".into());

        let scripts = assemble_init_scripts(Some(slack), &svc, false);
        assert_eq!(scripts.len(), 7);
        assert!(scripts[0].contains("window.__pingilotAssets"));
        assert!(scripts[0].contains("window.__pingilot"));
        assert!(scripts[1].contains("window.Ferdium"));
        assert!(scripts[2].contains("__pingilotMediaWrapped"));
        assert!(scripts[3].contains("__pingilotNotifWrapped"));
        assert!(scripts[4].contains(r#"{"teamId":"acme"}"#));
        assert!(!scripts[4].contains("/*__SETTINGS__*/"));
        assert!(!scripts[4].contains("__RECIPE_ID__"));
        assert!(!scripts[4].contains("/*__RECIPE_SOURCE__*/"));
        assert!(scripts[5].contains("CSSStyleSheet"));
        assert!(scripts[6].contains("window.__after = 1;"));
    }

    #[test]
    fn user_agent_precedence_prefers_service_over_recipe() {
        let dir = tempfile::tempdir().expect("tempdir");
        let r_dir = dir.path().join("customua");
        fs::create_dir_all(&r_dir).expect("mkdir");
        fs::write(
            r_dir.join("package.json"),
            r#"{"id":"customua","name":"CustomUA","version":"1.0.0","config":{"serviceURL":"https://a.example"},"pingilot":{"userAgent":"RecipeUA/1.0"}}"#,
        )
        .expect("pkg");
        fs::write(r_dir.join("webview.js"), "module.exports = () => {};").expect("js");
        fs::write(r_dir.join("icon.svg"), "<svg/>").expect("svg");

        let catalog = RecipeCatalog::load(Some(dir.path()));
        let recipe = catalog.get("customua");
        let mut svc = ServiceConfig::new("customua", "Svc", "https://a.example");
        assert_eq!(
            effective_user_agent(recipe, &svc).as_deref(),
            Some("RecipeUA/1.0")
        );
        svc.user_agent = Some("ServiceUA/2.0".into());
        assert_eq!(
            effective_user_agent(recipe, &svc).as_deref(),
            Some("ServiceUA/2.0")
        );
    }
}
