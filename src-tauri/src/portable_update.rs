//! Updates the portable Windows build in place. The updater plugin would run setup.exe, which
//! installs a second copy. Here it only downloads the portable zip and checks its signature, like
//! for installed copies; then the exe is swapped. Everything else next to it stays as it is.

use crate::portable;
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;
use tauri::{Manager, Resource, ResourceId, Webview, ipc::Channel};
use tauri_plugin_updater::{Update, UpdaterExt};
use zip::{ZipArchive, result::ZipError};

/// The new exe while it is written, and the old one until the next start. Named after the app
/// and not after the exe, which the user may rename.
const NEW: &str = concat!(env!("CARGO_PKG_NAME"), "-update.new");
const OLD: &str = concat!(env!("CARGO_PKG_NAME"), "-update.old");

/// The new exe, taken from a zip whose signature was checked.
struct NewExe(Vec<u8>);
impl Resource for NewExe {}

/// Entry of the portable zip in `latest.json`, added by the release workflow.
fn target() -> String {
    format!("windows-{}-portable", std::env::consts::ARCH)
}

/// Why this copy cannot replace itself with the update found by the window (`rid`), as a text key
/// below `appUpdate`. `None` when it can. Changes nothing on disk.
#[tauri::command]
pub fn portable_update_problem(
    webview: Webview,
    rid: ResourceId,
) -> Result<Option<&'static str>, String> {
    let update = webview
        .resources_table()
        .get::<Update>(rid)
        .map_err(|e| e.to_string())?;
    if update.raw_json["platforms"].get(target()).is_none() {
        return Ok(Some("noPortableFile"));
    }
    let exe = tauri::process::current_binary(&webview.env()).map_err(|e| e.to_string())?;
    Ok((!can_replace(&exe)).then_some("folderNotWritable"))
}

/// Downloads the portable zip of the update found by the window (`rid`) and checks its signature.
/// `on_event` gets the same events as the updater's own download. Changes nothing on disk.
#[tauri::command]
pub async fn download_portable_update(
    webview: Webview,
    rid: ResourceId,
    on_event: Channel<Value>,
) -> Result<ResourceId, String> {
    let found = webview
        .resources_table()
        .get::<Update>(rid)
        .map_err(|e| e.to_string())?;
    // The same release, but its portable entry. This refuses a version that is not newer, and a
    // file that was signed for another version than the announced one
    let update = webview
        .updater_builder()
        .target(target())
        .build()
        .and_then(|updater| updater.restore_update(found.raw_json.clone()))
        .map_err(|e| e.to_string())?
        .ok_or("The release is not newer than this version.")?;

    let mut started = false;
    let zip = update
        .download(
            |chunk_length, content_length| {
                if !started {
                    started = true;
                    let data = json!({ "contentLength": content_length });
                    let _ = on_event.send(json!({ "event": "Started", "data": data }));
                }
                let data = json!({ "chunkLength": chunk_length });
                let _ = on_event.send(json!({ "event": "Progress", "data": data }));
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    let exe = exe_from_zip(&zip).map_err(|e| e.to_string())?;
    Ok(webview.resources_table().add(NewExe(exe)))
}

/// Replaces the running exe with the downloaded one (`rid`), starts it and closes this version.
#[tauri::command]
pub async fn install_portable_update(webview: Webview, rid: ResourceId) -> Result<(), String> {
    let new = webview
        .resources_table()
        .take::<NewExe>(rid)
        .map_err(|e| e.to_string())?;
    let exe = tauri::process::current_binary(&webview.env()).map_err(|e| e.to_string())?;
    replace(&exe, &new.0, |exe| {
        let arguments = std::env::args_os().skip(1);
        Command::new(exe).args(arguments).spawn().map(|_| ())
    })
    .map_err(|e| e.to_string())?;
    webview.app_handle().exit(0);
    Ok(())
}

/// Deletes what an update left behind. Called at every start, does nothing in other copies.
pub fn clean_up() {
    if portable::data_dir().is_some()
        && let Ok(exe) = std::env::current_exe()
    {
        thread::spawn(move || remove_leftovers(&exe));
    }
}

/// Asks Windows for the rights to add files next to the exe and to rename it, without using them.
fn can_replace(exe: &Path) -> bool {
    const FILE_ADD_FILE: u32 = 0x2;
    const DELETE: u32 = 0x1_0000; // also the right to rename
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x200_0000; // needed to open a folder
    let allowed = |path: &Path, access, flags| {
        let mut options = OpenOptions::new();
        options.access_mode(access).custom_flags(flags);
        options.open(path).is_ok()
    };
    exe.parent()
        .is_some_and(|folder| allowed(folder, FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS))
        && allowed(exe, DELETE, 0)
}

fn exe_from_zip(zip: &[u8]) -> Result<Vec<u8>, ZipError> {
    let mut zip = ZipArchive::new(Cursor::new(zip))?;
    let name = zip
        .file_names()
        .flatten()
        .find(|name| name.ends_with(".exe"))
        .ok_or(ZipError::FileNotFound)?
        .into_owned();
    let mut exe = Vec::new();
    zip.by_name(&name)?.read_to_end(&mut exe)?;
    Ok(exe)
}

/// Puts `content` in the place of `exe` and calls `start` with it. Windows does not allow to
/// overwrite a running exe, but to rename it. If a step fails, the old exe gets its name back.
fn replace(
    exe: &Path,
    content: &[u8],
    start: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let new = exe.with_file_name(NEW);
    let old = exe.with_file_name(OLD);
    let result = File::create(&new)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| retry(|| fs::rename(exe, &old)))
        .and_then(|()| {
            retry(|| fs::rename(&new, exe))
                .and_then(|()| start(exe))
                .map_err(|error| match retry(|| fs::rename(&old, exe)) {
                    Ok(()) => error,
                    Err(_) => io::Error::other(format!(
                        "{error} The old program is still there as {}",
                        old.display()
                    )),
                })
        });
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

fn remove_leftovers(exe: &Path) {
    for name in [NEW, OLD] {
        let file = exe.with_file_name(name);
        // The old version may still be closing; if it takes longer, the next start deletes it
        let _ = retry(|| match fs::remove_file(&file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        });
    }
}

/// Virus scanners and a program that is closing can lock an exe for a moment.
fn retry(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if step().is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    step()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zip::{ZipWriter, write::SimpleFileOptions};

    /// Folder of a portable copy whose exe the user renamed. Deleted at the end of the test.
    struct Copy(PathBuf);

    impl Copy {
        fn new(test: &str) -> Self {
            let name = format!("portable-update-{test}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(dir.join("data")).unwrap();
            fs::write(dir.join("My tool.exe"), "old").unwrap();
            fs::write(dir.join("portable.txt"), "marker").unwrap();
            fs::write(dir.join("data/settings.json"), "settings").unwrap();
            Self(dir)
        }

        fn exe(&self) -> PathBuf {
            self.0.join("My tool.exe")
        }

        /// Name and content of every file next to the exe.
        fn files(&self) -> Vec<(String, String)> {
            let mut files: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.is_file())
                .map(|path| {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    (name, fs::read_to_string(path).unwrap())
                })
                .collect();
            files.sort();
            files
        }

        fn assert_files(&self, expected: &[(&str, &str)]) {
            let own = |(name, content): &(&str, &str)| (name.to_string(), content.to_string());
            let mut expected: Vec<_> = expected.iter().map(own).collect();
            expected.sort();
            assert_eq!(self.files(), expected);
            let settings = fs::read_to_string(self.0.join("data/settings.json")).unwrap();
            assert_eq!(settings, "settings");
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn replaces_the_exe_and_cleans_up_at_the_next_start() {
        let copy = Copy::new("replace");
        // Left over from an update that was cut off
        fs::write(copy.0.join(OLD), "older").unwrap();
        replace(&copy.exe(), b"new", |exe| {
            assert_eq!(fs::read_to_string(exe)?, "new");
            Ok(())
        })
        .unwrap();
        copy.assert_files(&[
            ("My tool.exe", "new"),
            ("portable.txt", "marker"),
            (OLD, "old"),
        ]);

        remove_leftovers(&copy.exe());
        copy.assert_files(&[("My tool.exe", "new"), ("portable.txt", "marker")]);
    }

    #[test]
    fn restores_the_old_exe_when_the_new_one_does_not_start() {
        let copy = Copy::new("start");
        let result = replace(&copy.exe(), b"new", |_| Err(io::Error::other("no start")));
        assert_eq!(result.unwrap_err().to_string(), "no start");
        copy.assert_files(&[("My tool.exe", "old"), ("portable.txt", "marker")]);
    }

    #[test]
    fn restores_the_old_exe_when_the_new_one_cannot_be_put_in_place() {
        let copy = Copy::new("place");
        // Nobody else may rename or delete the new file while this handle is open
        let new = copy.0.join(NEW);
        File::create(&new).unwrap();
        let locked = OpenOptions::new().read(true).share_mode(0x3).open(&new);
        let result = replace(&copy.exe(), b"new", |_| panic!("must not start"));
        drop(locked.unwrap());
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(copy.exe()).unwrap(), "old");

        remove_leftovers(&copy.exe());
        copy.assert_files(&[("My tool.exe", "old"), ("portable.txt", "marker")]);
    }

    #[test]
    fn keeps_the_exe_when_it_cannot_be_renamed() {
        let copy = Copy::new("locked");
        assert!(can_replace(&copy.exe()));
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0x3)
            .open(copy.exe())
            .unwrap();
        assert!(!can_replace(&copy.exe()));
        assert!(replace(&copy.exe(), b"new", |_| panic!("must not start")).is_err());
        drop(locked);
        copy.assert_files(&[("My tool.exe", "old"), ("portable.txt", "marker")]);
    }

    #[test]
    fn deletes_the_old_exe_once_it_is_no_longer_locked() {
        let copy = Copy::new("closing");
        fs::write(copy.0.join(OLD), "old").unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0x3)
            .open(copy.0.join(OLD))
            .unwrap();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(600));
            drop(locked);
        });
        remove_leftovers(&copy.exe());
        copy.assert_files(&[("My tool.exe", "old"), ("portable.txt", "marker")]);
    }

    #[test]
    fn takes_the_exe_out_of_the_zip() {
        let zip = |files: &[(&str, &str)]| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, content) in files {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        let release = zip(&[("portable.txt", "marker"), ("My app.exe", "new")]);
        assert_eq!(exe_from_zip(&release).unwrap(), b"new");
        assert!(exe_from_zip(&zip(&[("portable.txt", "marker")])).is_err());
        assert!(exe_from_zip(b"not a zip").is_err());
    }
}
