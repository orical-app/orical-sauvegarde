//! Fil d'analyse et de copie. L'interface ne bloque pas : elle lit des compteurs
//! atomiques et une file d'événements.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use crate::backup::copy_plan;
use crate::compare::build_report;
use crate::model::{CompareMode, CompareReport, CopyOutcome, FolderId, ProgressSink};
use crate::util::format_bytes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Compare,
    Backup,
}

pub enum JobEvent {
    Report(Arc<CompareReport>),
    Done(CopyOutcome),
    Failed(String),
}

pub struct RunningJob {
    pub kind: JobKind,
    pub progress: ProgressSink,
    pub started: Instant,
    rx: Receiver<JobEvent>,
}

impl RunningJob {
    pub fn try_event(&self) -> Result<Option<JobEvent>, ()> {
        match self.rx.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }
}

pub struct JobRequest {
    pub kind: JobKind,
    pub folders: Vec<(FolderId, PathBuf)>,
    pub backup_root: PathBuf,
    pub mode: CompareMode,
    pub threads: usize,
    pub free_bytes: Option<u64>,
    pub existing: Option<Arc<CompareReport>>,
}

pub fn spawn(request: JobRequest) -> RunningJob {
    let progress = ProgressSink::new();
    let (tx, rx) = mpsc::channel();
    let kind = request.kind;
    let shared = progress.clone();
    let _ = thread::Builder::new()
        .name("orical-job".into())
        .spawn(move || {
            let sent = catch_unwind(AssertUnwindSafe(|| run(request, &shared, &tx)));
            if sent.is_err() {
                let _ = tx.send(JobEvent::Failed(
                    "Erreur interne. Le détail est dans panic.log, à côté de l'application."
                        .into(),
                ));
            }
        });
    RunningJob {
        kind,
        progress,
        started: Instant::now(),
        rx,
    }
}

fn run(request: JobRequest, progress: &ProgressSink, tx: &mpsc::Sender<JobEvent>) {
    let folder_ids: Vec<FolderId> = request.folders.iter().map(|(id, _)| *id).collect();
    let report = if request.kind == JobKind::Backup {
        if let Some(existing) = request.existing.as_ref().filter(|report| {
            report.matches(&request.backup_root, &folder_ids, request.mode)
        }) {
            existing.clone()
        } else {
            match build_report(&request.folders, &request.backup_root, request.mode, progress) {
                Ok(report) => {
                    let report = Arc::new(report);
                    let _ = tx.send(JobEvent::Report(Arc::clone(&report)));
                    report
                }
                Err(message) => {
                    let _ = tx.send(JobEvent::Failed(message));
                    return;
                }
            }
        }
    } else {
        match build_report(&request.folders, &request.backup_root, request.mode, progress) {
            Ok(report) => {
                let _ = tx.send(JobEvent::Report(Arc::new(report)));
            }
            Err(message) => {
                let _ = tx.send(JobEvent::Failed(message));
            }
        };
        return;
    };

    if progress.cancelled() {
        let _ = tx.send(JobEvent::Failed("Opération annulée.".into()));
        return;
    }

    if report.total_bytes > 0 {
        if let Some(free) = request.free_bytes {
            let needed = report.total_bytes.saturating_add(32 * 1024 * 1024);
            if needed > free {
                let _ = tx.send(JobEvent::Failed(format!(
                    "Espace insuffisant : {} à copier, {} libres.",
                    format_bytes(report.total_bytes),
                    format_bytes(free)
                )));
                return;
            }
        }
    }

    let outcome = copy_plan(&report, request.threads, progress);
    let _ = tx.send(JobEvent::Done(outcome));
}
