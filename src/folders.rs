//! Dossiers utilisateur Windows via l'API Known Folders.
//!
//! `SHGetKnownFolderPath` respecte les redirections (OneDrive, dossiers déplacés)
//! et la langue du système. Un repli sur `%USERPROFILE%` couvre un échec rare de l'API.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

use crate::model::{FolderId, UserFolder};
use crate::util::path_exists;

pub fn user_folders() -> Vec<UserFolder> {
    FolderId::ALL
        .into_iter()
        .map(|id| {
            let path = known_folder(id);
            let available = path_exists(&path);
            UserFolder {
                id,
                path,
                available,
            }
        })
        .collect()
}

fn known_folder(id: FolderId) -> PathBuf {
    let guid = folder_guid(id);
    unsafe {
        if let Ok(raw) = SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None) {
            let path = raw.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(raw.0.cast()));
            if let Some(path) = path {
                if path_exists(&path) {
                    return path;
                }
            }
        }
    }
    fallback(id)
}

fn folder_guid(id: FolderId) -> GUID {
    match id {
        FolderId::Desktop => FOLDERID_Desktop,
        FolderId::Documents => FOLDERID_Documents,
        FolderId::Pictures => FOLDERID_Pictures,
        FolderId::Videos => FOLDERID_Videos,
        FolderId::Downloads => FOLDERID_Downloads,
        FolderId::Music => FOLDERID_Music,
    }
}

fn fallback(id: FolderId) -> PathBuf {
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let root = PathBuf::from(profile);
    let candidates: &[&str] = match id {
        FolderId::Desktop => &["Desktop", "Bureau"],
        FolderId::Documents => &["Documents"],
        FolderId::Pictures => &["Pictures", "Images"],
        FolderId::Videos => &["Videos", "Vidéos"],
        FolderId::Downloads => &["Downloads", "Téléchargements"],
        FolderId::Music => &["Music", "Musique"],
    };
    for name in candidates {
        let path = root.join(name);
        if path_exists(&path) {
            return path;
        }
    }
    root.join(candidates[0])
}
