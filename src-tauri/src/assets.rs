mod clipboard;
pub(crate) mod sha256;
pub mod video;

use crate::notes::Database;
use crate::sqlite::{
    Db, Result,
    Value::{Int, Text},
};
use std::{fs, io::ErrorKind, path::Path};
use tauri::{
    State,
    ipc::{InvokeBody, Request},
};

#[tauri::command(async)]
pub fn save_asset(database: State<Database>, request: Request<'_>) -> Result<String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("没有收到图片数据".into());
    };
    save_image(&database.open()?, database.asset_root(), bytes)
}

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

fn image_format(bytes: &[u8]) -> Result<(&'static str, &'static str)> {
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

fn save_image(db: &Db, directory: &Path, bytes: &[u8]) -> Result<String> {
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
