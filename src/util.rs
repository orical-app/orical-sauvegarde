//! Chemins longs Windows, affichage et petits outils partagés.
//!
//! Le préfixe `\\?\` lève la limite historique de 260 caractères sans dépendre
//! de la stratégie de groupe « LongPathsEnabled ». Il désactive aussi la
//! normalisation Win32 : les `/` doivent être des `\`, et le préfixe ne doit
//! pas être ajouté deux fois.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use std::os::windows::ffi::{OsStrExt, OsStringExt};

/// Préfixe des chemins étendus (`\\?\`).
const VERBATIM_PREFIX: [u16; 4] = [
    b'\\' as u16,
    b'\\' as u16,
    b'?' as u16,
    b'\\' as u16,
];

/// Convertit un chemin en chemin étendu Windows (`\\?\C:\...` ou `\\?\UNC\serveur\...`).
pub fn extended_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };

    let mut wide = backslashes(&absolute);
    if wide.starts_with(&VERBATIM_PREFIX) {
        return absolute;
    }

    let mut out = Vec::with_capacity(wide.len() + 8);
    if wide.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        // `\\serveur\partage` → `\\?\UNC\serveur\partage`
        out.extend(r"\\?\UNC\".encode_utf16());
        out.extend_from_slice(&wide[2..]);
    } else {
        out.extend(r"\\?\".encode_utf16());
        out.append(&mut wide);
    }
    PathBuf::from(OsString::from_wide(&out))
}

fn backslashes(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .map(|unit| if unit == b'/' as u16 { b'\\' as u16 } else { unit })
        .collect()
}

/// Chemin lisible : retire `\\?\` ou `\\?\UNC\` pour l'interface.
pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.replace('/', "\\")
    }
}

/// `true` si `path` est `parent` ou un sous-chemin, sans tenir compte de la casse.
pub fn path_within(path: &Path, parent: &Path) -> bool {
    let path = norm_key(&display_path(path));
    let parent = norm_key(&display_path(parent));
    if path == parent {
        return true;
    }
    let prefix = if parent.ends_with('\\') {
        parent
    } else {
        format!("{parent}\\")
    };
    path.starts_with(&prefix)
}

pub fn paths_equal(a: &Path, b: &Path) -> bool {
    norm_key(&display_path(a)) == norm_key(&display_path(b))
}

/// Clé de comparaison des chemins relatifs. Windows ne distingue pas la casse.
pub fn rel_key(rel: &Path) -> String {
    norm_key(&rel.to_string_lossy().replace('/', "\\"))
}

fn norm_key(value: &str) -> String {
    let mut text = value.trim().trim_end_matches('\\').to_string();
    text.make_ascii_lowercase();
    text
}

pub fn path_exists(path: &Path) -> bool {
    std::fs::metadata(extended_path(path)).is_ok()
}

/// Lettre de lecteur (`E:`) si le chemin est sur un volume local.
pub fn drive_letter(path: &Path) -> Option<String> {
    let text = display_path(path);
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

pub fn hstring_path(path: &Path) -> windows::core::HSTRING {
    let wide: Vec<u16> = extended_path(path).as_os_str().encode_wide().collect();
    windows::core::HSTRING::from_wide(&wide)
}

/// Nom de dossier `OricalSauvegarde_<utilisateur>`, sûr pour NTFS, exFAT et FAT.
pub fn backup_folder_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "utilisateur".into());
    format!("OricalSauvegarde_{}", sanitize_name(&user))
}

pub fn sanitize_name(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        "utilisateur".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

pub fn mtime_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(error) => -(error.duration().as_secs() as i64),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} o")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit]).replace('.', ",")
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

pub fn format_count(value: u64) -> String {
    let digits = value.to_string();
    let mut reversed = String::new();
    for (index, ch) in digits.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            reversed.push('\u{202f}');
        }
        reversed.push(ch);
    }
    reversed.chars().rev().collect()
}

pub fn format_eta(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "—".into();
    }
    let total = seconds.round() as u64;
    if total < 5 {
        "quelques secondes".into()
    } else if total < 60 {
        format!("{total} s")
    } else if total < 3600 {
        format!("{} min {:02} s", total / 60, total % 60)
    } else {
        format!("{} h {:02} min", total / 3600, (total % 3600) / 60)
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec < 1.0 {
        return "—".into();
    }
    format!("{}/s", format_bytes(bytes_per_sec.round() as u64))
}

pub fn format_serial(serial: u32) -> String {
    format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF)
}

pub fn ellipsize(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars < 4 {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let keep = max_chars - 1;
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(chars[chars.len() - tail..].iter());
    out
}

pub fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|unit| *unit == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_path_is_idempotent_and_uses_backslashes() {
        let once = extended_path(Path::new(r"C:\Users/Exemple"));
        let twice = extended_path(&once);
        assert_eq!(once, twice);
        let shown = display_path(&once);
        assert_eq!(shown, r"C:\Users\Exemple");
        assert!(shown.contains('\\'));
        assert!(!shown.contains('/'));
    }

    #[test]
    fn path_within_ignores_ascii_case() {
        assert!(path_within(
            Path::new(r"C:\Users\A\Desktop\Suite"),
            Path::new(r"c:\users\a\desktop")
        ));
        assert!(!path_within(
            Path::new(r"C:\Users\A\Documents"),
            Path::new(r"C:\Users\A\Desktop")
        ));
    }

    #[test]
    fn sanitize_keeps_unicode_and_strips_reserved_characters() {
        assert_eq!(sanitize_name(r"Ludo:vic*"), "Ludo_vic_");
        assert_eq!(sanitize_name("Élodie"), "Élodie");
        assert_eq!(sanitize_name("   "), "utilisateur");
        assert_eq!(sanitize_name("nom."), "nom");
    }

    #[test]
    fn formats_french_sizes() {
        assert_eq!(format_bytes(512), "512 o");
        assert_eq!(format_bytes(1536), "1,5 Ko");
        assert_eq!(format_serial(0x1A2B_3C4D), "1A2B-3C4D");
    }
}
