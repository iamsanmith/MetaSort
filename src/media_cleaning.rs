// json_clean.rs
// JSON renaming/cleaning logic for MetaSort_v1.0.0 – Google Photos Takeout Organizer 

use std::fs;
use std::path::{Path, PathBuf};
use std::collections::{BTreeMap, HashMap};
use walkdir::WalkDir;
use regex::Regex;
use std::io::{self, Write};
use crate::utils::log_to_file;

pub fn separate_whatsapp_screenshots(base_path: &str, separate_wa_sc: bool) {
    if !separate_wa_sc {
        return;
    }
    let logs_dir = Path::new(base_path).join("logs");
    log_to_file(&logs_dir, "media_cleaning.log", "User chose to separate WhatsApp and Screenshot images.");
    let whatsapp_patterns = vec![
        Regex::new(r"(?i)^(IMG-\d{8}-WA\d+|IMG-WA\d+|WA\d+|VID-\d{8}-WA\d+|VID-WA\d+|WhatsApp Image \d{4}-\d{2}-\d{2} at \d{2}\.\d{2}\.\d{2}|WhatsApp Video \d{4}-\d{2}-\d{2} at \d{2}\.\d{2}\.\d{2})").unwrap(),
    ];
    let screenshot_patterns = vec![
        Regex::new(r"(?i)^(Screenshot(_| )?\d{4}-\d{2}-\d{2}(-| )?\d{2}(-|\.|:)?\d{2}(-|\.|:)?\d{2}|Screenshot \(\d+\)|Screen Shot \d{4}-\d{2}-\d{2} at \d{2}\.\d{2}\.\d{2}|Screenshot_\d+|Screenshot_\d{8}-\d{6}|スクリーンショット|Снимок экрана|Captura de pantalla|Capture d'écran|Bildschirmfoto|Istantanea|Skjermbilde|Skärmbild|Ekran görüntüsü|Zrzut ekranu|PrtSc|Snip)").unwrap(),
    ];
    let other_images_dir = Path::new(base_path).join("Other Images");
    let whatsapp_dir = other_images_dir.join("Whatsapp");
    let screenshots_dir = other_images_dir.join("Screenshots");
    let _ = fs::create_dir_all(&whatsapp_dir);
    let _ = fs::create_dir_all(&screenshots_dir);
    let all_files: Vec<_> = WalkDir::new(base_path).into_iter().filter_map(Result::ok).filter(|e| e.path().is_file()).collect();
    let total = all_files.len();
    let mut processed = 0;
    for entry in all_files {
        let path = entry.path();
        if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
            // WhatsApp
            if whatsapp_patterns.iter().any(|re| re.is_match(filename)) {
                let dest = whatsapp_dir.join(filename);
                let _ = fs::rename(path, &dest);
                log_to_file(&logs_dir, "media_cleaning.log", &format!("Moved WhatsApp image {:?} to {:?}", path, dest));
                // Move .json if exists
                let json_path = path.with_extension(format!("{}.json", path.extension().and_then(|e| e.to_str()).unwrap_or("")));
                if json_path.exists() {
                    let json_dest = whatsapp_dir.join(json_path.file_name().unwrap());
                    let _ = fs::rename(&json_path, &json_dest);
                    log_to_file(&logs_dir, "media_cleaning.log", &format!("Moved WhatsApp JSON {:?} to {:?}", json_path, json_dest));
                }
                processed += 1;
                print_progress(processed, total, path);
                continue;
            }
            // Screenshot
            if screenshot_patterns.iter().any(|re| re.is_match(filename)) {
                let dest = screenshots_dir.join(filename);
                let _ = fs::rename(path, &dest);
                log_to_file(&logs_dir, "media_cleaning.log", &format!("Moved Screenshot image {:?} to {:?}", path, dest));
                // Move .json if exists
                let json_path = path.with_extension(format!("{}.json", path.extension().and_then(|e| e.to_str()).unwrap_or("")));
                if json_path.exists() {
                    let json_dest = screenshots_dir.join(json_path.file_name().unwrap());
                    let _ = fs::rename(&json_path, &json_dest);
                    log_to_file(&logs_dir, "media_cleaning.log", &format!("Moved Screenshot JSON {:?} to {:?}", json_path, json_dest));
                }
                processed += 1;
                print_progress(processed, total, path);
            }
        }
    }
    println!("\n🧹 WhatsApp/Screenshot separation complete! Processed {} files.", processed);
}

fn print_progress(done: usize, total: usize, file: &Path) {
    let percent = if total > 0 { (done * 100) / total } else { 100 };
    let bar = "🧹".repeat(percent / 4);
    let fname = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    print!("\r🧹 Cleaning: {} {}% ({}/{}) | {}", bar, percent, done, total, fname);
    let _ = io::stdout().flush();
    if done == total {
        println!();
    }
}

const MEDIA_EXTENSIONS: &[&str] = &[
    // Images
    "jpg", "jpeg", "png", "webp", "heic", "heif", "bmp", "tiff", "gif", "avif", "jxl", "jfif",
    // Videos
    "mp4", "mov", "mkv", "avi", "webm", "3gp", "m4v", "mpg", "mpeg", "mts", "m2ts", "ts", "flv",
    "f4v", "wmv", "asf", "rm", "rmvb", "vob", "ogv", "mxf", "dv", "divx", "xvid",
];

// Map media stems and case-insensitive extensions to actual filenames.
// Multiple matches are retained so ambiguous names can be rejected.
type MediaIndex = HashMap<(String, String), Vec<PathBuf>>;

fn media_key(name: &str) -> Option<(String, String)> {
    let (stem, ext) = name.rsplit_once('.')?;
    Some((stem.to_string(), ext.to_ascii_lowercase()))
}

// Recognize the Takeout sidecar suffix, including truncated variants such as
// ".suppl" and ".supple", without accepting arbitrary filename prefixes.
fn sidecar_candidates(name: &str, index: &Regex, media: &MediaIndex) -> Option<Vec<PathBuf>> {
    let Some((mut base, json_ext)) = name.rsplit_once('.') else {
        return None;
    };
    if !json_ext.eq_ignore_ascii_case("json") {
        return None;
    }

    // Google Takeout can put the duplicate number after the media extension
    // or after the supplemental-metadata suffix.
    let mut number = None;
    if let Some(captures) = index.captures(base) {
        number = captures
            .get(1)
            .or_else(|| captures.get(2))
            .map(|m| m.as_str());
        base = &base[..captures.get(0).unwrap().start()];
    }
    if let Some((prefix, suffix)) = base.rsplit_once('.') {
        let suffix = suffix.to_ascii_lowercase();
        if suffix.len() >= 5 && "supplemental-metadata".starts_with(suffix.as_str()) {
            base = prefix;
        }
    }

    let (stem, ext) = media_key(base)?;
    if !MEDIA_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let stems = if let Some(n) = number {
        vec![
            format!("{}({})", stem, n),
            format!("{} ({})", stem, n),
            format!("{}_{}", stem, n),
        ]
    } else {
        vec![stem]
    };

    let mut candidates = Vec::new();
    for stem in stems {
        if let Some(paths) = media.get(&(stem, ext.clone())) {
            candidates.extend(paths.iter().cloned());
        }
    }
    Some(candidates)
}

// Never replace an existing sidecar, even if a destination appears between
// planning and writing. Copy first, then remove the source after success.
fn move_sidecar_without_overwrite(source: &Path, target: &Path) -> io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let result = io::copy(&mut input, &mut output).and_then(|_| output.flush());
    drop(output);
    drop(input);
    if let Err(error) = result {
        let _ = fs::remove_file(target);
        return Err(error);
    }
    fs::remove_file(source)
}

pub fn clean_json_filenames(base_path: &str, log_dir: &Path) {
    fs::create_dir_all(log_dir).expect("Failed to create log directory");
    let log_path = log_dir.join("rename_log.txt");
    let mut log_file = fs::File::create(&log_path).expect("Failed to create log file");
    let index = Regex::new(r"(?:\s*\(([0-9]+)\)|_([0-9]+))$").unwrap();

    // Index each directory once and plan every rename before touching files.
    // Sidecars in different folders must never be matched to one another.
    let mut folders: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for entry in WalkDir::new(base_path).into_iter().filter_map(Result::ok) {
        if entry.file_type().is_file() {
            if let Some(parent) = entry.path().parent() {
                folders
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push(entry.path().to_path_buf());
            }
        }
    }

    let mut renamed = 0;
    let mut skipped = 0;
    let mut unmatched = 0;
    let mut errors = 0;
    for files in folders.values() {
        let mut media = MediaIndex::new();
        for path in files {
            if let Some(key) = path.file_name().and_then(|n| n.to_str()).and_then(media_key) {
                if MEDIA_EXTENSIONS.contains(&key.1.as_str()) {
                    media.entry(key).or_default().push(path.clone());
                }
            }
        }

        let mut plan: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for source in files {
            let Some(name) = source.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(candidates) = sidecar_candidates(name, &index, &media) else {
                continue;
            };
            if candidates.is_empty() {
                unmatched += 1;
                let _ = writeln!(log_file, "⚠️ No matching media for {:?}", source);
            } else if candidates.len() > 1 {
                skipped += 1;
                let _ = writeln!(log_file, "⚠️ Ambiguous media match for {:?}: {:?}", source, candidates);
            } else if let Some(path) = candidates.first() {
                let target = path.with_file_name(format!(
                    "{}.json",
                    path.file_name().unwrap().to_string_lossy()
                ));
                if &target != source {
                    plan.entry(target).or_default().push(source.clone());
                }
            }
        }

        for (target, sources) in plan {
            if target.exists() || sources.len() != 1 {
                skipped += sources.len();
                let _ = writeln!(log_file, "⚠️ Kept {:?}; existing or ambiguous destination {:?}", sources, target);
                continue;
            }
            let source = &sources[0];
            match move_sidecar_without_overwrite(source, &target) {
                Ok(()) => {
                    renamed += 1;
                    let _ = writeln!(log_file, "✅ Renamed JSON {:?} to {:?}", source, target);
                }
                Err(error) => {
                    errors += 1;
                    let _ = writeln!(log_file, "❌ Failed to rename {:?} to {:?}: {}", source, target, error);
                }
            }
        }
    }

    let summary = format!(
        "JSON filename cleaning complete: {} renamed, {} skipped (conflicts), {} unmatched, {} errors. Log: {:?}",
        renamed, skipped, unmatched, errors, log_path
    );
    let _ = writeln!(log_file, "{}", summary);
    println!("{}", summary);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "metasort-sidecars-{}-{}",
                    std::process::id(),
                    NEXT_ID.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Could not create test directory: {}", error),
                }
            }
        }

        fn put(&self, name: &str, contents: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap()
        }

        fn exists(&self, name: &str) -> bool {
            self.0.join(name).exists()
        }

        fn clean(&self) {
            clean_json_filenames(self.0.to_str().unwrap(), &self.0.join("logs"));
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pairs_original_and_numbered_supplemental_sidecars() {
        let dir = TestDir::new();
        dir.put("IMG_1234.jpg", "original photo");
        dir.put("IMG_1234(1).jpg", "second photo");
        dir.put("IMG_1234.jpg.supplemental-metadata.json", r#"{"photoTakenTime":{"timestamp":"0"}}"#);
        dir.put("IMG_1234.jpg.supplemental-metadata(1).json", r#"{"photoTakenTime":{"timestamp":"86400"}}"#);

        dir.clean();
        assert!(!dir.exists("IMG_1234.jpg.supplemental-metadata(1).json"));
        let (metadata, _) = crate::metadata_extraction::extract_metadata(dir.0.to_str().unwrap(), false);
        assert_eq!(metadata.len(), 2);
        for item in metadata {
            let expected = if item.media_path.ends_with("IMG_1234.jpg") {
                "1970:01:01 00:00:00"
            } else {
                assert!(item.media_path.ends_with("IMG_1234(1).jpg"));
                "1970:01:02 00:00:00"
            };
            assert_eq!(item.exif_date.as_deref(), Some(expected));
        }
    }

    #[test]
    fn accepts_number_after_extension_and_truncated_suffixes() {
        let dir = TestDir::new();
        dir.put("IMG_0051.HEIC", "");
        dir.put("IMG_0051 (2).HEIC", "");
        dir.put("IMG_0051(3).HEIC", "");
        dir.put("IMG_0051_4.HEIC", "");
        dir.put("IMG_0051.HEIC.suppl.json", "original");
        dir.put("IMG_0051.HEIC_2.json", "second");
        dir.put("IMG_0051.HEIC.supple (3).json", "third");
        dir.put("IMG_0051.HEIC(4).json", "fourth");
        dir.clean();
        assert_eq!(dir.read("IMG_0051.HEIC.json"), "original");
        assert_eq!(dir.read("IMG_0051 (2).HEIC.json"), "second");
        assert_eq!(dir.read("IMG_0051(3).HEIC.json"), "third");
        assert_eq!(dir.read("IMG_0051_4.HEIC.json"), "fourth");
    }

    #[test]
    fn never_replaces_an_existing_canonical_sidecar() {
        let dir = TestDir::new();
        dir.put("photo.jpg", "");
        dir.put("photo.jpg.json", "existing");
        dir.put("photo.jpg.supplemental-metadata.json", "alternate");
        dir.clean();
        assert_eq!(dir.read("photo.jpg.json"), "existing");
        assert_eq!(dir.read("photo.jpg.supplemental-metadata.json"), "alternate");
    }

    #[test]
    fn does_not_choose_between_multiple_sidecars_for_one_destination() {
        let dir = TestDir::new();
        dir.put("photo.jpg", "");
        dir.put("photo.jpg.suppl.json", "first");
        dir.put("photo.jpg.supplemental-metadata.json", "second");
        dir.clean();
        assert!(!dir.exists("photo.jpg.json"));
        assert_eq!(dir.read("photo.jpg.suppl.json"), "first");
        assert_eq!(dir.read("photo.jpg.supplemental-metadata.json"), "second");
    }

    #[test]
    fn does_not_guess_between_duplicate_names_or_fall_back_to_original() {
        let dir = TestDir::new();
        dir.put("photo.jpg", "");
        dir.put("photo(1).jpg", "");
        dir.put("photo (1).jpg", "");
        dir.put("photo.jpg.supplemental-metadata(1).json", "ambiguous");
        dir.put("photo.jpg.supplemental-metadata(9).json", "no matching media");
        dir.clean();
        assert!(!dir.exists("photo.jpg.json"));
        assert!(!dir.exists("photo(1).jpg.json"));
        assert!(!dir.exists("photo (1).jpg.json"));
        assert_eq!(dir.read("photo.jpg.supplemental-metadata(1).json"), "ambiguous");
        assert_eq!(dir.read("photo.jpg.supplemental-metadata(9).json"), "no matching media");
        let log = dir.read("logs/rename_log.txt");
        assert!(log.contains("Ambiguous media match"));
        assert!(log.contains("No matching media"));
    }

    #[test]
    fn preserves_legacy_and_already_normalized_sidecars_and_unrelated_json() {
        let dir = TestDir::new();
        dir.put("photo.jpg", "");
        dir.put("photo.json", "legacy");
        dir.put("photo.jpg.json", "canonical");
        dir.put("photo.jpg.unrelated.json", "unrelated");
        dir.put("metadata.json", "album");
        dir.clean();
        dir.clean();
        assert_eq!(dir.read("photo.json"), "legacy");
        assert_eq!(dir.read("photo.jpg.json"), "canonical");
        assert_eq!(dir.read("photo.jpg.unrelated.json"), "unrelated");
        assert_eq!(dir.read("metadata.json"), "album");
    }

    #[test]
    fn matches_only_within_the_same_directory_and_supports_videos() {
        let dir = TestDir::new();
        dir.put("a/clip(1).MOV", "");
        dir.put("b/clip.MOV.supplemental-metadata(1).json", "unmatched");
        dir.put("a/clip.MOV.supplemental-metadata(1).json", "matched");
        dir.clean();
        assert_eq!(dir.read("a/clip(1).MOV.json"), "matched");
        assert_eq!(dir.read("b/clip.MOV.supplemental-metadata(1).json"), "unmatched");
    }

    #[test]
    fn normalizes_to_actual_extension_case_and_extracts_metadata() {
        let dir = TestDir::new();
        dir.put("IMG_1234(1).HEIC", "");
        dir.put("IMG_1234.heic.supplemental-metadata(1).json", r#"{"photoTakenTime":{"timestamp":"0"}}"#);
        dir.clean();
        assert!(dir.exists("IMG_1234(1).HEIC.json"));
        let (metadata, _) = crate::metadata_extraction::extract_metadata(dir.0.to_str().unwrap(), false);
        assert_eq!(metadata.len(), 1);
        assert_eq!(metadata[0].exif_date.as_deref(), Some("1970:01:01 00:00:00"));
    }

    #[test]
    fn keeps_numbers_already_before_extension_and_handles_dotted_names() {
        let dir = TestDir::new();
        dir.put("family.trip(1).jpeg", "");
        dir.put("family.trip(1).jpeg.supplemental-metadat.json", "correct");
        dir.clean();
        assert_eq!(dir.read("family.trip(1).jpeg.json"), "correct");
        assert!(!dir.exists("family.trip(1).jpeg.supplemental-metadat.json"));
    }

    #[test]
    fn exclusive_target_creation_keeps_both_files_on_collision() {
        let dir = TestDir::new();
        dir.put("source.json", "source");
        dir.put("target.json", "target");
        assert!(move_sidecar_without_overwrite(&dir.0.join("source.json"), &dir.0.join("target.json")).is_err());
        assert_eq!(dir.read("source.json"), "source");
        assert_eq!(dir.read("target.json"), "target");
    }
}
