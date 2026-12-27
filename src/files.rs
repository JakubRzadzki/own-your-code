//! Writing and deleting files. Every error is a sentence that names the file.
//!
//! We may be stopped at any moment. So a file first gets all its content under a temporary name,
//! and only then its real name: nobody ever sees half of it.

use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use crate::config::{program, short};

/// What the temporary name of a file ends with.
const UNFINISHED: &str = ".own-your-code-new";

/// The text of a file, or None if it does not exist.
pub fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        // A link to nowhere is "not found" as well, but there is something in our way.
        Err(e) if is_missing(&e) && !path.is_symlink() => Ok(None),
        Err(e) => Err(format!("Cannot read {}: {e}", short(path))),
    }
}

/// Writes a file. If there is one already, the new one gets its owner and its permissions.
pub fn write(path: &Path, content: &[u8]) -> Result<(), String> {
    let folder = path.parent().unwrap_or(path);
    fs::create_dir_all(folder)
        .map_err(|e| format!("Cannot create the folder {}: {e}", short(folder)))?;
    let new = temporary(path);
    let result = write_new(&new, content, path).and_then(|()| fs::rename(&new, path));
    if result.is_err() {
        fs::remove_file(&new).ok();
    }
    result.map_err(|e| format!("Cannot write {}: {e}", short(path)))
}

/// Writes a file that may be a link, for example into a folder with dotfiles. The link stays.
pub fn write_through_link(path: &Path, content: &[u8]) -> Result<(), String> {
    write(&fs::canonicalize(path).unwrap_or(path.to_path_buf()), content)
}

/// ~/.codex/hooks.json.own-your-code-new
fn temporary(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(UNFINISHED);
    path.with_file_name(name)
}

fn write_new(new: &Path, content: &[u8], old: &Path) -> io::Result<()> {
    fs::remove_file(new).ok(); // from a run that was interrupted
    let old = fs::metadata(old).ok();
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if old.is_some() {
        // The old file may be private, so this one is private until it has the same permissions.
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(new)?;
    file.write_all(content)?;
    file.sync_all()?;
    if let Some(old) = old {
        #[cfg(unix)]
        {
            // With sudo it would belong to root now, and the agent could not read it any more.
            use std::os::unix::fs::{MetadataExt, chown};
            chown(new, Some(old.uid()), Some(old.gid())).ok();
        }
        fs::set_permissions(new, old.permissions())?;
    }
    Ok(())
}

/// Is the program that runs right now the same as the one the hooks point to?
pub fn program_is_current() -> bool {
    let running = env::current_exe().and_then(fs::read);
    running.is_ok_and(|running| fs::read(program()).is_ok_and(|installed| installed == running))
}

/// Copies the program that runs right now to where the hooks point.
pub fn copy_program() -> Result<(), String> {
    let running = env::current_exe().and_then(fs::read);
    let running = running.map_err(|e| format!("Cannot read this program: {e}"))?;
    let path = program();
    // Windows does not overwrite a program that is running, so the old one has to go first.
    #[cfg(windows)]
    delete(&path)?;
    write(&path, &running)?;
    #[cfg(unix)]
    {
        let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(&path, executable)
            .map_err(|e| format!("Cannot make {} executable: {e}", short(&path)))?;
    }
    Ok(())
}

/// Deletes a file of ours. It is fine if it is gone already.
pub fn delete(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if !is_missing(&e) => {
            // Windows does not delete a program that is running, for example this one, but it
            // lets us move it away. The temporary folder is cleaned up by the system.
            let away = env::temp_dir().join(format!("own-your-code.old.{}.exe", process::id()));
            if cfg!(windows) && fs::rename(path, away).is_ok() {
                return Ok(());
            }
            Err(format!("Cannot delete {}: {e}", short(path)))
        }
        _ => Ok(()),
    }
}

/// Deletes a folder of ours with everything in it. Of a link only the link goes, not what it
/// points to.
pub fn delete_folder(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(e) if !is_missing(&e) => Err(format!("Cannot delete {}: {e}", short(path))),
        _ => Ok(()),
    }
}

/// All files in a folder and in the folders inside it.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(files_in(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// Is this a file that we could not finish writing?
pub fn is_unfinished(path: &Path) -> bool {
    path.to_string_lossy().ends_with(UNFINISHED)
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}
