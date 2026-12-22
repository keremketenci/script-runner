//! Portable Windows build: with `portable.txt` next to the exe (the release zip has it), all app
//! data is stored in a `data` folder there. On Linux the AppImage is the portable build.

use std::path::{Path, PathBuf};

const MARKER: &str = "portable.txt";

/// Data folder of the portable build, `None` for every other copy.
pub fn data_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    data_dir_in(std::env::current_exe().ok()?.parent()?)
}

fn data_dir_in(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir.join(MARKER).is_file().then(|| exe_dir.join("data"))
}

#[cfg(test)]
mod tests {
    use super::{MARKER, data_dir_in};

    #[test]
    fn only_portable_with_the_marker() {
        let dir = std::env::temp_dir().join(format!("portable-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(data_dir_in(&dir), None);
        std::fs::write(dir.join(MARKER), "").unwrap();
        assert_eq!(data_dir_in(&dir), Some(dir.join("data")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
