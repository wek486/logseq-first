//! The Android picker copies only JSON to/from these two app-private cache files.
use super::*;
use std::fs;
#[cfg(target_os = "android")]
use tauri::Manager;

const LIMIT: u64 = 64 * 1024 * 1024;

fn prepare(database: &Database, graph_id: i64, cache: &Path) -> Result<()> {
    let _guard = backup::lock()?;
    let db = Db::open(&backup::checked_path(database, graph_id)?)?;
    let data = sync::export_json(&db)?;
    if data.len() as u64 > LIMIT {
        return Err("导出的笔记超过 64 MiB".into());
    }
    fs::write(cache.join("notes-out.json"), data).map_err(|e| e.to_string())
}

fn import(database: &Database, name: &str, cache: &Path) -> Result<i64> {
    let _guard = backup::lock()?;
    let path = cache.join("notes-in.json");
    let result = (|| {
        if fs::metadata(&path).map_err(|e| e.to_string())?.len() > LIMIT {
            return Err("导入文件超过 64 MiB".into());
        }
        let data = fs::read(&path).map_err(|e| e.to_string())?;
        graphs::create_initialized(database, name, None, |db| sync::import_json(db, &data))
    })();
    let _ = fs::remove_file(path);
    result
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn prepare_portable_export(app: tauri::AppHandle, graph_id: i64) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        prepare(&app.state::<Database>(), graph_id, &cache)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn import_portable_graph(app: tauri::AppHandle, new_name: String) -> Result<i64> {
    tauri::async_runtime::spawn_blocking(move || {
        let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        import(&app.state::<Database>(), &new_name, &cache)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_import_is_atomic_and_preserves_active_graph() -> Result<()> {
        let root = std::env::temp_dir().join(format!("portable-notes-{}", std::process::id()));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        let result = (|| {
            let db = Database::new(root.clone())?;
            let page = find_or_create_page(&db.open()?, "移动笔记")?.id;
            let block = insert_block(&db.open()?, page, None, None)?;
            save_block(&db.open()?, block.id, "你好", false, None)?;
            assert!(prepare(&db, 2, &root).is_err());
            prepare(&db, 1, &root)?;
            let input = root.join("notes-in.json");
            fs::write(&input, b"SQLite format 3\0").map_err(|e| e.to_string())?;
            assert!(import(&db, "恢复", &root).is_err());
            assert!(!input.exists() && !db.path_for(2).exists());
            fs::rename(root.join("notes-out.json"), &input).map_err(|e| e.to_string())?;
            let id = import(&db, "恢复", &root)?;
            assert_eq!(id, 2);
            assert_eq!(db.current_id()?, 1);
            assert!(!input.exists());
            let copy = Db::open(&db.path_for(id))?;
            assert_eq!(
                copy.query("SELECT content FROM blocks", &[], |r| r.text(0).unwrap())?,
                ["你好"]
            );
            Ok(())
        })();
        fs::remove_dir_all(root).map_err(|e| e.to_string())?;
        result
    }
}
