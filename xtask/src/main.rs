//! `cargo xtask <command>`: repo automation. See docs/SPEC.md "Recipes" and "Milestones".

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use pingilot_core::recipe::{RecipeManifest, validate_webview_js};

mod ci;
mod licenses;

const HELP: &str = "\
Usage: cargo xtask <command>

Commands:
  import-ferdium <ferdium-recipes-path> <id>...  Import Ferdium recipes
  check-recipes                                  Validate bundled recipes
  serve-test-pages                               Serve tests/pages on localhost
  licenses [--check]                             Write (or verify) the third-party licence file
  package                                        Build the NSIS installer and check its size
  ci [core|app|all]                              Run the CI checks locally (default: all)
  help                                           Show this message
";

/// Fixed port so manual and live-verification runs can target the local test
/// pages without extra configuration.
const PORT: u16 = 4731;

const MIT_NOTICE: &str = "\
MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("import-ferdium") => import_ferdium(&args[1..]),
        Some("check-recipes") => check_recipes(),
        Some("serve-test-pages") => serve_test_pages(),
        Some("licenses") => licenses_command(args.get(1).map(String::as_str)),
        Some("package") => package(),
        Some("ci") => ci::run(args.get(1).map(String::as_str)),
        Some(other) => {
            eprintln!("unknown command: {other}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

/// Installer size budget from the spec (20 MB, without the WebView2 bootstrapper).
const INSTALLER_BUDGET_BYTES: u64 = 20 * 1024 * 1024;

fn licenses_command(flag: Option<&str>) -> ExitCode {
    let check = match flag {
        None => false,
        Some("--check") => true,
        Some(other) => {
            eprintln!("unknown option: {other}\n\n{HELP}");
            return ExitCode::FAILURE;
        }
    };
    match write_or_check_licenses(check) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("licenses failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn write_or_check_licenses(check: bool) -> Result<String, String> {
    let root = repo_root()?;
    let text = licenses::generate(&root)?;
    let path = licenses::output_path(&root);
    if check {
        let current = fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if current != text {
            return Err(format!(
                "{} is out of date; run `cargo xtask licenses` and commit it",
                path.display()
            ));
        }
        return Ok(format!("{} is up to date", path.display()));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    fs::write(&path, &text).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(format!("Wrote {} ({} bytes)", path.display(), text.len()))
}

/// Builds the installer with `pnpm tauri build`, then enforces the size budget.
/// Signing is not done here: it needs a certificate (see docs/plans/M5.md).
fn package() -> ExitCode {
    match run_package() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("package failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_package() -> Result<(), String> {
    let root = repo_root()?;
    write_or_check_licenses(true)?;
    let status = pnpm_command()
        .args(["tauri", "build"])
        .current_dir(&root)
        .status()
        .map_err(|err| format!("could not run pnpm: {err}"))?;
    if !status.success() {
        return Err("pnpm tauri build failed".into());
    }
    let installer = newest_installer(&root.join("target/release/bundle/nsis"))?;
    let size = fs::metadata(&installer)
        .map_err(|err| format!("{}: {err}", installer.display()))?
        .len();
    println!("Installer: {} ({size} bytes)", installer.display());
    check_installer_size(size)
}

/// `pnpm` is a `.cmd` shim on Windows, which `Command` cannot start directly.
fn pnpm_command() -> Command {
    if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "pnpm"]);
        command
    } else {
        Command::new("pnpm")
    }
}

fn newest_installer(dir: &Path) -> Result<PathBuf, String> {
    let mut installers: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(dir)
        .map_err(|err| format!("{}: {err}", dir.display()))?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "exe"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    installers.sort();
    installers
        .pop()
        .map(|(_, path)| path)
        .ok_or_else(|| format!("no installer found in {}", dir.display()))
}

fn check_installer_size(bytes: u64) -> Result<(), String> {
    if bytes > INSTALLER_BUDGET_BYTES {
        return Err(format!(
            "installer is {bytes} bytes, over the {INSTALLER_BUDGET_BYTES} byte (20 MB) budget"
        ));
    }
    Ok(())
}

fn repo_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "xtask has no parent directory".to_string())
}

fn check_recipes() -> ExitCode {
    let root = match repo_root() {
        Ok(root) => root.join("recipes"),
        Err(err) => {
            eprintln!("check-recipes failed: {err}");
            return ExitCode::FAILURE;
        }
    };
    match check_recipes_in_dir(&root) {
        Ok(count) => {
            println!("Validated {count} recipes in {}", root.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("check-recipes failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn import_ferdium(args: &[String]) -> ExitCode {
    if args.len() < 2 {
        eprintln!("Usage: cargo xtask import-ferdium <ferdium-recipes-path> <id>...");
        return ExitCode::FAILURE;
    }
    let source_root = Path::new(&args[0]);
    let dest_root = match repo_root() {
        Ok(root) => root.join("recipes"),
        Err(err) => {
            eprintln!("import-ferdium failed: {err}");
            return ExitCode::FAILURE;
        }
    };
    match import_ferdium_from(source_root, &dest_root, &args[1..]) {
        Ok(()) => {
            println!("Imported {} recipe(s)", args.len() - 1);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("import-ferdium failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn read_non_empty(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|err| format!("missing or unreadable {}: {err}", path.display()))?;
    if text.trim().is_empty() {
        return Err(format!("{} is empty", path.display()));
    }
    Ok(text)
}

fn check_recipes_in_dir(recipes_root: &Path) -> Result<usize, String> {
    if !recipes_root.is_dir() {
        return Err(format!(
            "recipes directory not found: {}",
            recipes_root.display()
        ));
    }
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    let entries = fs::read_dir(recipes_root)
        .map_err(|err| format!("failed to read {}: {err}", recipes_root.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("failed to read entry: {err}"))?;
        let path = entry.path();
        if path.is_dir() {
            let id = entry.file_name().to_string_lossy().into_owned();
            dirs.push((id, path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));

    let mut count = 0usize;
    for (id, dir) in dirs {
        for required in [
            "package.json",
            "webview.js",
            "icon.svg",
            "LICENSE",
            "SOURCE",
        ] {
            let _ = read_non_empty(&dir.join(required))?;
        }
        let manifest_text = read_non_empty(&dir.join("package.json"))?;
        let _: serde_json::Value = serde_json::from_str(&manifest_text)
            .map_err(|err| format!("{id}/package.json invalid JSON: {err}"))?;
        let manifest = RecipeManifest::from_json(&manifest_text)
            .map_err(|err| format!("{id}/package.json: {err}"))?;
        manifest
            .validate(&id)
            .map_err(|err| format!("{id}/package.json: {err}"))?;

        let webview_js = read_non_empty(&dir.join("webview.js"))?;
        validate_webview_js(&webview_js).map_err(|err| format!("{id}/webview.js: {err}"))?;
        count += 1;
    }

    if count == 0 {
        return Err(format!("no recipes found in {}", recipes_root.display()));
    }
    Ok(count)
}

fn import_ferdium_from(
    source_root: &Path,
    dest_recipes_root: &Path,
    ids: &[String],
) -> Result<(), String> {
    if ids.is_empty() {
        return Err("at least one recipe id is required".into());
    }
    fs::create_dir_all(dest_recipes_root)
        .map_err(|err| format!("failed to create {}: {err}", dest_recipes_root.display()))?;

    let upstream_repo = git_output(source_root, &["remote", "get-url", "origin"])
        .unwrap_or_else(|| source_root.display().to_string());
    let commit =
        git_output(source_root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "local".to_string());

    for id in ids {
        let src_dir = if source_root.join("recipes").join(id).is_dir() {
            source_root.join("recipes").join(id)
        } else if source_root.join(id).is_dir() {
            source_root.join(id)
        } else {
            return Err(format!(
                "recipe {id} not found under {}",
                source_root.display()
            ));
        };

        let manifest_text = read_non_empty(&src_dir.join("package.json"))?;
        let manifest = RecipeManifest::from_json(&manifest_text)
            .map_err(|err| format!("{id}/package.json: {err}"))?;
        manifest
            .validate(id)
            .map_err(|err| format!("{id}/package.json: {err}"))?;

        let webview_js = read_non_empty(&src_dir.join("webview.js"))?;
        validate_webview_js(&webview_js).map_err(|err| format!("{id}/webview.js: {err}"))?;
        let _ = read_non_empty(&src_dir.join("icon.svg"))?;

        let index_path = src_dir.join("index.js");
        if index_path.is_file() {
            let index_js = fs::read_to_string(&index_path).unwrap_or_default();
            if has_custom_index_logic(&index_js) {
                eprintln!(
                    "warning: {id}/index.js has custom logic (e.g. overrideUserAgent); port it to pingilot in package.json"
                );
            }
        }

        let dst_dir = dest_recipes_root.join(id);
        fs::create_dir_all(&dst_dir)
            .map_err(|err| format!("failed to create {}: {err}", dst_dir.display()))?;

        fs::copy(src_dir.join("package.json"), dst_dir.join("package.json"))
            .map_err(|err| format!("copy {id}/package.json: {err}"))?;
        fs::copy(src_dir.join("webview.js"), dst_dir.join("webview.js"))
            .map_err(|err| format!("copy {id}/webview.js: {err}"))?;
        fs::copy(src_dir.join("icon.svg"), dst_dir.join("icon.svg"))
            .map_err(|err| format!("copy {id}/icon.svg: {err}"))?;

        for entry in fs::read_dir(&src_dir)
            .map_err(|err| format!("failed to read {}: {err}", src_dir.display()))?
        {
            let entry = entry.map_err(|err| format!("failed to read entry: {err}"))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(
                name.as_str(),
                "package.json" | "webview.js" | "icon.svg" | "index.js"
            ) {
                continue;
            }
            if name.ends_with(".css") || name.ends_with(".js") {
                fs::copy(&path, dst_dir.join(&name))
                    .map_err(|err| format!("copy {id}/{name}: {err}"))?;
            }
        }

        let license = if src_dir.join("LICENSE").is_file() {
            fs::read_to_string(src_dir.join("LICENSE")).unwrap_or_else(|_| MIT_NOTICE.into())
        } else if source_root.join("LICENSE").is_file() {
            fs::read_to_string(source_root.join("LICENSE")).unwrap_or_else(|_| MIT_NOTICE.into())
        } else {
            MIT_NOTICE.to_string()
        };
        fs::write(dst_dir.join("LICENSE"), license)
            .map_err(|err| format!("write {id}/LICENSE: {err}"))?;

        let source_meta = format!("repo: {upstream_repo}\ncommit: {commit}\nrecipe: {id}\n");
        fs::write(dst_dir.join("SOURCE"), source_meta)
            .map_err(|err| format!("write {id}/SOURCE: {err}"))?;
    }

    Ok(())
}

fn git_output(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn has_custom_index_logic(source: &str) -> bool {
    let stripped = strip_js_comments_and_whitespace(source);
    !matches!(
        stripped.as_str(),
        "" | "module.exports=Ferdium=>Ferdium"
            | "module.exports=Ferdium=>Ferdium;"
            | "module.exports=(Ferdium)=>Ferdium"
            | "module.exports=(Ferdium)=>Ferdium;"
            | "module.exports=Ferdi=>Ferdi"
            | "module.exports=Ferdi=>Ferdi;"
            | "module.exports=(Ferdi)=>Ferdi"
            | "module.exports=(Ferdi)=>Ferdi;"
    )
}

fn strip_js_comments_and_whitespace(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let ch = source[i..].chars().next().unwrap_or_default();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Minimal static file server for `tests/pages`, used by manual and live
/// testing in M1-M3 (notifications, the badge title fallback, strict CSP,
/// popups, media). GET-only, no keep-alive, loopback only: this is a dev tool,
/// not part of the shipped app (SPEC D10: Pingilot itself makes no network calls).
fn serve_test_pages() -> ExitCode {
    let root = match test_pages_root() {
        Ok(root) => root,
        Err(err) => {
            eprintln!("could not find tests/pages: {err}");
            return ExitCode::FAILURE;
        }
    };

    let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("could not bind 127.0.0.1:{PORT}: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "Serving {} on http://127.0.0.1:{PORT}/ (Ctrl+C to stop)",
        root.display()
    );

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_connection(stream, &root),
            Err(err) => eprintln!("connection failed: {err}"),
        }
    }
    ExitCode::SUCCESS
}

fn test_pages_root() -> std::io::Result<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("xtask has no parent directory"))?
        .join("tests/pages");
    if root.is_dir() {
        Ok(root)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            root.display().to_string(),
        ))
    }
}

fn handle_connection(mut stream: TcpStream, root: &Path) {
    let mut reader = BufReader::new(&stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }
    // Drain the rest of the request headers; we don't need them.
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(_) => continue,
            Err(_) => break,
        }
    }

    let Some(path) = request_line.split_whitespace().nth(1) else {
        return;
    };
    let requested = if path == "/" { "/notify.html" } else { path };
    let response = match serve_path(root, requested) {
        Some(body) => {
            let mut head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes();
            head.extend(body);
            head
        }
        None => {
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
    };
    let _ = stream.write_all(&response);
}

/// Resolves `request_path` to a file under `root`, rejecting anything that
/// would escape it (no `..`, no absolute paths beyond `root`).
fn serve_path(root: &Path, request_path: &str) -> Option<Vec<u8>> {
    let path_only = request_path
        .split(['?', '#'])
        .next()
        .unwrap_or(request_path);
    let clean = if path_only == "/" {
        "/notify.html"
    } else {
        path_only
    };
    let relative = clean.trim_start_matches('/');
    if relative.is_empty() || relative.contains("..") {
        return None;
    }
    let full_path = root.join(relative);
    if !full_path.starts_with(root) {
        return None;
    }
    let mut file = std::fs::File::open(full_path).ok()?;
    let mut body = Vec::new();
    file.read_to_end(&mut body).ok()?;
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_and_check_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let upstream = dir.path().join("ferdium-recipes");
        let recipe_src = upstream.join("recipes/slack");
        fs::create_dir_all(&recipe_src).expect("mkdir");
        fs::write(
            recipe_src.join("package.json"),
            r#"{"id":"slack","name":"Slack","version":"1.0.0","config":{"serviceURL":"https://{teamId}.slack.com","hasTeamId":true}}"#,
        )
        .expect("write pkg");
        fs::write(
            recipe_src.join("webview.js"),
            "module.exports = (Ferdium) => { Ferdium.loop(() => Ferdium.setBadge(1, 0)); };",
        )
        .expect("write webview");
        fs::write(recipe_src.join("icon.svg"), "<svg></svg>").expect("write icon");
        fs::write(recipe_src.join("service.css"), "body { color: inherit; }").expect("write css");
        fs::write(
            recipe_src.join("index.js"),
            "module.exports = Ferdium => Ferdium;",
        )
        .expect("write index");

        let dest = dir.path().join("recipes");
        import_ferdium_from(&upstream, &dest, &["slack".into()]).expect("import");

        assert!(dest.join("slack/service.css").is_file());
        assert!(dest.join("slack/LICENSE").is_file());
        assert!(dest.join("slack/SOURCE").is_file());
        assert!(!dest.join("slack/index.js").exists());
        assert_eq!(check_recipes_in_dir(&dest).expect("check"), 1);
    }

    #[test]
    fn detects_custom_index_js_and_rejects_electron() {
        assert!(!has_custom_index_logic(
            "// pass-through\nmodule.exports = Ferdium => Ferdium;"
        ));
        assert!(has_custom_index_logic(
            "module.exports = Ferdium => class Slack extends Ferdium { overrideUserAgent() { return 'x'; } };"
        ));

        let dir = tempfile::tempdir().expect("tempdir");
        let upstream = dir.path().join("upstream");
        let bad = upstream.join("bad");
        fs::create_dir_all(&bad).expect("mkdir");
        fs::write(
            bad.join("package.json"),
            r#"{"id":"bad","name":"Bad","version":"1.0.0","config":{"serviceURL":"https://bad.example"}}"#,
        )
        .expect("write pkg");
        fs::write(bad.join("webview.js"), "require('electron');").expect("write bad js");
        fs::write(bad.join("icon.svg"), "<svg/>").expect("write icon");

        let dest = dir.path().join("out");
        assert!(import_ferdium_from(&upstream, &dest, &["bad".into()]).is_err());
    }

    #[test]
    fn installer_size_budget_is_enforced() {
        assert!(check_installer_size(INSTALLER_BUDGET_BYTES).is_ok());
        assert!(check_installer_size(INSTALLER_BUDGET_BYTES + 1).is_err());
    }

    #[test]
    fn serve_path_strips_query_and_blocks_traversal() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("popup.html"), "<h1>Popup</h1>").expect("write");
        assert_eq!(
            serve_path(dir.path(), "/popup.html?mode=child"),
            Some(b"<h1>Popup</h1>".to_vec())
        );
        assert_eq!(serve_path(dir.path(), "/../secret.txt?x=1"), None);
    }
}
