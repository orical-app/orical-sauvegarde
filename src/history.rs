//! Historique des exécutions, écrit après coup. N'intervient pas dans la copie.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

const MAX_ENTRIES: usize = 1000;
const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryError {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub started_at: String,
    pub finished_at: String,
    pub duration_secs: f64,
    pub kind: String,
    pub ui_mode: String,
    pub destination_id: String,
    pub destination_label: String,
    pub backup_root: String,
    pub folders: Vec<String>,
    pub copied_files: u64,
    pub copied_bytes: u64,
    pub unchanged_files: Option<u64>,
    pub new_count: Option<u64>,
    pub modified_count: Option<u64>,
    pub unchanged_count: Option<u64>,
    pub deleted_count: Option<u64>,
    pub error_count: u64,
    pub errors: Vec<HistoryError>,
    pub errors_omitted: u64,
    pub result: String,
}

pub fn path() -> PathBuf {
    crate::config::config_path()
        .parent()
        .map(|dir| dir.join("history.jsonl"))
        .unwrap_or_else(|| PathBuf::from("history.jsonl"))
}

pub fn load() -> Vec<HistoryEntry> {
    load_from(&path())
}

pub fn append(entry: &HistoryEntry) -> io::Result<()> {
    append_to(&path(), entry)
}

pub fn load_from(path: &Path) -> Vec<HistoryEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                None
            } else {
                serde_json::from_str(line).ok()
            }
        })
        .collect()
}

pub fn append_to(path: &Path, entry: &HistoryEntry) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let line = serde_json::to_string(entry)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{line}")?;
        file.flush()?;
    }
    rotate_if_needed(path)
}

fn rotate_if_needed(path: &Path) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    let entries = load_from(path);
    if entries.len() <= MAX_ENTRIES && meta.len() <= MAX_BYTES {
        return Ok(());
    }
    let start = entries.len().saturating_sub(MAX_ENTRIES);
    let kept = &entries[start..];
    let tmp = path.with_extension("jsonl.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        for entry in kept {
            let line = serde_json::to_string(entry)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
            writeln!(file, "{line}")?;
        }
        file.flush()?;
    }
    fs::rename(&tmp, path)
}

pub fn format_local_iso(time: SystemTime) -> String {
    let offset = local_offset_secs();
    let utc = time
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let local = utc + i64::from(offset);
    let (year, month, day, hour, minute, second) = parts_from_unix(local);
    let sign = if offset >= 0 { '+' } else { '-' };
    let abs = offset.unsigned_abs();
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{:02}:{:02}",
        abs / 3600,
        (abs % 3600) / 60
    )
}

pub fn format_clock(iso: &str) -> String {
    match split_stamp(iso) {
        Some((_, _, _, hour, minute)) => format!("{hour:02}:{minute:02}"),
        None => "—".into(),
    }
}

/// « aujourd'hui 12:00 », « hier 19:00 », sinon « jj/mm/aaaa hh:mm ».
pub fn format_recent(iso: &str) -> String {
    let Some((year, month, day, hour, minute)) = split_stamp(iso) else {
        return "—".into();
    };
    let today = local_date(SystemTime::now());
    let stamp = (year, month, day);
    let clock = format!("{hour:02}:{minute:02}");
    if stamp == today {
        format!("aujourd'hui {clock}")
    } else if stamp == previous_day(today) {
        format!("hier {clock}")
    } else {
        format!("{day:02}/{month:02}/{year:04} {clock}")
    }
}

pub fn format_day_heading(iso: &str) -> String {
    let Some((year, month, day, _, _)) = split_stamp(iso) else {
        return iso.to_string();
    };
    let today = local_date(SystemTime::now());
    let stamp = (year, month, day);
    let weekday = weekday_name(year, month, day);
    let month_name = month_name(month);
    if stamp == today {
        format!("Aujourd'hui · {weekday} {day} {month_name}")
    } else if stamp == previous_day(today) {
        format!("Hier · {weekday} {day} {month_name}")
    } else {
        format!("{weekday} {day} {month_name} {year}")
    }
}

pub fn backup_succeeded(result: &str) -> bool {
    matches!(result, "reussie" | "deja_a_jour")
}

/// Dernière sauvegarde d'un dossier. `success_only` ignore les annulations et les échecs.
pub fn latest_backup<'a>(entries: &'a [HistoryEntry], destination: &str, folder: &str, success_only: bool) -> Option<&'a HistoryEntry> {
    entries.iter().rev().find(|entry| {
        entry.kind == "backup"
            && entry.destination_id == destination
            && entry.folders.iter().any(|item| item == folder)
            && (!success_only || backup_succeeded(&entry.result))
    })
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "janvier",
        2 => "février",
        3 => "mars",
        4 => "avril",
        5 => "mai",
        6 => "juin",
        7 => "juillet",
        8 => "août",
        9 => "septembre",
        10 => "octobre",
        11 => "novembre",
        12 => "décembre",
        _ => "",
    }
}

pub fn within_days(iso: &str, days: u32) -> bool {
    let Some(stamp) = split_stamp(iso) else {
        return false;
    };
    let Some(then) = ymd_to_unix_days(stamp.0, stamp.1, stamp.2) else {
        return false;
    };
    let (y, m, d) = local_date(SystemTime::now());
    let Some(now) = ymd_to_unix_days(y, m, d) else {
        return false;
    };
    now.saturating_sub(then) < i64::from(days)
}

fn local_date(time: SystemTime) -> (i32, u32, u32) {
    let offset = local_offset_secs();
    let utc = time
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let (year, month, day, _, _, _) = parts_from_unix(utc + i64::from(offset));
    (year, month, day)
}

fn local_offset_secs() -> i32 {
    unsafe {
        let mut info = TIME_ZONE_INFORMATION::default();
        let kind = GetTimeZoneInformation(&mut info);
        let mut bias = info.Bias;
        if kind == 2 {
            bias += info.DaylightBias;
        } else if kind == 1 {
            bias += info.StandardBias;
        }
        -bias * 60
    }
}

fn split_stamp(iso: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let date = iso.get(0..10)?;
    let time = iso.get(11..16)?;
    let year: i32 = date.get(0..4)?.parse().ok()?;
    let month: u32 = date.get(5..7)?.parse().ok()?;
    let day: u32 = date.get(8..10)?.parse().ok()?;
    let hour: u32 = time.get(0..2)?.parse().ok()?;
    let minute: u32 = time.get(3..5)?.parse().ok()?;
    Some((year, month, day, hour, minute))
}

fn parts_from_unix(seconds: i64) -> (i32, u32, u32, u32, u32, u32) {
    let day = seconds.div_euclid(86_400);
    let tod = seconds.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_unix_days(day);
    (year, month, day, tod / 3600, (tod / 60) % 60, tod % 60)
}

fn civil_from_unix_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

fn previous_day((year, month, day): (i32, u32, u32)) -> (i32, u32, u32) {
    let Some(days) = ymd_to_unix_days(year, month, day) else {
        return (year, month, day);
    };
    let (y, m, d, _, _, _) = parts_from_unix((days - 1) * 86_400);
    (y, m, d)
}

fn ymd_to_unix_days(year: i32, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 {
        return None;
    }
    let y = if month <= 2 { i64::from(year) - 1 } else { i64::from(year) };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * u64::from(mp) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i64 - 719_468)
}

fn weekday_name(year: i32, month: u32, day: u32) -> &'static str {
    const NAMES: [&str; 7] = [
        "lundi",
        "mardi",
        "mercredi",
        "jeudi",
        "vendredi",
        "samedi",
        "dimanche",
    ];
    let Some(days) = ymd_to_unix_days(year, month, day) else {
        return "";
    };
    let index = (days + 3).rem_euclid(7) as usize;
    NAMES[index]
}

pub fn result_label(result: &str) -> &'static str {
    match result {
        "reussie" => "Réussie",
        "deja_a_jour" => "Déjà à jour",
        "avec_erreurs" => "Avec erreurs",
        "annulee" => "Annulée",
        "disque_plein" => "Disque plein",
        "echec" => "Échec",
        _ => "—",
    }
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "backup" => "Sauvegarde",
        "compare" => "Comparaison",
        _ => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(marker: u64) -> HistoryEntry {
        HistoryEntry {
            started_at: "2026-12-17T10:00:00+01:00".into(),
            finished_at: "2026-12-17T10:01:00+01:00".into(),
            duration_secs: 60.0,
            kind: "backup".into(),
            ui_mode: "basique".into(),
            destination_id: "guid:test".into(),
            destination_label: "Disque".into(),
            backup_root: "E:\\OricalSauvegarde_test".into(),
            folders: vec!["documents".into()],
            copied_files: marker,
            copied_bytes: 10,
            unchanged_files: Some(1),
            new_count: Some(1),
            modified_count: Some(0),
            unchanged_count: Some(1),
            deleted_count: Some(0),
            error_count: 0,
            errors: Vec::new(),
            errors_omitted: 0,
            result: "reussie".into(),
        }
    }

    #[test]
    fn roundtrip_ignores_unreadable_line() {
        let dir = std::env::temp_dir().join(format!("orical-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.jsonl");
        let entry = sample(7);
        append_to(&path, &entry).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("ceci n'est pas du json\n{raw}")).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0], entry);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_keeps_the_latest_1000() {
        let dir = std::env::temp_dir().join(format!("orical-history-rot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.jsonl");
        for marker in 0..1005 {
            append_to(&path, &sample(marker)).unwrap();
        }
        let loaded = load_from(&path);
        assert_eq!(loaded.len(), 1000);
        assert_eq!(loaded[0].copied_files, 5);
        assert_eq!(loaded[999].copied_files, 1004);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_success_ignores_a_later_cancellation() {
        let mut done = sample(1);
        done.folders = vec!["desktop".into()];
        done.result = "reussie".into();
        done.finished_at = "2026-12-17T10:00:00+01:00".into();
        let mut cancelled = sample(2);
        cancelled.folders = vec!["desktop".into()];
        cancelled.result = "annulee".into();
        cancelled.finished_at = "2026-12-17T16:24:00+01:00".into();
        let history = vec![done, cancelled];
        let latest = latest_backup(&history, "guid:test", "desktop", false).unwrap();
        let success = latest_backup(&history, "guid:test", "desktop", true).unwrap();
        assert_eq!(latest.result, "annulee");
        assert_eq!(success.copied_files, 1);
        assert!(backup_succeeded(&success.result));
    }

    #[test]
    fn unix_epoch_is_first_january_1970() {
        let (year, month, day, hour, minute, second) = parts_from_unix(0);
        assert_eq!((year, month, day, hour, minute, second), (1970, 1, 1, 0, 0, 0));
        assert_eq!(weekday_name(1970, 1, 1), "jeudi");
    }
}
