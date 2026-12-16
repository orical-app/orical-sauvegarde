//! Parcours parallèle des dossiers.
//!
//! `jwalk` lit les répertoires sur plusieurs fils. On ne suit pas les liens ni
//! les jonctions : une jonction du Bureau vers un autre disque recopierait des
//! données hors du dossier, et un lien circulaire ne doit pas bloquer le scan.
//! Les fichiers cachés (desktop.ini, par exemple) sont inclus.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use jwalk::{Parallelism, WalkDir};

use crate::model::{IndexedFile, ProgressSink, ScanIssue};
use crate::util::{display_path, extended_path, path_within, rel_key};

pub struct TreeSnapshot {
    pub files: HashMap<String, IndexedFile>,
    pub dirs: Vec<PathBuf>,
    pub errors: Vec<ScanIssue>,
}

pub fn scan_tree(root: &Path, exclude: Option<&Path>, progress: &ProgressSink) -> TreeSnapshot {
    let mut snapshot = TreeSnapshot {
        files: HashMap::new(),
        dirs: Vec::new(),
        errors: Vec::new(),
    };
    if progress.cancelled() {
        return snapshot;
    }
    let extended = extended_path(root);
    if fs::metadata(&extended).is_err() {
        snapshot.errors.push(ScanIssue {
            path: display_path(root),
            message: "Dossier introuvable ou inaccessible".into(),
        });
        return snapshot;
    }

    let threads = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let exclude = exclude.map(extended_path);
    let walker_exclude = exclude.clone();
    let walker = WalkDir::new(&extended)
        .skip_hidden(false)
        .follow_links(false)
        .min_depth(1)
        .parallelism(Parallelism::RayonNewPool(threads))
        .process_read_dir(move |_depth, _parent, _state, children| {
            for child in children.iter_mut().flatten() {
                // Jonction ou lien : on n'entre pas dedans.
                if child.file_type().is_symlink() {
                    child.read_children = None;
                }
                if let Some(exclude) = &walker_exclude {
                    if path_within(&child.path(), exclude) {
                        child.read_children = None;
                    }
                }
            }
        });

    for entry in walker {
        if progress.cancelled() {
            break;
        }
        match entry {
            Ok(entry) => {
                let path = entry.path();
                if entry.file_type().is_symlink() {
                    continue;
                }
                if exclude.as_ref().is_some_and(|excluded| path_within(&path, excluded)) {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(&extended) else {
                    continue;
                };
                let rel = rel.to_path_buf();
                if rel.as_os_str().is_empty() {
                    continue;
                }
                if is_interrupted_temp(&rel) {
                    let _ = fs::remove_file(extended_path(&path));
                    continue;
                }
                if entry.file_type().is_dir() {
                    snapshot.dirs.push(rel);
                    continue;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                match entry.metadata() {
                    Ok(meta) => {
                        let seen = progress.files_seen.fetch_add(1, Ordering::Relaxed) + 1;
                        if seen % 64 == 0 {
                            progress.set_current(display_path(&path));
                        }
                        snapshot.files.insert(
                            rel_key(&rel),
                            IndexedFile {
                                rel,
                                size: meta.len(),
                                mtime: meta.modified().ok(),
                                hash: None,
                            },
                        );
                    }
                    Err(err) => snapshot.errors.push(ScanIssue {
                        path: display_path(&path),
                        message: err.to_string(),
                    }),
                }
            }
            Err(err) => snapshot.errors.push(ScanIssue {
                path: display_path(root),
                message: err.to_string(),
            }),
        }
    }
    snapshot
}

pub fn hash_file(path: &Path, cancel: &std::sync::atomic::AtomicBool) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    let mut file = fs::File::open(extended_path(path))?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "annulé",
            ));
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(*hasher.finalize().as_bytes())
}

fn is_interrupted_temp(rel: &Path) -> bool {
    rel.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".orical-tmp"))
}
