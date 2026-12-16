//! Comparaison source / sauvegarde.
//!
//! Mode par défaut : taille + date de modification, avec une tolérance de
//! 2 secondes. FAT32 et parfois exFAT arrondissent l'horodatage à 2 secondes ;
//! sans cette marge, chaque sauvegarde recopierait l'intégralité du disque.
//!
//! Mode BLAKE3 : si les tailles diffèrent, le fichier est modifié sans calcul.
//! Si les tailles sont égales, le contenu tranche. On n'empreinte pas les
//! fichiers déjà différents par la taille.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use rayon::prelude::*;

use crate::model::{
    CategoryReport, CompareMode, CompareReport, DiffKind, FolderId, IndexedFile, PlannedFile,
    ProgressSink,
};
use crate::scan::{self, TreeSnapshot};
use crate::util::{display_path, mtime_secs, path_within, paths_equal};

const MTIME_TOLERANCE_SECS: i64 = 2;
const SAMPLE_LIMIT: usize = 40;

pub fn build_report(
    folders: &[(FolderId, PathBuf)],
    backup_root: &Path,
    mode: CompareMode,
    progress: &ProgressSink,
) -> Result<CompareReport, String> {
    progress.set_phase("Analyse des dossiers");
    let mut categories = Vec::new();
    let mut plan = Vec::new();
    let mut directories = Vec::new();
    let mut errors = Vec::new();
    let mut error_count = 0u64;

    for (folder, source) in folders {
        if progress.cancelled() {
            return Err("Opération annulée.".into());
        }
        progress.set_current(format!("{} · {}", folder.label(), display_path(source)));
        let dest_root = backup_root.join(folder.backup_dirname());

        if paths_equal(source, backup_root) || path_within(source, backup_root) {
            categories.push(empty_category(
                *folder,
                false,
                "Ce dossier est déjà dans la sauvegarde. Il est ignoré.",
            ));
            continue;
        }

        let exclude = path_within(backup_root, source).then_some(backup_root);
        let mut source_tree = scan::scan_tree(source, exclude, progress);
        let mut dest_tree = if dest_root.exists() {
            scan::scan_tree(&dest_root, None, progress)
        } else {
            TreeSnapshot {
                files: Default::default(),
                dirs: Vec::new(),
                errors: Vec::new(),
            }
        };
        if progress.cancelled() {
            return Err("Opération annulée.".into());
        }

        if mode == CompareMode::Blake3 {
            progress.set_phase("Vérification des empreintes");
            hash_matches(&mut source_tree, &mut dest_tree, source, &dest_root, progress);
            if progress.cancelled() {
                return Err("Opération annulée.".into());
            }
            progress.set_phase("Analyse des dossiers");
        }

        let mut category = empty_category(*folder, true, String::new());
        if exclude.is_some() {
            category.note = "Le dossier de sauvegarde se trouve dans cette source. Il est exclu de la copie.".into();
        }
        directories.push(dest_root.clone());
        for rel in &source_tree.dirs {
            directories.push(dest_root.join(rel));
        }

        let mut keys: Vec<String> = source_tree.files.keys().cloned().collect();
        for key in dest_tree.files.keys() {
            if !source_tree.files.contains_key(key) {
                keys.push(key.clone());
            }
        }
        keys.sort();

        for key in keys {
            let src = source_tree.files.get(&key);
            let dst = dest_tree.files.get(&key);
            match classify(src, dst, mode) {
                DiffKind::New => {
                    if let Some(file) = src {
                        category.new_count += 1;
                        category.new_bytes += file.size;
                        push_sample(&mut category.samples_new, folder, &file.rel);
                        plan.push(planned(source, &dest_root, file));
                    }
                }
                DiffKind::Modified => {
                    if let Some(file) = src {
                        category.modified_count += 1;
                        category.modified_bytes += file.size;
                        push_sample(&mut category.samples_modified, folder, &file.rel);
                        plan.push(planned(source, &dest_root, file));
                    }
                }
                DiffKind::Unchanged => category.unchanged += 1,
                DiffKind::Deleted => {
                    category.deleted_count += 1;
                    if let Some(file) = dst {
                        push_sample(&mut category.samples_deleted, folder, &file.rel);
                    }
                }
            }
        }

        for issue in source_tree.errors.drain(..).chain(dest_tree.errors.drain(..)) {
            error_count += 1;
            category.scan_errors += 1;
            if errors.len() < 80 {
                errors.push(issue);
            }
        }
        categories.push(category);
    }

    let total_files = plan.len() as u64;
    let total_bytes = plan.iter().map(|file| file.size).sum();
    let unchanged = categories.iter().map(|category| category.unchanged).sum();
    let deleted = categories.iter().map(|category| category.deleted_count).sum();
    Ok(CompareReport {
        categories,
        plan,
        directories,
        total_bytes,
        total_files,
        unchanged,
        deleted,
        errors,
        error_count,
        mode,
        backup_root: backup_root.to_path_buf(),
        folders: folders.iter().map(|(id, _)| *id).collect(),
    })
}

fn hash_matches(
    source: &mut TreeSnapshot,
    dest: &mut TreeSnapshot,
    source_root: &Path,
    dest_root: &Path,
    progress: &ProgressSink,
) {
    let keys: Vec<String> = source
        .files
        .keys()
        .filter(|key| match (source.files.get(*key), dest.files.get(*key)) {
            (Some(src), Some(dst)) => src.size == dst.size,
            _ => false,
        })
        .cloned()
        .collect();
    if keys.is_empty() {
        return;
    }

    let cancel = progress.cancel.clone();
    let jobs: Vec<(String, PathBuf, PathBuf)> = keys
        .iter()
        .filter_map(|key| {
            let src = source.files.get(key)?.rel.clone();
            let dst = dest.files.get(key)?.rel.clone();
            Some((key.clone(), source_root.join(src), dest_root.join(dst)))
        })
        .collect();
    let pairs: Vec<(String, Option<[u8; 32]>, Option<[u8; 32]>)> = jobs
        .par_iter()
        .map(|(key, src, dst)| {
            if cancel.load(Ordering::Relaxed) {
                return (key.clone(), None, None);
            }
            (
                key.clone(),
                scan::hash_file(src, &cancel).ok(),
                scan::hash_file(dst, &cancel).ok(),
            )
        })
        .collect();

    for (key, src_hash, dst_hash) in pairs {
        if let Some(file) = source.files.get_mut(&key) {
            file.hash = src_hash;
        }
        if let Some(file) = dest.files.get_mut(&key) {
            file.hash = dst_hash;
        }
    }
}

pub fn classify(
    source: Option<&IndexedFile>,
    dest: Option<&IndexedFile>,
    mode: CompareMode,
) -> DiffKind {
    match (source, dest) {
        (Some(_), None) => DiffKind::New,
        (None, Some(_)) => DiffKind::Deleted,
        (Some(source), Some(dest)) => {
            if contents_differ(source, dest, mode) {
                DiffKind::Modified
            } else {
                DiffKind::Unchanged
            }
        }
        (None, None) => DiffKind::Unchanged,
    }
}

fn contents_differ(source: &IndexedFile, dest: &IndexedFile, mode: CompareMode) -> bool {
    if source.size != dest.size {
        return true;
    }
    match mode {
        CompareMode::SizeDate => !same_mtime(source.mtime, dest.mtime),
        CompareMode::Blake3 => match (source.hash, dest.hash) {
            (Some(left), Some(right)) => left != right,
            // Empreinte illisible : on recopie plutôt que d'ignorer un fichier douteux.
            _ => true,
        },
    }
}

pub fn same_mtime(left: Option<SystemTime>, right: Option<SystemTime>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => (mtime_secs(left) - mtime_secs(right)).abs() <= MTIME_TOLERANCE_SECS,
        _ => false,
    }
}

fn planned(source_root: &Path, dest_root: &Path, file: &IndexedFile) -> PlannedFile {
    PlannedFile {
        source: source_root.join(&file.rel),
        dest: dest_root.join(&file.rel),
        rel_display: file.rel.display().to_string(),
        size: file.size,
        mtime: file.mtime,
    }
}

fn push_sample(samples: &mut Vec<String>, folder: &FolderId, rel: &Path) {
    if samples.len() < SAMPLE_LIMIT {
        samples.push(format!("{}\\{}", folder.backup_dirname(), rel.display()));
    }
}

fn empty_category(folder: FolderId, available: bool, note: impl Into<String>) -> CategoryReport {
    CategoryReport {
        folder,
        available,
        note: note.into(),
        new_count: 0,
        new_bytes: 0,
        modified_count: 0,
        modified_bytes: 0,
        unchanged: 0,
        deleted_count: 0,
        samples_new: Vec::new(),
        samples_modified: Vec::new(),
        samples_deleted: Vec::new(),
        scan_errors: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(size: u64, secs: u64, hash: Option<[u8; 32]>) -> IndexedFile {
        IndexedFile {
            rel: PathBuf::from("a.txt"),
            size,
            mtime: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
            hash,
        }
    }

    #[test]
    fn size_and_date_tolerates_two_seconds() {
        let source = file(10, 1_700_000_000, None);
        let close = file(10, 1_700_000_002, None);
        let far = file(10, 1_700_000_005, None);
        let resized = file(11, 1_700_000_000, None);
        assert_eq!(
            classify(Some(&source), Some(&close), CompareMode::SizeDate),
            DiffKind::Unchanged
        );
        assert_eq!(
            classify(Some(&source), Some(&far), CompareMode::SizeDate),
            DiffKind::Modified
        );
        assert_eq!(
            classify(Some(&source), Some(&resized), CompareMode::SizeDate),
            DiffKind::Modified
        );
        assert_eq!(
            classify(Some(&source), None, CompareMode::SizeDate),
            DiffKind::New
        );
        assert_eq!(
            classify(None, Some(&source), CompareMode::SizeDate),
            DiffKind::Deleted
        );
    }

    #[test]
    fn blake3_ignores_timestamp_when_content_matches() {
        let mut left = file(4, 10, Some([1; 32]));
        let mut right = file(4, 99, Some([1; 32]));
        assert_eq!(
            classify(Some(&left), Some(&right), CompareMode::Blake3),
            DiffKind::Unchanged
        );
        right.hash = Some([2; 32]);
        left.mtime = right.mtime;
        assert_eq!(
            classify(Some(&left), Some(&right), CompareMode::Blake3),
            DiffKind::Modified
        );
    }
}
