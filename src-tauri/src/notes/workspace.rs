use super::*;

#[derive(Serialize)]
pub struct PageMenus {
    favorites: Vec<Page>,
    trash: Vec<Page>,
}

#[tauri::command]
pub fn list_page_menus(database: State<Database>) -> Result<PageMenus> {
    let db = database.open()?;
    Ok(PageMenus {
        favorites: db.query(
            "SELECT p.id,p.title,p.journal_day FROM favorite_pages f JOIN active_pages p ON p.id=f.page_id
             ORDER BY p.title_lower", &[], Page::read,
        )?,
        trash: db.query(
            "SELECT p.id,p.title,p.journal_day FROM trashed_pages t JOIN pages p ON p.id=t.page_id
             ORDER BY t.trashed_at DESC,p.id DESC", &[], Page::read,
        )?,
    })
}

#[tauri::command]
pub fn set_page_favorite(database: State<Database>, id: i64, favorite: bool) -> Result<()> {
    let db = database.open()?;
    let sql = if favorite {
        "INSERT OR IGNORE INTO favorite_pages(page_id) SELECT id FROM active_pages WHERE id=?1"
    } else {
        "DELETE FROM favorite_pages WHERE page_id=?1"
    };
    db.execute(sql, &[Int(id)])?;
    Ok(())
}

#[tauri::command]
pub fn move_page_to_trash(database: State<Database>, id: i64, today: String) -> Result<()> {
    trash_page(&database.open()?, id, &today)
}

fn trash_page(db: &Db, id: i64, today: &str) -> Result<()> {
    db.transaction(|| {
        let page = db.query("SELECT id,title,journal_day FROM active_pages WHERE id=?1", &[Int(id)], Page::read)?
            .pop().ok_or("页面不存在")?;
        if page.journal_day.as_deref() == Some(today) {
            return Err("今天的日志不能移入回收站".into());
        }
        db.execute("INSERT INTO trashed_pages(page_id) VALUES (?1)", &[Int(id)])?;
        Ok(())
    })
}

#[tauri::command]
pub fn restore_trashed_page(database: State<Database>, id: i64) -> Result<()> {
    database.open()?.execute("DELETE FROM trashed_pages WHERE page_id=?1", &[Int(id)])?;
    Ok(())
}

#[cfg(desktop)]
#[derive(Serialize)]
pub struct ExportPage { page: Page, blocks: Vec<Block> }

#[cfg(desktop)]
#[tauri::command]
pub fn export_note_graph(database: State<Database>) -> Result<Vec<ExportPage>> {
    let db = database.open()?;
    let pages = db.query("SELECT id,title,journal_day FROM active_pages ORDER BY title_lower", &[], Page::read)?;
    pages.into_iter().map(|page| Ok(ExportPage { blocks: page_blocks(&db, page.id)?, page })).collect()
}

#[derive(serde::Deserialize)]
pub struct ImportBlock { depth: usize, content: String }

#[derive(serde::Deserialize)]
pub struct ImportPage { title: String, journal_day: Option<String>, blocks: Vec<ImportBlock> }

#[cfg(desktop)]
#[tauri::command]
pub fn import_note_pages(database: State<Database>, pages: Vec<ImportPage>, day: String) -> Result<usize> {
    let db = database.edit()?;
    db.transaction(|| import_pages(&db, pages, &day))
}

pub(super) fn import_pages(db: &Db, pages: Vec<ImportPage>, day: &str) -> Result<usize> {
    let count = pages.len();
    for item in pages {
        let page = find_or_create_page(db, &item.title)?;
        if !db.query("SELECT 1 FROM trashed_pages WHERE page_id=?1", &[Int(page.id)], |_| ())?.is_empty() {
            return Err(format!("请先恢复回收站里的「{}」", page.title));
        }
        if let Some(journal_day) = item.journal_day.filter(|value| value == &page.title) {
            let valid = db.query("SELECT date(?1) = ?1 AND length(?1)=10", &[Text(&journal_day)], |r| r.int(0))?[0] == 1;
            if !valid { return Err("导入文件包含无效的日志日期".into()); }
            db.execute("UPDATE pages SET is_journal=1,journal_day=?1 WHERE id=?2 AND is_journal=0",
                &[Text(&journal_day), Int(page.id)])?;
        }
        let mut parents = Vec::new();
        for block in item.blocks {
            if block.depth > parents.len() { return Err("导入文件的块缩进无效".into()); }
            parents.truncate(block.depth);
            let inserted = insert_block(db, page.id, None, parents.last().copied())?;
            save_block(db, inserted.id, &block.content, false, Some(day))?;
            parents.push(inserted.id);
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trash_keeps_data_and_import_preserves_hierarchy() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        db.transaction(|| import_pages(&db, vec![ImportPage {
            title: "Example".into(), journal_day: None,
            blocks: vec![ImportBlock { depth: 0, content: "A".into() },
                         ImportBlock { depth: 1, content: "TODO B".into() }],
        }], "2026-11-30"))?;
        let page = find_or_create_page(&db, "Example")?;
        let blocks = page_blocks(&db, page.id)?;
        assert_eq!(blocks[1].parent_id, Some(blocks[0].id));
        assert_eq!(blocks[1].marker.as_deref(), Some("TODO"));
        trash_page(&db, page.id, "2026-11-30")?;
        assert!(db.query("SELECT id FROM active_pages", &[], |r| r.int(0))?.is_empty());
        assert_eq!(page_blocks(&db, page.id)?.len(), 2);
        db.execute("DELETE FROM trashed_pages WHERE page_id=?1", &[Int(page.id)])?;
        assert_eq!(db.query("SELECT id FROM active_pages", &[], |r| r.int(0))?, [page.id]);
        Ok(())
    }
}
