//! Pure rules for where a download goes and whether it may be opened for the user.
//!
//! SPEC: "Downloads". The host (`pingilot-win`) calls these from WebView2's
//! `DownloadStarting`; nothing here touches the disk except through the `exists`
//! callback, so it runs on Linux CI.

use std::path::{Path, PathBuf};

const MAX_NAME_CHARS: usize = 120;
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A safe Windows file name from a name a page or server suggested: no folders, no characters
/// Windows rejects, no device names (`CON`), no trailing dots or spaces, and never empty.
pub fn sanitize_file_name(suggested: &str) -> String {
    let last = suggested.rsplit(['\\', '/']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() {
        return "download".to_string();
    }
    let (stem, ext) = split_extension(trimmed);
    let stem: String = stem.chars().take(MAX_NAME_CHARS).collect();
    let ext: String = ext.chars().take(16).collect();
    let stem = if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&stem)) {
        format!("_{stem}")
    } else {
        stem
    };
    format!("{stem}{ext}")
}

/// `("report", ".pdf")`; a leading dot alone is not an extension.
fn split_extension(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

/// `dir\name`, or `dir\name (2).ext`, `(3)`... when `exists` says the name is taken.
pub fn target_path(dir: &Path, suggested: &str, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
    let name = sanitize_file_name(suggested);
    let first = dir.join(&name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = split_extension(&name);
    (2..10_000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|candidate| !exists(candidate))
        .unwrap_or(first)
}

/// File types it is fine to open automatically: PDF, plain text, modern Office files, raster
/// images, audio, video and archives.
/// Anything that can run code (`.exe`, `.js`, `.lnk`, `.ps1`, `.msi`, ...) is never opened,
/// and neither is an unknown type, because a page chooses the file name.
pub fn safe_to_open(file_name: &str) -> bool {
    // No `svg` (can carry script), no legacy `doc`/`xls`/`ppt`/`rtf` and no OpenDocument files
    // (macro-capable): those are never opened automatically.
    const ALLOWED: &[&str] = &[
        "pdf", "txt", "csv", "md", "docx", "xlsx", "pptx", "png", "jpg", "jpeg", "gif", "webp",
        "bmp", "ico", "mp3", "wav", "ogg", "flac", "m4a", "mp4", "mkv", "webm", "mov", "avi",
        "zip", "7z",
    ];
    let name = sanitize_file_name(file_name);
    let (_, ext) = split_extension(&name);
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    // A double extension such as `invoice.pdf.exe` ends in `exe`, so the last one decides.
    ALLOWED.contains(&ext.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        for (input, want) in [
            ("report.pdf", "report.pdf"),
            (r"C:\Windows\System32\evil.dll", "evil.dll"),
            ("../../etc/passwd", "passwd"),
            ("a<b>c:d\"e|f?g*h.txt", "a_b_c_d_e_f_g_h.txt"),
            ("  spaced.txt. ", "spaced.txt"),
            ("CON.txt", "_CON.txt"),
            ("nul", "_nul"),
            ("", "download"),
            ("...", "download"),
            ("a\u{0}b.txt", "a_b.txt"),
            (".hidden", "hidden"),
        ] {
            assert_eq!(sanitize_file_name(input), want, "{input:?}");
        }
        let long = format!("{}.pdf", "x".repeat(500));
        let out = sanitize_file_name(&long);
        assert!(out.ends_with(".pdf") && out.chars().count() <= MAX_NAME_CHARS + 4);
    }

    #[test]
    fn a_taken_name_gets_a_number_before_the_extension() {
        let dir = Path::new("D");
        let taken: Vec<PathBuf> = vec![dir.join("a.pdf"), dir.join("a (2).pdf"), dir.join("noext")];
        let exists = |p: &Path| taken.contains(&p.to_path_buf());
        assert_eq!(target_path(dir, "b.pdf", &exists), dir.join("b.pdf"));
        assert_eq!(target_path(dir, "a.pdf", &exists), dir.join("a (3).pdf"));
        assert_eq!(target_path(dir, "noext", &exists), dir.join("noext (2)"));
        // A hostile suggested name cannot leave the folder.
        assert_eq!(target_path(dir, r"..\..\x.txt", &exists), dir.join("x.txt"));
    }

    #[test]
    fn only_inert_file_types_open_automatically() {
        for ok in ["a.pdf", "A.PNG", "movie.mp4", "x.docx", "bundle.zip"] {
            assert!(safe_to_open(ok), "{ok}");
        }
        for bad in [
            "setup.exe",
            "x.msi",
            "run.bat",
            "s.ps1",
            "a.js",
            "link.lnk",
            "invoice.pdf.exe",
            "page.html",
            "image.svg",
            "old.doc",
            "old.xls",
            "old.ppt",
            "memo.rtf",
            "sheet.odt",
            "noext",
            "a.pdf ",
            "weird.",
            "",
            r"C:\x\evil.cmd",
        ] {
            // `a.pdf ` trims to `a.pdf`; it is the only one allowed to pass.
            let expect = bad == "a.pdf ";
            assert_eq!(safe_to_open(bad), expect, "{bad:?}");
        }
    }
}
