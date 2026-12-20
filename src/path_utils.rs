// path_utils.rs
// Turns whatever the user types or drags into the terminal into a usable path,
// and checks that the folder can really be read / written.

use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

/// Why an input or output folder could not be used.
#[derive(Debug)]
pub enum PathError {
    Empty,
    DoesNotExist(String),
    NotADirectory(String),
    PermissionDenied(String),
    NotAccessible(String, String),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            PathError::Empty => write!(f, "No folder path was entered."),
            PathError::DoesNotExist(p) => write!(f, "Folder not found: {}", p),
            PathError::NotADirectory(p) => write!(f, "This is a file, not a folder: {}", p),
            PathError::PermissionDenied(p) => write!(
                f,
                "Permission denied: {}\n   On macOS, your terminal may need access to external/removable drives \
                 (System Settings > Privacy & Security > Files and Folders, or Full Disk Access).",
                p
            ),
            PathError::NotAccessible(p, why) => {
                write!(f, "Cannot use folder: {} ({})", p, why)?;
                if cfg!(target_os = "macos") && p.starts_with("/Volumes/") {
                    write!(f, "\n   Note: NTFS drives are read-only on macOS by default.")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for PathError {}

/// Clean a path string typed or dragged into the terminal.
///
/// Handles:
/// - surrounding whitespace / trailing newline / the trailing space a drag-and-drop adds
/// - one pair of surrounding single or double quotes (Windows, some terminals)
/// - PowerShell drag-and-drop form: `& 'C:\My Photos\Takeout'`
/// - macOS/Linux shell escapes: `/Volumes/My\ Drive/Megha\'s\ Photos\ \(1\)`
/// - a leading `~` (home folder)
///
/// On Windows backslashes are real path separators and are never stripped.
pub fn normalize_path_input(input: &str) -> String {
    let mut s = input.trim();

    // PowerShell drag-and-drop: `& 'path'`
    if let Some(rest) = s.strip_prefix('&') {
        let rest = rest.trim_start();
        if rest.starts_with('\'') || rest.starts_with('"') {
            s = rest;
        }
    }

    if cfg!(windows) {
        // A path in one matching pair of quotes is taken literally; backslashes are
        // real path separators and must stay.
        for quote in ['\'', '"'] {
            if s.len() >= 2 && s.starts_with(quote) && s.ends_with(quote) {
                return expand_home(&s[1..s.len() - 1]);
            }
        }
        return expand_home(s);
    }

    // macOS/Linux: read the text the way a shell would. If the quoting is
    // unbalanced (e.g. a typed name with a lone apostrophe), use it as typed.
    match parse_shell_word(s) {
        Some(word) => expand_home(&word),
        // Malformed quoting, e.g. '/path/Megha's Takeout' typed by hand:
        // drop one surrounding pair of quotes if there is one.
        None => expand_home(strip_surrounding_quotes(s)),
    }
}

/// Remove one matching pair of single or double quotes around `s`, if present.
fn strip_surrounding_quotes(s: &str) -> &str {
    for quote in ['\'', '"'] {
        if s.len() >= 2 && s.starts_with(quote) && s.ends_with(quote) {
            return &s[1..s.len() - 1];
        }
    }
    s
}

/// Decode shell quoting, so every way a terminal can write a dragged path works:
/// - `My\ Drive`, `Megha\'s`, `\(1\)`      backslash escapes
/// - `'My Drive'`                          single quotes (literal)
/// - `"My Drive"`                          double quotes (`\"`, `\\`, `\$`, `\`` escapes)
/// - `'Doc'\''s'`                          what macOS writes when a name has an apostrophe
///
/// Returns `None` if a quote is never closed.
fn parse_shell_word(s: &str) -> Option<String> {
    #[derive(PartialEq)]
    enum State { Plain, Single, Double }
    let mut state = State::Plain;
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match state {
            State::Plain => match c {
                '\\' => match chars.next() {
                    Some(next) => out.push(next),
                    None => out.push('\\'),
                },
                '\'' => state = State::Single,
                '"' => state = State::Double,
                _ => out.push(c),
            },
            State::Single => {
                if c == '\'' { state = State::Plain } else { out.push(c) }
            }
            State::Double => match c {
                '"' => state = State::Plain,
                '\\' => match chars.next() {
                    Some(next) if matches!(next, '$' | '`' | '"' | '\\') => out.push(next),
                    Some(next) => { out.push('\\'); out.push(next); }
                    None => out.push('\\'),
                },
                _ => out.push(c),
            },
        }
    }
    if state == State::Plain { Some(out) } else { None }
}

/// Replace a leading `~` with the user's home folder.
fn expand_home(s: &str) -> String {
    let rest = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\"))
    };
    if let Some(rest) = rest {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        if let Some(home) = home {
            let mut p = PathBuf::from(home);
            if !rest.is_empty() {
                p.push(rest);
            }
            return p.to_string_lossy().to_string();
        }
    }
    s.to_string()
}

fn classify(e: &io::Error, path: &str) -> PathError {
    match e.kind() {
        io::ErrorKind::NotFound => PathError::DoesNotExist(path.to_string()),
        io::ErrorKind::PermissionDenied => PathError::PermissionDenied(path.to_string()),
        _ => PathError::NotAccessible(path.to_string(), e.to_string()),
    }
}

/// Resolve the raw text to an existing path. If the cleaned-up text does not
/// exist but the raw text does (e.g. a folder whose name really contains a
/// backslash), the raw text wins.
fn resolve(raw: &str) -> Result<PathBuf, PathError> {
    let raw_trimmed = raw.trim();
    if raw_trimmed.is_empty() {
        return Err(PathError::Empty);
    }
    let cleaned = normalize_path_input(raw);
    let cleaned_path = PathBuf::from(&cleaned);
    if cleaned_path.exists() {
        return Ok(cleaned_path);
    }
    let raw_path = PathBuf::from(raw_trimmed);
    if raw_path.exists() {
        return Ok(raw_path);
    }
    Err(PathError::DoesNotExist(cleaned))
}

/// The input folder must exist, be a folder and be readable.
pub fn validate_input_dir(raw: &str) -> Result<PathBuf, PathError> {
    let path = resolve(raw)?;
    let shown = path.display().to_string();
    if !path.is_dir() {
        return Err(PathError::NotADirectory(shown));
    }
    fs::read_dir(&path).map_err(|e| classify(&e, &shown))?;
    Ok(path)
}

/// The output folder is created if missing and must be writable.
pub fn validate_output_dir(raw: &str) -> Result<PathBuf, PathError> {
    if raw.trim().is_empty() {
        return Err(PathError::Empty);
    }
    let cleaned = normalize_path_input(raw);
    let mut path = PathBuf::from(&cleaned);
    if !path.exists() && !PathBuf::from(raw.trim()).exists() {
        let shown = path.display().to_string();
        fs::create_dir_all(&path).map_err(|e| classify(&e, &shown))?;
    } else if !path.exists() {
        path = PathBuf::from(raw.trim());
    }
    let shown = path.display().to_string();
    if !path.is_dir() {
        return Err(PathError::NotADirectory(shown));
    }
    // Prove we can write here (catches read-only drives before any work starts).
    let probe = path.join(".metasort_write_test");
    fs::File::create(&probe).map_err(|e| classify(&e, &shown))?;
    let _ = fs::remove_file(&probe);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("metasort_test_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn quotes_and_whitespace() {
        assert_eq!(normalize_path_input("  \"C:\\My Path\"  \n"), "C:\\My Path");
        assert_eq!(normalize_path_input("'C:\\My Path'"), "C:\\My Path");
    }

    #[test]
    fn powershell_drag_and_drop() {
        assert_eq!(normalize_path_input("& 'C:\\My Photos\\Takeout'"), "C:\\My Photos\\Takeout");
    }

    #[test]
    #[cfg(not(windows))]
    fn unix_shell_escapes() {
        assert_eq!(
            normalize_path_input("/Volumes/My\\ Passport/Google\\ Photos/Takeout \n"),
            "/Volumes/My Passport/Google Photos/Takeout"
        );
        assert_eq!(
            normalize_path_input("/Volumes/Megha\\'s\\ Drive\\ \\(Backup\\)"),
            "/Volumes/Megha's Drive (Backup)"
        );
        assert_eq!(normalize_path_input("/Volumes/My Passport/Takeout"), "/Volumes/My Passport/Takeout");
    }

    #[test]
    #[cfg(not(windows))]
    fn macos_apostrophe_drag_and_drop_form() {
        // What Terminal pastes for a folder named "Marriage_Doc's"
        assert_eq!(
            normalize_path_input("'/Users/apple/Music/Marriage_Doc'\\''s' \n"),
            "/Users/apple/Music/Marriage_Doc's"
        );
        assert_eq!(normalize_path_input("\"/Users/a/My \\\"Best\\\" Photos\""), "/Users/a/My \"Best\" Photos");
        // Unbalanced quote typed by hand is used as typed.
        assert_eq!(normalize_path_input("/Users/a/Megha's Photos"), "/Users/a/Megha's Photos");
    }

    #[test]
    #[cfg(not(windows))]
    fn tilde_is_expanded() {
        if let Some(home) = std::env::var_os("HOME") {
            let expected = PathBuf::from(home).join("Pictures");
            assert_eq!(normalize_path_input("~/Pictures"), expected.to_string_lossy());
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn input_dir_with_spaces_and_escapes_validates() {
        let base = temp_dir("in");
        let dir = base.join("My Drive (Backup)").join("Megha's Takeout");
        fs::create_dir_all(&dir).unwrap();
        let typed = dir.to_string_lossy().replace(' ', "\\ ").replace('(', "\\(").replace(')', "\\)").replace('\'', "\\'");
        assert_eq!(validate_input_dir(&format!("{} \n", typed)).unwrap(), dir);
        // Proper shell quoting (what a terminal writes for a name with an apostrophe)
        let shell_form = format!("'{}'", dir.to_string_lossy().replace('\'', "'\\''"));
        assert_eq!(validate_input_dir(&shell_form).unwrap(), dir);
        // Hand-typed, sloppy quoting is still accepted
        assert_eq!(validate_input_dir(&format!("'{}'", dir.display())).unwrap(), dir);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn missing_input_dir_is_reported() {
        assert!(matches!(validate_input_dir("/definitely/not/here/12345"), Err(PathError::DoesNotExist(_))));
        assert!(matches!(validate_input_dir("   "), Err(PathError::Empty)));
    }

    #[test]
    fn output_dir_is_created_and_writable() {
        let base = temp_dir("out");
        let out = base.join("New Folder With Spaces");
        let got = validate_output_dir(&out.to_string_lossy()).unwrap();
        assert!(got.is_dir());
        assert!(!got.join(".metasort_write_test").exists());
        let _ = fs::remove_dir_all(base);
    }
}
