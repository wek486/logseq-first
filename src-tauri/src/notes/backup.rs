use super::*;
use crate::assets::sha256::hex_digest_reader;
use std::{
    fs, io,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::Manager;

static BACKUP: Mutex<()> = Mutex::new(());
pub(super) fn lock() -> Result<MutexGuard<'static, ()>> {
    BACKUP.lock().map_err(|_| "备份服务不可用".into())
}
pub(super) fn checked_path(database: &Database, id: i64) -> Result<PathBuf> {
    if database.current_id()? != id {
        return Err("当前图谱已变化，请重新打开".into());
    }
    let path = database.path_for(id);
    if !path.is_file() {
        return Err("找不到图谱文件".into());
    }
    Ok(path)
}

fn io<T>(r: io::Result<T>) -> Result<T> {
    r.map_err(|e| e.to_string())
}
fn digest(path: &Path) -> Result<String> {
    io(hex_digest_reader(io(fs::File::open(path))?))
}
fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis() as u64)
}
fn folder(root: &Path, id: i64) -> PathBuf {
    root.join("backups").join(id.to_string())
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    kind: String,
    stamp: u64,
    size: u64,
    hash: String,
}
#[derive(Serialize)]
pub struct Status {
    hours: i64,
    keep: i64,
    failure: Option<String>,
    directory: String,
    entries: Vec<Entry>,
}

fn entries(dir: &Path) -> Result<Vec<Entry>> {
    let mut list = vec![];
    if !dir.exists() {
        return Ok(list);
    }
    for file in io(fs::read_dir(dir))? {
        let file = io(file)?;
        let name = file.file_name().to_string_lossy().into_owned();
        if !io(file.file_type())?.is_file() {
            continue;
        }
        let Some(stem) = name.strip_suffix(".sqlite3") else {
            continue;
        };
        let parts: Vec<_> = stem.split('-').collect();
        let [stamp, kind, hash] = parts.as_slice() else {
            continue;
        };
        let Ok(stamp) = stamp.parse::<u64>() else {
            continue;
        };
        if !matches!(*kind, "auto" | "manual" | "safety" | "sync")
            || hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            continue;
        }
        list.push(Entry {
            stamp,
            kind: kind.to_string(),
            hash: hash.to_string(),
            size: io(file.metadata())?.len(),
            name,
        });
    }
    list.sort_by_key(|e| std::cmp::Reverse(e.stamp));
    Ok(list)
}

fn status(path: &Path, dir: &Path) -> Result<Status> {
    let (hours, keep, failure) = Db::open(path)?
        .query(
            "SELECT hours,keep_count,failure FROM backup_preferences",
            &[],
            |r| (r.int(0), r.int(1), r.text(2)),
        )?
        .pop()
        .ok_or("无法读取备份设置")?;
    Ok(Status {
        hours,
        keep,
        failure,
        directory: dir.display().to_string(),
        entries: entries(dir)?,
    })
}

fn check(db: &Db) -> Result<()> {
    if db.query("PRAGMA integrity_check", &[], |r| {
        r.text(0).unwrap_or_default()
    })? != ["ok"]
        || !db
            .query("PRAGMA foreign_key_check", &[], |_| ())?
            .is_empty()
    {
        return Err("备份数据库完整性校验失败".into());
    }
    Ok(())
}

// Managed files are immutable. Store one copy per content hash across snapshots.
fn media(db: &Db, root: &Path, restoring: bool) -> Result<()> {
    let store = root.join("backups").join("assets");
    io(fs::create_dir_all(&store))?;
    let assets = root.join("assets");
    if restoring {
        io(fs::create_dir_all(&assets))?
    }
    let rows = db.query("SELECT rel_path,sha256,size_bytes FROM assets", &[], |r| {
        (
            r.text(0).unwrap_or_default(),
            r.text(1).unwrap_or_default(),
            r.int(2),
        )
    })?;
    for (rel, hash, size) in rows {
        let Some((stem, ext)) = rel.strip_prefix("assets/").and_then(|s| s.split_once('.')) else {
            return Err("附件路径无效".into());
        };
        if hash.len() != 64
            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
            || !matches!(stem.len(), 12 | 64)
            || !hash.starts_with(stem)
            || ext.is_empty()
            || !ext.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err("附件记录无效".into());
        }
        let live = root.join(&rel);
        let stored = store.join(&hash);
        let (from, to) = if restoring {
            (&stored, &live)
        } else {
            (&live, &stored)
        };
        if to.is_file() {
            if io(fs::metadata(to))?.len() != size as u64 || digest(to)? != hash {
                return Err(format!("已有文件与备份不符，未覆盖 {rel}"));
            }
            if restoring && digest(from)? != hash {
                return Err(format!("备份附件校验失败 {rel}"));
            }
            continue;
        }
        let tmp = to.with_extension(format!("{}.part", now()?));
        let result = (|| {
            let mut out = io(fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp))?;
            let mut input = fs::File::open(from).map_err(|e| format!("无法读取附件 {rel}，{e}"))?;
            let copied = io(io::copy(&mut input, &mut out))?;
            io(out.sync_all())?;
            drop(out);
            if copied != size as u64 || digest(&tmp)? != hash {
                return Err(format!("附件校验失败 {rel}"));
            }
            io(fs::rename(&tmp, to))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
    }
    Ok(())
}

pub(super) fn save(path: &Path, root: &Path, id: i64, kind: &str) -> Result<()> {
    let dir = folder(root, id);
    io(fs::create_dir_all(&dir))?;
    let stamp = now()?;
    let temp = dir.join(format!("{stamp}.part"));
    let result = (|| {
        Db::open(path)?.execute(
            "VACUUM INTO ?1",
            &[Text(temp.to_str().ok_or("备份路径无效")?)],
        )?;
        let copy = Db::open(&temp)?;
        check(&copy)?;
        media(&copy, root, false)?;
        drop(copy);
        let hash = digest(&temp)?;
        io(fs::rename(
            &temp,
            dir.join(format!("{stamp}-{kind}-{hash}.sqlite3")),
        ))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// Only prune older synchronization snapshots after the new one passed validation.
pub(super) fn before_sync(path: &Path, root: &Path, id: i64) -> Result<()> {
    save(path, root, id, "sync")?;
    let dir = folder(root, id);
    let state = status(path, &dir)?;
    for old in state.entries.iter().filter(|e| e.kind == "sync").skip(state.keep.max(1) as usize) {
        io(fs::remove_file(dir.join(&old.name)))?;
    }
    Ok(())
}

fn automatic(database: &Database) -> Result<()> {
    let _guard = lock()?;
    let id = database.current_id()?;
    let path = checked_path(database, id)?;
    let dir = folder(database.asset_root(), id);
    let state = status(&path, &dir)?;
    if state.hours == 0 {
        return Ok(());
    }
    if let Some(last) = state.entries.iter().find(|e| e.kind == "auto")
        && now()?.saturating_sub(last.stamp) < state.hours as u64 * 3600000
    {
        return Ok(());
    }
    let result = (|| {
        save(&path, database.asset_root(), id, "auto")?;
        for old in entries(&dir)?
            .iter()
            .filter(|e| e.kind == "auto")
            .skip(state.keep.max(1) as usize)
        {
            io(fs::remove_file(dir.join(&old.name)))?;
        }
        Ok(())
    })();
    Db::open(&path)?.execute(
        "UPDATE backup_preferences SET failure=?1",
        &[result.as_ref().err().map_or(Null, |s: &String| Text(s))],
    )?;
    result
}

pub fn start(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        loop {
            if let Err(e) = automatic(&app.state::<Database>()) {
                eprintln!("自动备份失败 {e}")
            }
            std::thread::sleep(Duration::from_secs(300));
        }
    });
}

#[cfg(desktop)]
#[tauri::command]
pub fn open_backup_folder(
    app: tauri::AppHandle,
    database: State<Database>,
    graph_id: i64,
) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    checked_path(&database, graph_id)?;
    let dir = folder(database.asset_root(), graph_id);
    io(fs::create_dir_all(&dir))?;
    app.opener()
        .open_path(dir.display().to_string(), None::<String>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn backup_status(database: State<Database>, graph_id: i64) -> Result<Status> {
    status(
        &checked_path(&database, graph_id)?,
        &folder(database.asset_root(), graph_id),
    )
}
#[tauri::command]
pub fn backup_settings(
    database: State<Database>,
    graph_id: i64,
    hours: i64,
    keep: i64,
) -> Result<()> {
    if ![0, 1, 6, 24, 168].contains(&hours) || !(1..=100).contains(&keep) {
        return Err("备份设置无效".into());
    }
    Db::open(&checked_path(&database, graph_id)?)?.execute(
        "UPDATE backup_preferences SET hours=?1,keep_count=?2",
        &[Int(hours), Int(keep)],
    )
}
#[tauri::command]
pub async fn backup_now(app: tauri::AppHandle, graph_id: i64) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let database = app.state::<Database>();
        let _guard = lock()?;
        save(
            &checked_path(&database, graph_id)?,
            database.asset_root(),
            graph_id,
            "manual",
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

fn recover(database: &Database, id: i64, name: &str, new_name: &str) -> Result<i64> {
    checked_path(database, id)?;
    let dir = folder(database.asset_root(), id);
    let entry = entries(&dir)?
        .into_iter()
        .find(|e| e.name == name)
        .ok_or("找不到该备份")?;
    let source = dir.join(entry.name);
    if digest(&source)? != entry.hash {
        return Err("备份文件校验失败，未恢复".into());
    }
    let db = Db::open(&source)?;
    check(&db)?;
    media(&db, database.asset_root(), true)?;
    drop(db);
    graphs::create_from(database, new_name, None, "", Some(&source))
}

#[tauri::command]
pub async fn restore_backup(
    app: tauri::AppHandle,
    graph_id: i64,
    name: String,
    new_name: String,
) -> Result<i64> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock()?;
        recover(&app.state::<Database>(), graph_id, &name, &new_name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(test: impl FnOnce(&Database, &Path) -> Result<()>) -> Result<()> {
        let base = std::env::temp_dir().join(format!(
            "logseq-backup-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        io(fs::create_dir(&base))?;
        let database = Database::new(base.clone())?;
        let result = test(&database, &base);
        io(fs::remove_dir_all(base))?;
        result
    }
    #[test]
    fn backup_restore_media_and_corruption() -> Result<()> {
        fixture(|database, root| {
            let db = database.open()?;
            let path = database.path()?;
            let dir = folder(root, 1);
            let hash = io(hex_digest_reader(&b"abc"[..]))?;
            let rel = format!("assets/{}.png", &hash[..12]);
            io(fs::create_dir(root.join("assets")))?;
            io(fs::write(root.join(&rel), b"abc"))?;
            db.execute(
                "INSERT INTO assets(rel_path,mime,size_bytes,sha256) VALUES(?1,'image/png',3,?2)",
                &[Text(&rel), Text(&hash)],
            )?;
            find_or_create_page(&db, "before")?;
            db.batch("INSERT INTO sync_meta(singleton,uid) VALUES(1,'original');
                      INSERT INTO sync_base(peer,title_lower,digest) VALUES('other','before','hash')")?;
            automatic(database)?;
            automatic(database)?;
            assert_eq!(entries(&dir)?.len(), 1);
            let item = entries(&dir)?.remove(0);
            find_or_create_page(&db, "after")?;
            save(&path, root, 1, "manual")?;
            assert_eq!(io(fs::read_dir(root.join("backups/assets")))?.count(), 1);
            io(fs::remove_file(root.join(&rel)))?;
            let new_id = recover(database, 1, &item.name, "Recovered")?;
            assert_eq!(io(fs::read(root.join(&rel)))?, b"abc");
            assert_eq!(database.current_id()?, 1);
            let sync_count = |graph: &Db| {
                graph.query(
                    "SELECT (SELECT count(*) FROM sync_meta)+(SELECT count(*) FROM sync_base)",
                    &[],
                    |row| row.int(0),
                )
            };
            assert_eq!(sync_count(&db)?, [2]);
            assert_eq!(sync_count(&Db::open(&database.path_for(new_id))?)?, [0]);
            assert_eq!(
                db.query("SELECT count(*) FROM pages", &[], |r| r.int(0))?,
                [2]
            );
            assert_eq!(
                Db::open(&database.path_for(new_id))?.query(
                    "SELECT title FROM pages",
                    &[],
                    |r| r.text(0).unwrap()
                )?,
                ["before"]
            );
            io(fs::write(dir.join(&item.name), b"bad"))?;
            assert!(recover(database, 1, &item.name, "broken").is_err());
            assert!(recover(database, 1, "../notes.sqlite3", "invalid").is_err());
            Ok(())
        })
    }
    #[test]
    fn retention_protects_manual_and_safety_copies() -> Result<()> {
        fixture(|database, root| {
            let path = database.path()?;
            let dir = folder(root, 1);
            database
                .open()?
                .batch("UPDATE backup_preferences SET keep_count=1")?;
            save(&path, root, 1, "manual")?;
            save(&path, root, 1, "safety")?;
            save(&path, root, 1, "auto")?;
            let old = entries(&dir)?
                .into_iter()
                .find(|e| e.kind == "auto")
                .unwrap();
            io(fs::rename(
                dir.join(old.name),
                dir.join(format!("1-auto-{}.sqlite3", old.hash)),
            ))?;
            automatic(database)?;
            let files = entries(&dir)?;
            assert_eq!(files.len(), 3);
            for kind in ["auto", "manual", "safety"] {
                assert!(files.iter().any(|f| f.kind == kind && f.stamp > 1));
            }
            Ok(())
        })
    }
    #[test]
    fn schedule_and_failure() -> Result<()> {
        fixture(|database, root| {
            let db = database.open()?;
            db.batch("UPDATE backup_preferences SET hours=0")?;
            automatic(database)?;
            assert!(entries(&folder(root, 1))?.is_empty());
            db.batch("UPDATE backup_preferences SET hours=1;
                INSERT INTO assets(rel_path,mime,size_bytes,sha256) VALUES('assets/aaaaaaaaaaaa.png','image/png',3,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')")?;
            assert!(automatic(database).is_err());
            let s = status(&database.path()?, &folder(root, 1))?;
            assert!(s.entries.is_empty() && s.failure.is_some());
            Ok(())
        })
    }
}
