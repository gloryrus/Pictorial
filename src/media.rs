use std::cmp::Ordering;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::geometry::Size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "tif", "tiff", "svg",
];

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "webm", "mov", "mkv", "avi", "wmv", "mpg", "mpeg", "ogv", "3gp", "ts", "m2ts",
];

pub const VIDEO_SPEEDS: &[f64] = &[0.5, 1.0, 1.5, 2.0, 3.0];
pub const DEFAULT_VIDEO_SIZE: Size = Size::new(1280.0, 720.0);
pub const MEDIA_SIZE_CACHE_LIMIT: usize = 64;

pub fn extension_of(path: &Path) -> Option<&str> {
    path.extension().and_then(|ext| ext.to_str())
}

pub fn is_image(path: &Path) -> bool {
    extension_of(path)
        .map(|ext| IMAGE_EXTENSIONS.iter().any(|c| ext.eq_ignore_ascii_case(c)))
        .unwrap_or(false)
}

pub fn is_video(path: &Path) -> bool {
    extension_of(path)
        .map(|ext| VIDEO_EXTENSIONS.iter().any(|c| ext.eq_ignore_ascii_case(c)))
        .unwrap_or(false)
}

pub fn is_supported_media(path: &Path) -> bool {
    is_image(path) || is_video(path)
}

pub fn media_kind_of(path: &Path) -> MediaKind {
    if is_video(path) {
        MediaKind::Video
    } else {
        MediaKind::Image
    }
}

pub fn basename(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let sa = a.to_string_lossy().replace('/', "\\").to_lowercase();
    let sb = b.to_string_lossy().replace('/', "\\").to_lowercase();
    sa == sb
}

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }

    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;

    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let (mut ai, mut bi) = (0, 0);

    while ai < a.len() && bi < b.len() {
        if a[ai].is_ascii_digit() && b[bi].is_ascii_digit() {
            let (a_start, b_start) = (ai, bi);
            while ai < a.len() && a[ai].is_ascii_digit() {
                ai += 1;
            }
            while bi < b.len() && b[bi].is_ascii_digit() {
                bi += 1;
            }

            let mut a_sig = a_start;
            let mut b_sig = b_start;
            while a_sig < ai && a[a_sig] == b'0' {
                a_sig += 1;
            }
            while b_sig < bi && b[b_sig] == b'0' {
                b_sig += 1;
            }

            let a_digits = ai - a_sig;
            let b_digits = bi - b_sig;
            match a_digits.cmp(&b_digits) {
                Ordering::Equal => {}
                ordering => return ordering,
            }

            match a[a_sig..ai].cmp(&b[b_sig..bi]) {
                Ordering::Equal => continue,
                ordering => return ordering,
            }
        }

        match a[ai].to_ascii_lowercase().cmp(&b[bi].to_ascii_lowercase()) {
            Ordering::Equal => {
                ai += 1;
                bi += 1;
            }
            ordering => return ordering,
        }
    }

    a.len().cmp(&b.len())
}

pub struct FolderListing {
    pub files: Vec<PathBuf>,
    pub index: usize,
}

pub fn list_folder_media(target: &Path) -> Result<FolderListing, String> {
    let directory = target.parent().ok_or_else(|| "Нет родительской папки".to_string())?;

    let mut files: Vec<(PathBuf, String)> = std::fs::read_dir(directory)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_file() && is_supported_media(path))
        .map(|path| {
            let sort_key = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_lowercase();
            (path, sort_key)
        })
        .collect();

    files.sort_by(|(_, a), (_, b)| natural_cmp(a, b));

    let files: Vec<PathBuf> = files.into_iter().map(|(p, _)| p).collect();
    let index = files
        .iter()
        .position(|file| same_path(file, target))
        .unwrap_or(0);

    Ok(FolderListing { files, index })
}

pub fn startup_files() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file() && is_supported_media(path))
        .collect()
}

#[derive(Default)]
pub struct MediaSizeCache {
    entries: VecDeque<(String, Size)>,
}

impl MediaSizeCache {
    fn key(path: &Path) -> String {
        path.to_string_lossy().replace('/', "\\").to_lowercase()
    }

    pub fn get(&self, path: &Path) -> Option<Size> {
        let key = Self::key(path);
        self.entries.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)
    }

    pub fn insert(&mut self, path: &Path, size: Size) {
        let key = Self::key(path);
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, size));
        while self.entries.len() > MEDIA_SIZE_CACHE_LIMIT {
            self.entries.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numbers_correctly() {
        let mut names = ["img10.png", "img2.png", "img1.png", "IMG20.png", "img03.png"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            ["img1.png", "img2.png", "img03.png", "img10.png", "IMG20.png"]
        );
    }

    #[test]
    fn format_time_handles_minutes_and_hours() {
        assert_eq!(format_time(-1.0), "0:00");
        assert_eq!(format_time(f64::NAN), "0:00");
        assert_eq!(format_time(5.2), "0:05");
        assert_eq!(format_time(125.9), "2:05");
        assert_eq!(format_time(3661.0), "1:01:01");
    }

    #[test]
    fn cache_evicts_oldest_past_limit() {
        let mut cache = MediaSizeCache::default();
        for i in 0..(MEDIA_SIZE_CACHE_LIMIT + 5) {
            cache.insert(Path::new(&format!("C:\\img{i}.png")), Size::new(i as f32, 10.0));
        }
        assert!(cache.get(Path::new("C:\\img0.png")).is_none());
        assert!(cache.get(Path::new("C:\\img4.png")).is_none());
        assert!(cache.get(Path::new("C:\\img5.png")).is_some());
    }
}
