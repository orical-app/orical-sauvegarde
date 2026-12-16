//! Détection des volumes Windows et identité stable.
//!
//! Une clé USB ou un disque externe peut recevoir `E:` aujourd'hui et `F:` demain.
//! On mémorise donc le GUID renvoyé par `GetVolumeNameForVolumeMountPointW`
//! (`\\?\Volume{...}\`), qui suit le volume et non la lettre. Le numéro de série
//! du volume sert de secours, et est affiché au format Windows `XXXX-XXXX`.
//!
//! Le type de bus (USB, SD, SATA…) vient de `IOCTL_STORAGE_QUERY_PROPERTY`.
//! Un disque externe USB est souvent vu comme `DRIVE_FIXED` : le bus USB est
//! le signal fiable, pas seulement `DRIVE_REMOVABLE`.
//!
//! Les lecteurs réseau sont exclus du balayage automatique : `GetVolumeInformationW`
//! peut bloquer longtemps sur un partage déconnecté. Ils restent utilisables
//! si l'utilisateur choisit explicitement leur dossier.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    BusTypeAta, BusTypeFileBackedVirtual, BusTypeNvme, BusTypeSata, BusTypeSd, BusTypeUsb,
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
};
use windows::core::HSTRING;

use crate::model::Destination;
use crate::util::{
    backup_folder_name, display_path, drive_letter, extended_path, path_exists,
    wide_to_string,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Removable,
    Fixed,
    Remote,
    CdRom,
    Ram,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusKind {
    Usb,
    Sd,
    Nvme,
    Sata,
    Ata,
    Virtual,
    Other,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct VolumeInfo {
    pub root: PathBuf,
    pub letter: String,
    pub label: String,
    pub filesystem: String,
    pub serial: Option<u32>,
    pub guid: Option<String>,
    pub kind: DriveKind,
    pub bus: BusKind,
    pub removable: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl VolumeInfo {
    pub fn media_label(&self) -> &'static str {
        if self.bus == BusKind::Sd {
            "Carte SD"
        } else if self.removable {
            "USB"
        } else if self.kind == DriveKind::Remote {
            "Réseau"
        } else if self.kind == DriveKind::CdRom {
            "CD/DVD"
        } else if self.kind == DriveKind::Ram {
            "Disque mémoire"
        } else {
            "Disque"
        }
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedDest {
    pub id: String,
    pub online: bool,
    pub backup_root: Option<PathBuf>,
    pub letter: Option<String>,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub media: String,
    pub title: String,
    pub filesystem: String,
    pub serial: Option<u32>,
    pub relative_path: String,
}

pub fn list_local_volumes() -> Vec<VolumeInfo> {
    let mask = unsafe { GetLogicalDrives() };
    let mut volumes = Vec::new();
    for index in 0..26 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + index) as char);
        let root = format!("{letter}\\");
        let kind = drive_kind(&root);
        if matches!(kind, DriveKind::Remote | DriveKind::Unknown) {
            continue;
        }
        if let Some(info) = inspect_root(&root, kind) {
            volumes.push(info);
        }
    }
    volumes
}

pub fn resolve(dest: &Destination, volumes: &[VolumeInfo]) -> ResolvedDest {
    if let Some(volume) = volumes.iter().find(|volume| dest.matches_volume(volume)) {
        let rel = dest.relative_path.trim_start_matches(['\\', '/']);
        let root = if rel.is_empty() {
            volume.root.clone()
        } else {
            volume.root.join(rel)
        };
        return ResolvedDest {
            id: dest.id(),
            online: true,
            backup_root: Some(root),
            letter: Some(volume.letter.clone()),
            free_bytes: (volume.total_bytes > 0).then_some(volume.free_bytes),
            total_bytes: (volume.total_bytes > 0).then_some(volume.total_bytes),
            media: volume.media_label().into(),
            title: dest.title(),
            filesystem: volume.filesystem.clone(),
            serial: volume.serial.or(dest.volume_serial),
            relative_path: dest.relative_path.clone(),
        };
    }

    let fallback = PathBuf::from(&dest.fallback_path);
    let online = dest.volume_guid.is_none() && !dest.fallback_path.is_empty() && path_exists(&fallback);
    ResolvedDest {
        id: dest.id(),
        online,
        backup_root: online.then_some(fallback),
        letter: if online {
            drive_letter(Path::new(&dest.fallback_path))
        } else if dest.last_letter.is_empty() {
            None
        } else {
            Some(dest.last_letter.clone())
        },
        free_bytes: None,
        total_bytes: None,
        media: dest.media.clone(),
        title: dest.title(),
        filesystem: dest.filesystem.clone(),
        serial: dest.volume_serial,
        relative_path: dest.relative_path.clone(),
    }
}

/// Crée `OricalSauvegarde_<utilisateur>` dans le dossier choisi et mémorise le volume.
pub fn create_destination(chosen: &Path) -> Result<Destination, String> {
    if !path_exists(chosen) {
        return Err("Ce dossier est inaccessible.".into());
    }
    let name = backup_folder_name();
    let leaf = chosen
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let backup_root = if leaf.eq_ignore_ascii_case(&name) {
        chosen.to_path_buf()
    } else {
        chosen.join(&name)
    };
    std::fs::create_dir_all(extended_path(&backup_root)).map_err(|err| {
        format!("Impossible de créer le dossier de sauvegarde ({err}).")
    })?;

    let volume = drive_letter(&backup_root).and_then(|letter| {
        let root = format!("{letter}\\");
        let kind = drive_kind(&root);
        inspect_root(&root, kind)
    });

    let relative = volume
        .as_ref()
        .map(|volume| relative_to_volume(&volume.root, &backup_root))
        .unwrap_or_default();

    Ok(Destination {
        volume_guid: volume.as_ref().and_then(|volume| volume.guid.clone()),
        volume_serial: volume.as_ref().and_then(|volume| volume.serial),
        label: volume
            .as_ref()
            .map(|volume| volume.label.clone())
            .unwrap_or_default(),
        media: volume
            .as_ref()
            .map(|volume| volume.media_label().to_string())
            .unwrap_or_else(|| "Dossier".into()),
        filesystem: volume
            .as_ref()
            .map(|volume| volume.filesystem.clone())
            .unwrap_or_default(),
        relative_path: relative,
        fallback_path: display_path(&backup_root),
        last_letter: volume
            .as_ref()
            .map(|volume| volume.letter.clone())
            .or_else(|| drive_letter(&backup_root))
            .unwrap_or_default(),
    })
}

fn relative_to_volume(root: &Path, full: &Path) -> String {
    let root = display_path(root).trim_end_matches('\\').to_string();
    let full = display_path(full);
    let prefix = format!("{root}\\");
    if full.to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()) {
        full.chars().skip(prefix.chars().count()).collect()
    } else {
        full
    }
}

fn drive_kind(root: &str) -> DriveKind {
    let value = unsafe { GetDriveTypeW(&HSTRING::from(root)) };
    match value {
        DRIVE_REMOVABLE => DriveKind::Removable,
        DRIVE_FIXED => DriveKind::Fixed,
        DRIVE_REMOTE => DriveKind::Remote,
        DRIVE_CDROM => DriveKind::CdRom,
        DRIVE_RAMDISK => DriveKind::Ram,
        _ => DriveKind::Unknown,
    }
}

fn inspect_root(root: &str, kind: DriveKind) -> Option<VolumeInfo> {
    if matches!(kind, DriveKind::Unknown) {
        return None;
    }
    let hroot = HSTRING::from(root);
    let mut name = [0u16; 128];
    let mut filesystem = [0u16; 64];
    let mut serial = 0u32;
    let info_ok = unsafe {
        GetVolumeInformationW(
            &hroot,
            Some(&mut name),
            Some(&mut serial),
            None,
            None,
            Some(&mut filesystem),
        )
    };
    if info_ok.is_err() {
        return None;
    }

    let mut guid_buf = [0u16; 128];
    let guid = unsafe { GetVolumeNameForVolumeMountPointW(&hroot, &mut guid_buf) }
        .ok()
        .map(|_| wide_to_string(&guid_buf))
        .filter(|value| !value.is_empty());

    let mut free = 0u64;
    let mut total = 0u64;
    let _ = unsafe { GetDiskFreeSpaceExW(&hroot, Some(&mut free), Some(&mut total), None) };

    let (bus, removable_media) = if kind == DriveKind::Remote {
        (BusKind::Unknown, false)
    } else {
        bus_of_letter(&root[..1])
    };

    let letter = root.trim_end_matches('\\').to_string();
    Some(VolumeInfo {
        root: PathBuf::from(root),
        letter,
        label: wide_to_string(&name),
        filesystem: wide_to_string(&filesystem),
        serial: Some(serial),
        guid,
        kind,
        bus,
        removable: kind == DriveKind::Removable
            || removable_media
            || matches!(bus, BusKind::Usb | BusKind::Sd),
        total_bytes: total,
        free_bytes: free,
    })
}

/// Ouvre `\\.\X:` et lit le descripteur de stockage. Un échec n'empêche pas la sauvegarde.
fn bus_of_letter(letter: &str) -> (BusKind, bool) {
    let device = HSTRING::from(format!(r"\\.\{letter}:"));
    let handle = unsafe {
        CreateFileW(
            &device,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let Ok(handle) = handle else {
        return (BusKind::Unknown, false);
    };

    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buffer = vec![0u8; 1024];
    let mut returned = 0u32;
    let status = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const STORAGE_PROPERTY_QUERY).cast()),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buffer.as_mut_ptr().cast()),
            buffer.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if status.is_err() || returned < 32 {
        return (BusKind::Unknown, false);
    }

    let descriptor = unsafe { &*buffer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
    let bus_code = descriptor.BusType.0;
    let bus = if bus_code == BusTypeUsb.0 {
        BusKind::Usb
    } else if bus_code == BusTypeSd.0 {
        BusKind::Sd
    } else if bus_code == BusTypeNvme.0 {
        BusKind::Nvme
    } else if bus_code == BusTypeSata.0 {
        BusKind::Sata
    } else if bus_code == BusTypeAta.0 {
        BusKind::Ata
    } else if bus_code == BusTypeFileBackedVirtual.0 {
        BusKind::Virtual
    } else {
        BusKind::Other
    };
    (bus, descriptor.RemovableMedia != 0)
}

impl Destination {
    pub fn matches_volume(&self, volume: &VolumeInfo) -> bool {
        if let (Some(saved), Some(found)) = (&self.volume_guid, &volume.guid) {
            return crate::model::normalize_guid(saved) == crate::model::normalize_guid(found);
        }
        if self.volume_guid.is_some() {
            return false;
        }
        match (self.volume_serial, volume.serial) {
            (Some(saved), Some(found)) => saved == found,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_relative_join_keeps_subfolders() {
        let joined = Path::new(r"E:\").join(r"Backups\OricalSauvegarde_ludo");
        assert_eq!(joined, Path::new(r"E:\Backups\OricalSauvegarde_ludo"));
    }

    #[test]
    fn relative_path_strips_the_drive_root() {
        let rel = relative_to_volume(
            Path::new(r"E:\"),
            Path::new(r"E:\Backups\OricalSauvegarde_ludo"),
        );
        assert_eq!(rel, r"Backups\OricalSauvegarde_ludo");
    }
}
