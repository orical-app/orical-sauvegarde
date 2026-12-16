//! Copie incrémentale parallèle.
//!
//! Les petits fichiers saturent mal un disque USB s'ils sont copiés un par un,
//! mais trop de gros fichiers en parallèle font chercher un disque mécanique.
//! Le pool est donc limité (1 à 8 fils) et au plus deux fichiers de 8 Mo ou
//! plus avancent en même temps.
//!
//! Chaque fichier est d'abord écrit sous `nom.orical-tmp`, puis renommé par-dessus
//! la destination avec `MOVEFILE_REPLACE_EXISTING`. Une copie interrompue ne
//! détruit pas la version déjà sauvegardée. `CopyFileExW` fournit la progression
//! et conserve les attributs ; la date de modification est ensuite réappliquée
//! pour que la comparaison suivante reste stable.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

use rayon::prelude::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    COPYFILE_FLAGS, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON,
    MOVEFILE_REPLACE_EXISTING, MoveFileExW, PROGRESS_CANCEL, PROGRESS_CONTINUE,
};
use crate::model::{CompareReport, CopyError, CopyErrorKind, CopyOutcome, ProgressSink};
use crate::util::{display_path, extended_path, hstring_path};

const LARGE_FILE: u64 = 8 * 1024 * 1024;

pub fn copy_plan(report: &CompareReport, threads: usize, progress: &ProgressSink) -> CopyOutcome {
    let threads = threads.clamp(1, 8);
    progress.total_bytes.store(report.total_bytes, Ordering::Relaxed);
    progress.files_total.store(report.total_files, Ordering::Relaxed);
    progress.copied_bytes.store(0, Ordering::Relaxed);
    progress.files_done.store(0, Ordering::Relaxed);
    progress.set_phase("Préparation");

    for (index, dir) in report.directories.iter().enumerate() {
        if progress.cancelled() {
            break;
        }
        if let Err(err) = fs::create_dir_all(extended_path(dir)) {
            progress.push_error(io_error(dir, err));
        }
        if index % 32 == 0 {
            progress.set_current(display_path(dir));
        }
    }

    if progress.cancelled() || progress.disk_full.load(Ordering::Relaxed) {
        return outcome(progress, true);
    }

    progress.set_phase("Copie");
    let slots = Arc::new(AtomicUsize::new(if threads == 1 { 1 } else { 2.min(threads) }));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|index| format!("orical-copy-{index}"))
        .build();

    let copy_all = || {
        report.plan.par_iter().for_each(|file| {
            if progress.cancelled() {
                return;
            }
            let held = if file.size >= LARGE_FILE {
                acquire(&slots, &progress.cancel)
            } else {
                false
            };
            if progress.cancelled() {
                if held {
                    release(&slots);
                }
                return;
            }
            progress.set_current(file.rel_display.clone());
            if let Err(err) = copy_one(file, progress) {
                progress.push_error(err);
            } else {
                progress.files_done.fetch_add(1, Ordering::Relaxed);
            }
            if held {
                release(&slots);
            }
        });
    };

    match pool {
        Ok(pool) => pool.install(copy_all),
        Err(_) => copy_all(),
    }

    progress.set_current(String::new());
    if progress.cancelled() {
        progress.set_phase(if progress.disk_full.load(Ordering::Relaxed) {
            "Disque plein"
        } else {
            "Annulée"
        });
    } else {
        progress.set_phase("Terminée");
    }
    outcome(progress, progress.cancelled())
}

fn outcome(progress: &ProgressSink, cancelled: bool) -> CopyOutcome {
    let errors = progress
        .errors
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone();
    CopyOutcome {
        copied_files: progress.files_done.load(Ordering::Relaxed),
        copied_bytes: progress.copied_bytes.load(Ordering::Relaxed),
        error_count: progress.error_count.load(Ordering::Relaxed),
        errors,
        cancelled,
        disk_full: progress.disk_full.load(Ordering::Relaxed),
    }
}

fn copy_one(
    file: &crate::model::PlannedFile,
    progress: &ProgressSink,
) -> Result<(), CopyError> {
    if let Some(parent) = file.dest.parent() {
        fs::create_dir_all(extended_path(parent)).map_err(|err| io_error(&file.source, err))?;
    }
    clear_readonly(&file.dest);
    let temporary = temp_path(&file.dest);
    let _ = fs::remove_file(extended_path(&temporary));

    let ctx = CopyCtx {
        bytes: progress.copied_bytes.clone(),
        cancel: progress.cancel.clone(),
        accounted: AtomicU64::new(0),
    };
    let source = hstring_path(&file.source);
    let staged = hstring_path(&temporary);
    let copied = unsafe {
        CopyFileExW(
            &source,
            &staged,
            Some(progress_callback),
            Some((&ctx as *const CopyCtx).cast()),
            None,
            COPYFILE_FLAGS(0),
        )
    };
    if let Err(err) = copied {
        let accounted = ctx.accounted.load(Ordering::Relaxed);
        progress.copied_bytes.fetch_sub(accounted, Ordering::Relaxed);
        let _ = fs::remove_file(extended_path(&temporary));
        return Err(windows_error(&file.source, err));
    }

    if let Some(mtime) = file.mtime {
        clear_readonly(&temporary);
        let _ = set_mtime(&extended_path(&temporary), mtime);
    }

    let staged_h = hstring_path(&temporary);
    let final_h = hstring_path(&file.dest);
    if let Err(err) = unsafe { MoveFileExW(&staged_h, &final_h, MOVEFILE_REPLACE_EXISTING) } {
        let _ = fs::remove_file(extended_path(&temporary));
        return Err(windows_error(&file.source, err));
    }

    let accounted = ctx.accounted.load(Ordering::Relaxed);
    if file.size > accounted {
        progress
            .copied_bytes
            .fetch_add(file.size - accounted, Ordering::Relaxed);
    }
    Ok(())
}

struct CopyCtx {
    bytes: Arc<AtomicU64>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    accounted: AtomicU64,
}

unsafe extern "system" fn progress_callback(
    _total_file_size: i64,
    total_bytes_transferred: i64,
    _stream_size: i64,
    _stream_bytes_transferred: i64,
    _stream_number: u32,
    _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _source: HANDLE,
    _dest: HANDLE,
    data: *const core::ffi::c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    unsafe {
        if data.is_null() {
            return PROGRESS_CONTINUE;
        }
        let ctx = &*data.cast::<CopyCtx>();
        if ctx.cancel.load(Ordering::Relaxed) {
            return PROGRESS_CANCEL;
        }
        let transferred = u64::try_from(total_bytes_transferred).unwrap_or(0);
        let previous = ctx.accounted.load(Ordering::Relaxed);
        if transferred > previous {
            ctx.accounted.store(transferred, Ordering::Relaxed);
            ctx.bytes.fetch_add(transferred - previous, Ordering::Relaxed);
        }
        PROGRESS_CONTINUE
    }
}

fn temp_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "fichier".into());
    dest.with_file_name(format!("{name}.orical-tmp"))
}

fn set_mtime(path: &Path, mtime: SystemTime) -> io::Result<()> {
    fs::set_times(path, fs::FileTimes::new().set_modified(mtime))
}

fn clear_readonly(path: &Path) {
    let path = extended_path(path);
    let Ok(meta) = fs::metadata(&path) else {
        return;
    };
    let mut permissions = meta.permissions();
    if permissions.readonly() {
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}

fn acquire(slots: &AtomicUsize, cancel: &std::sync::atomic::AtomicBool) -> bool {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let current = slots.load(Ordering::Relaxed);
        if current > 0
            && slots
                .compare_exchange(current, current - 1, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn release(slots: &AtomicUsize) {
    slots.fetch_add(1, Ordering::Release);
}

pub fn kind_from_win32(code: Option<u32>) -> CopyErrorKind {
    match code {
        Some(5) => CopyErrorKind::AccessDenied,
        Some(32) | Some(33) => CopyErrorKind::Locked,
        Some(39) | Some(112) => CopyErrorKind::DiskFull,
        Some(206) => CopyErrorKind::PathTooLong,
        Some(2) | Some(3) => CopyErrorKind::NotFound,
        _ => CopyErrorKind::Other,
    }
}

fn win32_code(hresult: i32) -> Option<u32> {
    let code = hresult as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        Some(code & 0xFFFF)
    } else {
        None
    }
}

fn windows_error(path: &Path, err: windows::core::Error) -> CopyError {
    let kind = kind_from_win32(win32_code(err.code().0));
    let message = if kind == CopyErrorKind::Other {
        let text = err.message();
        let text = text.trim();
        if text.is_empty() {
            kind.label().into()
        } else {
            text.to_string()
        }
    } else {
        kind.label().into()
    };
    CopyError {
        path: display_path(path),
        kind,
        message,
    }
}

fn io_error(path: &Path, err: io::Error) -> CopyError {
    let kind = kind_from_win32(err.raw_os_error().map(|code| code as u32));
    CopyError {
        path: display_path(path),
        kind,
        message: if kind == CopyErrorKind::Other {
            err.to_string()
        } else {
            kind.label().into()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::build_report;
    use crate::model::{CompareMode, FolderId, ProgressSink};
    use std::time::{Duration, SystemTime};

    #[test]
    fn maps_windows_codes() {
        assert_eq!(kind_from_win32(Some(32)), CopyErrorKind::Locked);
        assert_eq!(kind_from_win32(Some(5)), CopyErrorKind::AccessDenied);
        assert_eq!(kind_from_win32(Some(112)), CopyErrorKind::DiskFull);
        assert_eq!(kind_from_win32(Some(206)), CopyErrorKind::PathTooLong);
    }

    #[test]
    fn incremental_backup_copies_only_changes_and_never_deletes() {
        let dir = std::env::temp_dir().join(format!(
            "orical-sauvegarde-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let source = dir.join("source");
        let backup = dir.join("backup");
        fs::create_dir_all(source.join("sous")).unwrap();
        let file = source.join("sous").join("note.txt");
        fs::write(&file, b"alpha").unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        set_mtime(&file, old).unwrap();

        let folders = vec![(FolderId::Documents, source.clone())];
        let progress = ProgressSink::new();
        let report = build_report(&folders, &backup, CompareMode::SizeDate, &progress).unwrap();
        assert_eq!(report.total_files, 1);
        let outcome = copy_plan(&report, 2, &progress);
        assert_eq!(outcome.error_count, 0, "{:?}", outcome.errors);
        assert_eq!(outcome.copied_files, 1);
        let saved = backup.join("Documents").join("sous").join("note.txt");
        assert_eq!(fs::read(&saved).unwrap(), b"alpha");

        let progress = ProgressSink::new();
        let again = build_report(&folders, &backup, CompareMode::SizeDate, &progress).unwrap();
        assert_eq!(again.total_files, 0, "la deuxième passe doit être incrémentale");
        assert_eq!(again.unchanged, 1);

        fs::write(&file, b"beta!!").unwrap();
        set_mtime(&file, old + Duration::from_secs(86_400)).unwrap();
        let progress = ProgressSink::new();
        let changed = build_report(&folders, &backup, CompareMode::SizeDate, &progress).unwrap();
        assert_eq!(changed.categories[0].modified_count, 1);

        let same_size = source.join("sous").join("same.txt");
        fs::write(&same_size, b"aaaa").unwrap();
        set_mtime(&same_size, old).unwrap();
        let mirror = backup.join("Documents").join("sous").join("same.txt");
        fs::create_dir_all(mirror.parent().unwrap()).unwrap();
        fs::write(&mirror, b"bbbb").unwrap();
        set_mtime(&mirror, old).unwrap();
        let progress = ProgressSink::new();
        let by_date = build_report(&folders, &backup, CompareMode::SizeDate, &progress).unwrap();
        let date_new = by_date
            .plan
            .iter()
            .any(|item| item.rel_display.ends_with("same.txt"));
        assert!(!date_new, "même taille et même date : pas une modification");
        let progress = ProgressSink::new();
        let by_hash = build_report(&folders, &backup, CompareMode::Blake3, &progress).unwrap();
        assert!(
            by_hash
                .plan
                .iter()
                .any(|item| item.rel_display.ends_with("same.txt")),
            "BLAKE3 doit voir un contenu différent"
        );

        fs::remove_file(&file).unwrap();
        let progress = ProgressSink::new();
        let deleted = build_report(&folders, &backup, CompareMode::SizeDate, &progress).unwrap();
        assert!(deleted.deleted >= 1);
        assert!(saved.exists(), "la sauvegarde ne supprime pas les fichiers");

        let _ = fs::remove_dir_all(&dir);
    }
}
