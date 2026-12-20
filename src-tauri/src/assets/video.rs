#[cfg(desktop)]
use super::clipboard::clipboard_paths;
use super::{AssetInfo, register_asset, sha256};
use crate::{
    notes::Database,
    sqlite::{Db, Result},
};
#[cfg(desktop)]
use std::{collections::HashMap, io::Write, sync::Mutex};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(desktop)]
use tauri::{
    State,
    ipc::{InvokeBody, Request},
};

#[cfg(desktop)]
const CHUNK_LIMIT: usize = 4 * 1024 * 1024;
/// Largest video accepted from the phone camera, the gallery or a sync peer.
pub(crate) const VIDEO_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
static NEXT_IMPORT: AtomicU64 = AtomicU64::new(1);

#[cfg(desktop)]
#[derive(Default)]
pub struct VideoImports(Mutex<HashMap<u64, PendingVideo>>);

/// Video type from the first bytes of a file: MP4 (any ISO base media `ftyp`) or WebM.
pub(crate) fn video_format(header: &[u8]) -> Option<(&'static str, &'static str)> {
    Format::sniff(header).map(Format::asset_type)
}

#[derive(Clone, Copy)]
enum Format {
    Mp4,
    Webm,
}

impl Format {
    fn sniff(header: &[u8]) -> Option<Self> {
        if header.get(4..8) == Some(b"ftyp") {
            Some(Self::Mp4)
        } else if header.starts_with(b"\x1a\x45\xdf\xa3") && header.windows(7).any(|word| word == b"\x42\x82\x84webm") {
            Some(Self::Webm)
        } else {
            None
        }
    }

    #[cfg(desktop)]
    fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("mp4") {
            Some(Self::Mp4)
        } else if extension.eq_ignore_ascii_case("webm") {
            Some(Self::Webm)
        } else {
            None
        }
    }

    fn asset_type(self) -> (&'static str, &'static str) {
        match self {
            Self::Mp4 => ("mp4", "video/mp4"),
            Self::Webm => ("webm", "video/webm"),
        }
    }

    fn validate(self, path: &Path) -> Result<()> {
        let file = io_result(File::open(path))?;
        let mut header = Vec::with_capacity(4096);
        io_result(file.take(4096).read_to_end(&mut header))?;
        if Self::sniff(&header).is_some_and(|found| found.asset_type() == self.asset_type()) {
            Ok(())
        } else {
            Err("文件内容与视频格式不匹配".into())
        }
    }
}

struct PendingVideo {
    path: PathBuf,
    database_path: PathBuf,
    format: Format,
    size: u64,
    written: u64,
}

impl PendingVideo {
    fn create(database: &Database, format: Format, size: u64) -> Result<(u64, Self)> {
        if size == 0 || size > i64::MAX as u64 {
            return Err("视频文件大小无效".into());
        }
        let id = NEXT_IMPORT.fetch_add(1, Ordering::Relaxed);
        let database_path = database.path()?;
        let staging = database.asset_root().join(".video-imports");
        io_result(fs::create_dir_all(&staging))?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = staging.join(format!("{time}-{}-{id}.part", std::process::id()));
        io_result(OpenOptions::new().write(true).create_new(true).open(&path))?;
        Ok((
            id,
            Self {
                path,
                database_path,
                format,
                size,
                written: 0,
            },
        ))
    }

    #[cfg(desktop)]
    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        let size = bytes.len() as u64;
        if bytes.is_empty() || bytes.len() > CHUNK_LIMIT || size > self.size - self.written {
            return Err("视频文件分段大小无效".into());
        }
        let mut file = io_result(OpenOptions::new().append(true).open(&self.path))?;
        io_result(file.write_all(bytes))?;
        self.written += size;
        Ok(())
    }

    fn save(&self, database: &Database) -> Result<String> {
        if self.written != self.size || io_result(fs::metadata(&self.path))?.len() != self.size {
            return Err("视频文件未传输完整".into());
        }
        self.format.validate(&self.path)?;
        let hash = io_result(sha256::hex_digest_reader(io_result(File::open(
            &self.path,
        ))?))?;
        let directory = database.asset_root();
        io_result(fs::create_dir_all(directory.join("assets")))?;
        let (extension, mime) = self.format.asset_type();
        let info = AssetInfo {
            extension,
            mime,
            size: self.size as i64,
            hash: &hash,
        };
        register_asset(
            &Db::open(&self.database_path)?,
            directory,
            info,
            |destination| match File::open(destination) {
                Ok(file) => Ok(io_result(file.metadata())?.len() == self.size
                    && io_result(sha256::hex_digest_reader(file))? == hash),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    io_result(fs::rename(&self.path, destination))?;
                    Ok(true)
                }
                Err(error) => Err(error.to_string()),
            },
        )
    }
}

impl Drop for PendingVideo {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn io_result<T>(result: io::Result<T>) -> Result<T> {
    result.map_err(|error| error.to_string())
}

/// Register a finished video file (camera recording or gallery copy) as an asset.
/// The source is moved, not copied, and is gone afterwards whatever the outcome.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn adopt_video(database: &Database, source: &Path) -> Result<String> {
    let result = (|| {
        let size = fs::metadata(source).map_err(|_| "没有收到视频")?.len();
        if size == 0 {
            return Err("没有收到视频".into());
        }
        if size > VIDEO_LIMIT {
            return Err("视频超过 2 GiB，请录制或选择较短的视频".into());
        }
        let mut header = Vec::with_capacity(4096);
        io_result(io_result(File::open(source))?.take(4096).read_to_end(&mut header))?;
        let format = Format::sniff(&header).ok_or("仅支持 MP4 和 WebM 视频")?;
        let (_, mut video) = PendingVideo::create(database, format, size)?;
        let _ = fs::remove_file(&video.path);
        io_result(fs::rename(source, &video.path))?;
        video.written = size;
        video.save(database)
    })();
    let _ = fs::remove_file(source);
    result
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn begin_video_import(
    database: State<Database>,
    imports: State<VideoImports>,
    name: String,
    size: u64,
) -> Result<u64> {
    let format = Format::from_path(Path::new(&name)).ok_or("仅支持 MP4 和 WebM 视频")?;
    let (id, video) = PendingVideo::create(&database, format, size)?;
    imports
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .insert(id, video);
    Ok(id)
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn append_video_import(imports: State<VideoImports>, request: Request<'_>) -> Result<()> {
    let id = request
        .headers()
        .get("x-video-import")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or("缺少视频导入编号")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("没有收到视频数据".into());
    };
    let mut pending = imports.0.lock().map_err(|error| error.to_string())?;
    let result = pending.get_mut(&id).ok_or("视频导入已结束")?.append(bytes);
    if result.is_err() {
        pending.remove(&id);
    }
    result
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn finish_video_import(
    database: State<Database>,
    imports: State<VideoImports>,
    id: u64,
) -> Result<String> {
    let video = imports
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&id)
        .ok_or("视频导入已结束")?;
    video.save(&database)
}

#[cfg(desktop)]
#[tauri::command]
pub fn cancel_video_import(imports: State<VideoImports>, id: u64) -> Result<()> {
    imports
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&id);
    Ok(())
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn copy_clipboard_video(
    database: State<Database>,
    name: Option<String>,
    size: Option<u64>,
) -> Result<Option<String>> {
    for source in clipboard_paths() {
        let Some(format) = Format::from_path(&source) else {
            continue;
        };
        if name
            .as_ref()
            .is_some_and(|name| source.file_name() != Some(name.as_ref()))
        {
            continue;
        }
        let metadata = match fs::metadata(&source) {
            Ok(metadata)
                if metadata.is_file() && size.is_none_or(|size| size == metadata.len()) =>
            {
                metadata
            }
            _ => continue,
        };
        let (_, mut video) =
            PendingVideo::create(&database, format, metadata.len())?;
        video.written = io_result(fs::copy(source, &video.path))?;
        return video.save(&database).map(Some);
    }
    Ok(None)
}
