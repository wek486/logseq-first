#[cfg(desktop)]
mod clipboard;
pub(crate) mod sha256;
pub mod video;

use crate::notes::Database;
use crate::sqlite::{
    Db, Result,
    Value::{Int, Text},
};
use std::{fs, io::ErrorKind, path::Path};
use tauri::State;
#[cfg(desktop)]
use tauri::ipc::{InvokeBody, Request};

#[cfg(desktop)]
#[tauri::command(async)]
pub fn save_asset(database: State<Database>, request: Request<'_>) -> Result<String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("没有收到图片数据".into());
    };
    save_image(&database.open()?, database.asset_root(), bytes)
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn copy_clipboard_images(database: State<Database>) -> Result<Vec<String>> {
    let mut images = Vec::new();
    let directory = database.asset_root();
    let db = database.open()?;
    for path in clipboard::clipboard_paths() {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        ) || !path.is_file()
        {
            continue;
        }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        images.push(save_image(&db, directory, &bytes)?);
    }
    Ok(images)
}

pub(crate) fn image_format(bytes: &[u8]) -> Result<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Ok(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Ok(("gif", "image/gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Ok(("webp", "image/webp"))
    } else if bytes.starts_with(b"BM") {
        Ok(("bmp", "image/bmp"))
    } else {
        Err("不支持此图片格式，支持 PNG、JPEG、GIF、WebP 和 BMP".into())
    }
}

pub(crate) fn save_image(db: &Db, directory: &Path, bytes: &[u8]) -> Result<String> {
    let (extension, mime) = image_format(bytes)?;
    let hash = sha256::hex_digest(bytes);
    let assets = directory.join("assets");
    fs::create_dir_all(&assets).map_err(|error| error.to_string())?;
    let temporary = assets.join(format!(".{hash}.tmp"));
    let info = AssetInfo {
        extension,
        mime,
        size: bytes.len() as i64,
        hash: &hash,
    };
    register_asset(db, directory, info, |path| {
        persist_file(path, &temporary, bytes)
    })
}

struct AssetInfo<'a> {
    extension: &'a str,
    mime: &'a str,
    size: i64,
    hash: &'a str,
}

fn register_asset(
    db: &Db,
    directory: &Path,
    AssetInfo {
        extension,
        mime,
        size,
        hash,
    }: AssetInfo<'_>,
    mut publish: impl FnMut(&Path) -> Result<bool>,
) -> Result<String> {
    db.transaction(|| {
        let existing = db
            .query(
                "SELECT rel_path FROM assets WHERE sha256 = ?1",
                &[Text(hash)],
                |row| row.text(0).unwrap_or_default(),
            )?
            .pop();
        if let Some(relative) = existing {
            if publish(&directory.join(&relative))? {
                return Ok(relative);
            }
            return Err("同名的资源文件内容已变更".into());
        }

        // Fall back to the full hash if two different images share a short name.
        for stem in [&hash[..12], hash] {
            let relative = format!("assets/{stem}.{extension}");
            let reserved = !db
                .query(
                    "SELECT 1 FROM assets WHERE rel_path = ?1",
                    &[Text(&relative)],
                    |_| (),
                )?
                .is_empty();
            if reserved || !publish(&directory.join(&relative))? {
                continue;
            }
            db.execute(
                "INSERT INTO assets(rel_path, mime, size_bytes, sha256) VALUES (?1, ?2, ?3, ?4)",
                &[Text(&relative), Text(mime), Int(size), Text(hash)],
            )?;
            return Ok(relative);
        }
        Err("无法为资源分配文件名".into())
    })
}

fn persist_file(path: &Path, temporary: &Path, bytes: &[u8]) -> Result<bool> {
    match fs::read(path) {
        Ok(existing) => return Ok(existing == bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    if let Err(error) = fs::write(temporary, bytes).and_then(|()| fs::rename(temporary, path)) {
        let _ = fs::remove_file(temporary);
        return Err(error.to_string());
    }
    Ok(true)
}

const READ_LIMIT: u64 = 64 * 1024 * 1024;

/// Content-addressed image names only: no other path can be read through this command.
fn checked_asset_path(path: &str) -> Result<&str> {
    let invalid = "附件路径无效";
    let (stem, ext) = path.strip_prefix("assets/").and_then(|s| s.split_once('.')).ok_or(invalid)?;
    if !matches!(stem.len(), 12 | 64)
        || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || !matches!(ext, "png" | "jpg" | "gif" | "webp" | "bmp")
    {
        return Err(invalid.into());
    }
    Ok(path)
}

/// The phone has no asset-protocol scope; images are read as bytes and shown as blobs.
#[tauri::command(async)]
pub fn read_asset(database: State<Database>, path: String) -> Result<tauri::ipc::Response> {
    let full = database.asset_root().join(checked_asset_path(&path)?);
    let meta = fs::metadata(&full).map_err(|_| "附件尚未同步到本机")?;
    if !meta.is_file() || meta.len() > READ_LIMIT {
        return Err("附件无效".into());
    }
    Ok(tauri::ipc::Response::new(fs::read(full).map_err(|e| e.to_string())?))
}

/// The Android picker copies the chosen or captured image to one private cache file.
#[cfg(target_os = "android")]
#[tauri::command(async)]
pub fn import_picked_image(app: tauri::AppHandle, database: State<Database>, graph_id: i64) -> Result<String> {
    use tauri::Manager;
    let file = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("image-in.bin");
    let result = (|| {
        if database.current_id()? != graph_id {
            return Err("当前图谱已切换".into());
        }
        if fs::metadata(&file).map_err(|_| "没有收到图片")?.len() > READ_LIMIT {
            return Err("图片超过 64 MiB".into());
        }
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        save_image(&database.open()?, database.asset_root(), &bytes)
    })();
    let _ = fs::remove_file(&file);
    result
}

/// Absolute path of a content-addressed video, for playback over the asset protocol.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn video_file(database: State<Database>, path: String) -> Result<String> {
    let invalid = "视频路径无效";
    let (stem, ext) = path.strip_prefix("assets/").and_then(|s| s.split_once('.')).ok_or(invalid)?;
    if !matches!(stem.len(), 12 | 64)
        || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || !matches!(ext, "mp4" | "webm")
    {
        return Err(invalid.into());
    }
    let full = database.asset_root().join(&path);
    if !full.is_file() {
        return Err("视频不在本机".into());
    }
    Ok(full.to_string_lossy().into_owned())
}

/// The Android camera or gallery leaves one video in a private cache file. It is
/// moved into the asset store, never copied, so a large recording needs no extra space.
#[cfg(target_os = "android")]
#[tauri::command(async)]
pub fn import_picked_video(app: tauri::AppHandle, database: State<Database>, graph_id: i64) -> Result<String> {
    use tauri::Manager;
    let file = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("video-in.bin");
    if database.current_id()? != graph_id {
        let _ = fs::remove_file(&file);
        return Err("当前图谱已切换".into());
    }
    video::adopt_video(&database, &file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_content_addressed_image_paths_are_readable() {
        for bad in ["assets/../notes.sqlite3", "notes.sqlite3", "assets/0123456789ab.sqlite3", "assets/0123456789AB.png", "assets/0123456789a.png"] {
            assert!(checked_asset_path(bad).is_err(), "{bad}");
        }
        assert!(checked_asset_path("assets/0123456789ab.png").is_ok());
    }

    #[test]
    fn picked_videos_are_checked_moved_and_deduplicated() {
        let root = std::env::temp_dir().join(format!("lf-video-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let result = std::panic::catch_unwind(|| {
            let database = Database::new(root.clone()).unwrap();
            let source = root.join("video-in.bin");
            // Not a video: refused, and the cache file is still removed.
            fs::write(&source, b"plain text, not a video").unwrap();
            assert!(video::adopt_video(&database, &source).is_err());
            assert!(!source.exists());
            fs::write(&source, b"").unwrap();
            assert!(video::adopt_video(&database, &source).is_err());
            // An MP4 is moved into the store under its content hash and registered once.
            let mp4 = b"\0\0\0\x18ftypmp42\0\0\0\0isommp42 frames";
            fs::write(&source, mp4).unwrap();
            let path = video::adopt_video(&database, &source).unwrap();
            assert!(path.starts_with("assets/") && path.ends_with(".mp4") && !source.exists());
            assert_eq!(fs::read(root.join(&path)).unwrap(), mp4);
            fs::write(&source, mp4).unwrap();
            assert_eq!(video::adopt_video(&database, &source).unwrap(), path);
            let rows = database.open().unwrap().query("SELECT mime FROM assets", &[], |r| r.text(0).unwrap()).unwrap();
            assert_eq!(rows, ["video/mp4"]);
        });
        let _ = fs::remove_dir_all(&root);
        result.unwrap();
    }
}
