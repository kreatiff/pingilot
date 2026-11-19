//! `cargo xtask <command>`: repo automation. See docs/SPEC.md "Recipes" and "Milestones".

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
Usage: cargo xtask <command>

Commands:
  import-ferdium <ferdium-recipes-path> <id>...  Import Ferdium recipes (M2)
  check-recipes                                 Validate bundled recipes (M2)
  serve-test-pages                               Serve tests/pages on localhost
  package                                       Build the signed installer (M5)
  help                                          Show this message
";

/// Fixed port so manual and live-verification runs can target the local test
/// pages without extra configuration.
const PORT: u16 = 4731;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(cmd @ ("import-ferdium" | "check-recipes")) => not_yet(cmd, "M2"),
        Some("serve-test-pages") => serve_test_pages(),
        Some(cmd @ "package") => not_yet(cmd, "M5"),
        Some(other) => {
            eprintln!("unknown command: {other}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn not_yet(cmd: &str, milestone: &str) -> ExitCode {
    eprintln!("`{cmd}` is not implemented yet. It lands in {milestone} (see docs/SPEC.md).");
    ExitCode::FAILURE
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
    let relative = request_path.trim_start_matches('/');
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
