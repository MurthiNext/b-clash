use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    sync::OnceLock,
};

use eframe::egui::FontData;
use fontdb::{Database, ID, Source};
use memmap2::Mmap;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

struct MappedFont {
    bytes: Mmap,
    index: u32,
    _file: File,
}

// egui 要求借用的数据具有静态生命周期。每个字体槽最多保留一个只读映射。
static FONTS: [OnceLock<MappedFont>; 2] = [const { OnceLock::new() }; 2];

pub(super) fn cached(slot: usize) -> Option<FontData> {
    let font = FONTS.get(slot)?.get()?;
    let mut data = FontData::from_static(&font.bytes);
    data.index = font.index;
    Some(data)
}

pub(super) fn load(db: &Database, face: ID, slot: usize) -> Option<FontData> {
    let (Source::File(path), index) = db.face_source(face)? else {
        return None;
    };
    let mapping = FONTS.get(slot)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .ok()?;
    // 在映射期间保留句柄，防止文件被其他打开者写入或截断。
    let bytes = unsafe { Mmap::map(&file).ok()? };
    if bytes.is_empty() {
        return None;
    }
    let _ = mapping.set(MappedFont {
        bytes,
        index,
        _file: file,
    });
    cached(slot)
}
