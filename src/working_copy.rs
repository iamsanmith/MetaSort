// Copy Takeout files without treating AppleDouble metadata as media.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

// RFC 1740, Appendix B: AppleDouble header magic (big-endian).
const APPLEDOUBLE_MAGIC: [u8; 4] = [0x00, 0x05, 0x16, 0x07];

/// Check both the macOS sidecar name and its binary signature. A real photo
/// named ._photo.jpg is not an AppleDouble file merely because of its name.
pub fn is_appledouble(path: &Path) -> io::Result<bool> {
    if !path.file_name().map_or(false, |name| name.to_string_lossy().starts_with("._")) {
        return Ok(false);
    }
    let mut magic = [0; 4];
    match File::open(path)?.read_exact(&mut magic) {
        Ok(()) => Ok(magic == APPLEDOUBLE_MAGIC),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// macOS can also create fresh AppleDouble sidecars in the working directory
/// when files are copied or their metadata is edited. Ignore these at each scan.
pub fn is_processing_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    match is_appledouble(path) {
        Ok(is_sidecar) => !is_sidecar,
        Err(error) => {
            eprintln!("Cannot inspect possible AppleDouble file {}: {}", path.display(), error);
            false
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CopyStats {
    pub copied: usize,
    pub skipped_appledouble: usize,
}

fn at_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {}", path.display(), error))
}

// Resolve the nearest existing ancestor, so a not-yet-created destination
// inside the input is rejected before creating any directories there.
fn resolve_destination(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let name = path.file_name().ok_or_else(|| at_path(path, error))?;
            let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            Ok(resolve_destination(parent)?.join(name))
        }
        Err(error) => Err(at_path(path, error)),
    }
}

// Reserve a new destination; do not overwrite any pre-existing file, even on
// a case-insensitive filesystem. Retain the standard fs::copy behavior for
// copying file data and permissions. A failed copy is left for inspection.
fn copy_new_file(source: &Path, target: &Path) -> io::Result<()> {
    let reserved = OpenOptions::new().write(true).create_new(true).open(target)
        .map_err(|error| at_path(target, error))?;
    drop(reserved);
    fs::copy(source, target).map_err(|error| {
        io::Error::new(error.kind(), format!("{} -> {}: {}", source.display(), target.display(), error))
    })?;
    Ok(())
}

/// Create a fresh working tree, preserving ordinary files and directory layout.
/// Never delete or modify the input. Stop on any real copy failure rather than
/// silently continuing with an incomplete library.
pub fn copy_input_to_working_dir(input: &Path, destination: &Path) -> io::Result<CopyStats> {
    let input = input.canonicalize().map_err(|error| at_path(input, error))?;
    if !input.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Input must be a directory"));
    }
    let destination = resolve_destination(destination)?;
    if destination.starts_with(&input) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "The working directory must be outside the input folder"));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| at_path(parent, error))?;
    }
    // Do not reuse, erase or modify a working directory from an earlier run.
    fs::create_dir(&destination).map_err(|error| at_path(&destination, error))?;

    let mut stats = CopyStats::default();
    for entry in WalkDir::new(&input).min_depth(1) {
        let entry = entry.map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let source = entry.path();
        let relative = source.strip_prefix(&input).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let target = destination.join(relative);
        if entry.file_type().is_dir() {
            fs::create_dir(&target).map_err(|error| at_path(&target, error))?;
        } else if entry.file_type().is_file() {
            if is_appledouble(source).map_err(|error| at_path(source, error))? {
                stats.skipped_appledouble += 1;
                continue;
            }
            copy_new_file(source, &target)?;
            stats.copied += 1;
        } else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                format!("Cannot copy unsupported file type: {}", source.display())));
        }
    }
    Ok(stats)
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
                let path = std::env::temp_dir().join(format!("metasort-copy-{}-{}", std::process::id(), NEXT_ID.fetch_add(1, Ordering::Relaxed)));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Could not create test directory: {}", error),
                }
            }
        }
        fn put(&self, name: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn skips_appledouble_but_preserves_original_media_json_and_layout() {
        let dir = TestDir::new();
        let photo = dir.put("in/Photos from 2000/DSC00101.JPG", b"photo bytes");
        let sidecar = dir.put("in/Photos from 2000/._DSC00101.JPG", &APPLEDOUBLE_MAGIC);
        let json = dir.put("in/Photos from 2000/DSC00101.JPG.json", b"{} ");
        dir.put("in/Photos from 2000/._DSC00101.JPG.json", &APPLEDOUBLE_MAGIC);
        fs::create_dir_all(dir.0.join("in/Empty album")).unwrap();
        let dest = dir.0.join("out/MetaSort_temp");
        let stats = copy_input_to_working_dir(&dir.0.join("in"), &dest).unwrap();
        assert_eq!(stats, CopyStats { copied: 2, skipped_appledouble: 2 });
        assert_eq!(fs::read(dest.join("Photos from 2000/DSC00101.JPG")).unwrap(), fs::read(&photo).unwrap());
        assert_eq!(fs::read(dest.join("Photos from 2000/DSC00101.JPG.json")).unwrap(), fs::read(&json).unwrap());
        assert!(!dest.join("Photos from 2000/._DSC00101.JPG").exists());
        assert!(!dest.join("Photos from 2000/._DSC00101.JPG.json").exists());
        assert!(dest.join("Empty album").is_dir());
        assert_eq!(fs::read(sidecar).unwrap(), APPLEDOUBLE_MAGIC.to_vec());
        assert!(dir.0.join("in/Photos from 2000/._DSC00101.JPG.json").exists());
    }

    #[test]
    fn does_not_skip_real_files_with_dot_underscore_names() {
        let dir = TestDir::new();
        let real = dir.put("in/._real.jpg", b"\xff\xd8\xff\xe0real JPEG data");
        let short = dir.put("in/._short.jpg", b"x");
        let other = dir.put("in/magic.bin", &APPLEDOUBLE_MAGIC);
        assert!(!is_appledouble(&real).unwrap());
        assert!(!is_appledouble(&short).unwrap());
        assert!(!is_appledouble(&other).unwrap());
        let dest = dir.0.join("work");
        assert_eq!(copy_input_to_working_dir(&dir.0.join("in"), &dest).unwrap().copied, 3);
        assert_eq!(fs::read(dest.join("._real.jpg")).unwrap(), fs::read(real).unwrap());
        assert_eq!(fs::read(dest.join("._short.jpg")).unwrap().as_slice(), b"x");
    }

    #[test]
    fn ignores_appledouble_generated_after_the_working_copy() {
        let dir = TestDir::new();
        let real = dir.put("work/photo.jpg", b"photo");
        let sidecar = dir.put("work/._photo.jpg", &APPLEDOUBLE_MAGIC);
        assert!(is_processing_file(&real));
        assert!(!is_processing_file(&sidecar));
        assert!(!is_processing_file(&dir.0.join("work")));
    }

    #[test]
    fn does_not_overwrite_existing_working_directory() {
        let dir = TestDir::new();
        dir.put("in/photo.jpg", b"new");
        let existing = dir.put("out/MetaSort_temp/photo.jpg", b"existing");
        let error = copy_input_to_working_dir(&dir.0.join("in"), &dir.0.join("out/MetaSort_temp")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(existing).unwrap().as_slice(), b"existing");
    }

    #[test]
    fn never_replaces_an_existing_destination_file() {
        let dir = TestDir::new();
        let source = dir.put("source.jpg", b"source");
        let target = dir.put("target.jpg", b"target");
        assert_eq!(copy_new_file(&source, &target).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(source).unwrap().as_slice(), b"source");
        assert_eq!(fs::read(target).unwrap().as_slice(), b"target");
    }

    #[test]
    fn rejects_working_directory_inside_input_before_creation() {
        let dir = TestDir::new();
        dir.put("in/photo.jpg", b"photo");
        let nested = dir.0.join("in/new-output/MetaSort_temp");
        assert_eq!(copy_input_to_working_dir(&dir.0.join("in"), &nested).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!dir.0.join("in/new-output").exists());
    }

    #[test]
    fn reports_missing_input_without_creating_output() {
        let dir = TestDir::new();
        let dest = dir.0.join("out/MetaSort_temp");
        assert_eq!(copy_input_to_working_dir(&dir.0.join("missing"), &dest).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(!dest.exists());
    }

    #[test]
    #[cfg(unix)]
    fn rejects_input_symlinks_without_reading_their_targets() {
        let dir = TestDir::new();
        let outside = dir.put("outside.jpg", b"outside");
        fs::create_dir(dir.0.join("in")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.0.join("in/link.jpg")).unwrap();
        let dest = dir.0.join("out/MetaSort_temp");
        assert_eq!(copy_input_to_working_dir(&dir.0.join("in"), &dest).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!dest.join("link.jpg").exists());
        assert_eq!(fs::read(outside).unwrap().as_slice(), b"outside");
    }
}
