use super::*;

// Each editing command owns one connection and one transaction. Capture once per
// affected page, even for cascades, bulk operations and cross-page moves.
impl Database {
    pub(crate) fn edit(&self) -> Result<Db> {
        let db = self.open()?;
        install(&db)?;
        Ok(db)
    }
}

fn install(db: &Db) -> Result<()> {
    db.batch("CREATE TEMP TABLE touched(page_id INTEGER PRIMARY KEY, restoring INTEGER DEFAULT 0);
      CREATE TEMP TRIGGER snapshot AFTER INSERT ON touched BEGIN
        INSERT INTO page_versions(page_id,before_restore) VALUES(NEW.page_id,NEW.restoring);
        INSERT INTO version_blocks(version_id,id,parent_id,position,content,collapsed)
          SELECT (SELECT max(id) FROM page_versions WHERE page_id=NEW.page_id),
                 id,parent_id,position,content,collapsed FROM blocks WHERE page_id=NEW.page_id;
        DELETE FROM page_versions WHERE id IN
          (SELECT id FROM page_versions WHERE page_id=NEW.page_id ORDER BY id DESC LIMIT -1 OFFSET 50);
      END;
      CREATE TEMP TRIGGER capture_insert BEFORE INSERT ON main.blocks BEGIN
        INSERT OR IGNORE INTO touched(page_id) VALUES(NEW.page_id);
      END;
      CREATE TEMP TRIGGER capture_delete BEFORE DELETE ON main.blocks BEGIN
        INSERT OR IGNORE INTO touched(page_id) VALUES(OLD.page_id);
      END;
      CREATE TEMP TRIGGER capture_update BEFORE UPDATE ON main.blocks
      WHEN OLD.content IS NOT NEW.content OR OLD.parent_id IS NOT NEW.parent_id
        OR OLD.position<>NEW.position OR OLD.page_id<>NEW.page_id
      BEGIN
        INSERT OR IGNORE INTO touched(page_id) VALUES(OLD.page_id);
        INSERT OR IGNORE INTO touched(page_id) VALUES(NEW.page_id);
      END;")
}

#[derive(Serialize)]
pub struct Version {
    id: i64,
    saved_at: i64,
    before_restore: bool,
    count: i64,
}
#[derive(Serialize)]
pub struct History {
    versions: Vec<Version>,
    blocks: Vec<Block>,
}

fn read(db: &Db, page: i64, version: i64) -> Result<Vec<Block>> {
    if db
        .query(
            "SELECT 1 FROM page_versions v JOIN active_pages p ON p.id=v.page_id
        WHERE v.id=?1 AND v.page_id=?2",
            &[Int(version), Int(page)],
            |_| (),
        )?
        .is_empty()
    {
        return Err("版本已过期或页面不可用，请重新打开历史记录".into());
    }
    db.query(
        "SELECT id,?2,parent_id,position,content,NULL,collapsed FROM version_blocks
        WHERE version_id=?1 ORDER BY parent_id,position,id",
        &[Int(version), Int(page)],
        Block::read,
    )
}

#[tauri::command]
pub fn page_history(
    database: State<Database>,
    page_id: i64,
    version: Option<i64>,
) -> Result<History> {
    let db = database.open()?;
    let versions=db.query("SELECT id,saved_at,before_restore,(SELECT count(*) FROM version_blocks WHERE version_id=v.id)
        FROM page_versions v WHERE page_id=?1 ORDER BY id DESC", &[Int(page_id)], |r|Version{
        id:r.int(0),saved_at:r.int(1),before_restore:r.int(2)!=0,count:r.int(3)
    })?;
    let blocks = match version.or_else(|| versions.first().map(|v| v.id)) {
        Some(id) => read(&db, page_id, id)?,
        None => vec![],
    };
    Ok(History { versions, blocks })
}

fn restore(db: &Db, page: i64, version: i64, day: &str) -> Result<()> {
    db.transaction(|| {
        let blocks = read(db, page, version)?;
        db.execute(
            "INSERT INTO touched(page_id,restoring) VALUES(?1,1)",
            &[Int(page)],
        )?;
        // Detach children before deletion so retained blocks keep their metadata.
        db.execute(
            "UPDATE blocks SET parent_id=NULL WHERE page_id=?1",
            &[Int(page)],
        )?;
        let keep: BTreeSet<_> = blocks.iter().map(|b| b.id).collect();
        for old in page_blocks(db, page)? {
            if !keep.contains(&old.id) {
                db.execute("DELETE FROM blocks WHERE id=?1", &[Int(old.id)])?;
            }
        }
        for b in &blocks {
            db.execute(
                "INSERT OR IGNORE INTO blocks(id,page_id,position) VALUES(?1,?2,?3)",
                &[Int(b.id), Int(page), Int(b.position)],
            )?;
            if get_block(db, b.id)?.page_id != page {
                return Err("原块已移动到其他页面，已取消恢复以保护其他页面".into());
            }
        }
        for b in &blocks {
            if b.parent_id.is_some_and(|id| !keep.contains(&id)) {
                return Err("历史块层级不完整".into());
            }
            db.execute(
                "UPDATE blocks SET position=?2,parent_id=?3 WHERE id=?1",
                &[Int(b.id), Int(b.position), b.parent_id.map_or(Null, Int)],
            )?;
            save_block(db, b.id, &b.content, b.collapsed, Some(day))?;
        }
        Ok(())
    })
}

#[tauri::command]
pub async fn restore_version(
    app: tauri::AppHandle,
    graph_id: i64,
    page_id: i64,
    version: i64,
    day: String,
) -> Result<()> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let database = app.state::<Database>();
        let _guard = backup::lock()?;
        let path = backup::checked_path(&database, graph_id)?;
        let db = Db::open(&path)?;
        install(&db)?;
        backup::save(&path, database.asset_root(), graph_id, "safety")?;
        restore(&db, page_id, version, &day)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_tree_and_reverse_restore() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let p = find_or_create_page(&db, "A")?.id;
        let parent = insert_block(&db, p, None, None)?.id;
        let child = insert_block(&db, p, None, Some(parent))?.id;
        save_block(&db, parent, "[[Rust]] #card", true, None)?;
        save_block(&db, child, "TODO abc", false, None)?;
        install(&db)?;
        db.transaction(|| db.execute("DELETE FROM blocks WHERE id=?1", &[Int(parent)]))?;
        assert_eq!(read(&db, p, 1)?.len(), 2);
        assert!(read(&db, p + 1, 1).is_err());
        db.batch("DELETE FROM touched")?;
        restore(&db, p, 1, "2026-12-19")?;
        assert_eq!(get_block(&db, child)?.parent_id, Some(parent));
        assert_eq!(get_block(&db, child)?.marker.as_deref(), Some("TODO"));
        assert!(get_block(&db, parent)?.collapsed);
        assert_eq!(
            db.query("SELECT count(*) FROM cards", &[], |r| r.int(0))?,
            [1]
        );
        assert_eq!(
            db.query("SELECT count(*) FROM links", &[], |r| r.int(0))?,
            [2]
        );
        db.batch("DELETE FROM touched")?;
        restore(&db, p, 2, "2026-12-19")?;
        assert!(page_blocks(&db, p)?.is_empty());
        Ok(())
    }

    #[test]
    fn cross_page_move_is_captured_and_conflicting_restore_rolls_back() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let a = find_or_create_page(&db, "A")?.id;
        let b = find_or_create_page(&db, "B")?.id;
        let moved = insert_block(&db, a, None, None)?.id;
        let target = insert_block(&db, b, None, None)?.id;
        install(&db)?;
        db.transaction(|| move_block_to(&db, moved, Some(target), 0))?;
        assert_eq!(
            db.query("SELECT count(*) FROM page_versions", &[], |r| r.int(0))?,
            [2]
        );
        let version = db.query(
            "SELECT id FROM page_versions WHERE page_id=?1",
            &[Int(a)],
            |r| r.int(0),
        )?[0];
        db.batch("DELETE FROM touched")?;
        let fresh = db.transaction(|| insert_block(&db, a, None, None))?.id;
        db.batch("DELETE FROM touched")?;
        assert!(restore(&db, a, version, "2026-12-19").is_err());
        assert_eq!(get_block(&db, moved)?.page_id, b);
        assert_eq!(get_block(&db, fresh)?.page_id, a);
        assert_eq!(
            db.query(
                "SELECT count(*) FROM page_versions WHERE before_restore=1",
                &[],
                |r| r.int(0)
            )?,
            [0]
        );
        Ok(())
    }

    #[test]
    fn single_snapshot_per_edit_and_retention() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let p = find_or_create_page(&db, "A")?.id;
        let id = insert_block(&db, p, None, None)?.id;
        install(&db)?;
        for n in 1..=53 {
            db.batch("DELETE FROM touched")?;
            db.transaction(|| {
                save_block(&db, id, "working", false, None)?;
                save_block(&db, id, &n.to_string(), false, None)?;
                Ok(())
            })?;
        }
        assert_eq!(
            db.query("SELECT count(*) FROM page_versions", &[], |r| r.int(0))?,
            [50]
        );
        assert_eq!(read(&db, p, 53)?[0].content, "52");
        assert!(read(&db, p, 3).is_err());
        db.batch("DELETE FROM touched")?;
        restore(&db, p, 4, "2026-12-19")?;
        assert_eq!(get_block(&db, id)?.content, "3");
        Ok(())
    }
}
