use super::*;

#[derive(Serialize, serde::Deserialize, Default)]
pub struct PageDecor {
    icon: String,
    properties: Vec<Property>,
}

#[derive(Serialize, serde::Deserialize)]
struct Property { name: String, value: String }

#[derive(Serialize, serde::Deserialize, Default)]
pub struct BlockDecor {
    color: Option<String>,
    heading: Option<u8>,
    icon: String,
    numbered: bool,
    reactions: Vec<String>,
}

#[derive(Serialize)]
pub struct NoteDecor {
    pages: HashMap<i64, PageDecor>,
    blocks: HashMap<i64, BlockDecor>,
}

fn json<T: serde::de::DeserializeOwned>(source: String) -> Result<T> {
    serde_json::from_str(&source).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_note_decor(database: State<Database>, page_ids: Vec<i64>) -> Result<NoteDecor> {
    let db = database.open()?;
    let mut result = NoteDecor { pages: HashMap::new(), blocks: HashMap::new() };
    for batch in page_ids.chunks(100) {
        let parameters = batch.iter().copied().map(Int).collect::<Vec<_>>();
        let slots = vec!["?"; batch.len()].join(",");
        for (id, data) in db.query(
            &format!("SELECT page_id,data FROM page_decor WHERE page_id IN ({slots})"),
            &parameters, |r| (r.int(0), r.text(1).unwrap_or_default()),
        )? { result.pages.insert(id, json(data)?); }
        for (id, data) in db.query(
            &format!("SELECT block_id,data FROM block_decor d JOIN blocks b ON b.id=d.block_id WHERE b.page_id IN ({slots})"),
            &parameters, |r| (r.int(0), r.text(1).unwrap_or_default()),
        )? { result.blocks.insert(id, json(data)?); }
    }
    Ok(result)
}

#[tauri::command]
pub fn set_page_decor(database: State<Database>, id: i64, mut decor: PageDecor) -> Result<()> {
    decor.icon = decor.icon.trim().chars().take(8).collect();
    let mut names = BTreeSet::new();
    for property in &mut decor.properties {
        property.name = property.name.trim().to_owned();
        if property.name.is_empty() || !names.insert(property.name.to_lowercase()) {
            return Err("属性名称不能为空或重复".into());
        }
    }
    let data = serde_json::to_string(&decor).map_err(|e| e.to_string())?;
    database.open()?.execute(
        "INSERT INTO page_decor(page_id,data) VALUES(?1,?2)
         ON CONFLICT(page_id) DO UPDATE SET data=excluded.data", &[Int(id), Text(&data)],
    )?;
    Ok(())
}

#[derive(serde::Deserialize)]
pub struct BlockDecorUpdate { id: i64, decor: BlockDecor }

#[tauri::command]
pub fn set_block_decor(database: State<Database>, updates: Vec<BlockDecorUpdate>) -> Result<()> {
    let db = database.open()?;
    db.transaction(|| {
        for BlockDecorUpdate { id, decor } in updates {
            let data = serde_json::to_string(&decor).map_err(|e| e.to_string())?;
            db.execute(
                "INSERT INTO block_decor(block_id,data) VALUES(?1,?2)
                 ON CONFLICT(block_id) DO UPDATE SET data=excluded.data", &[Int(id), Text(&data)],
            )?;
        }
        Ok(())
    })
}

#[tauri::command]
pub fn find_block_page(database: State<Database>, id: i64) -> Result<Option<i64>> {
    Ok(database.open()?.query(
        "SELECT b.page_id FROM blocks b JOIN active_pages p ON b.page_id=p.id WHERE b.id=?1",
        &[Int(id)], |r| r.int(0),
    )?.pop())
}

#[tauri::command]
pub fn delete_block_subtrees(database: State<Database>, page_id: i64, ids: Vec<i64>) -> Result<()> {
    let db = database.open()?;
    db.transaction(|| delete_subtrees(&db, page_id, &ids))
}

fn delete_subtrees(db: &Db, page_id: i64, ids: &[i64]) -> Result<()> {
    let before = page_blocks(db, page_id)?;
    let selected: BTreeSet<_> = ids.iter().copied().collect();
    if !selected.iter().all(|id| before.iter().any(|block| block.id == *id)) {
        return Err("有选中的块不在当前页面".into());
    }
    for id in ids {
        db.execute("DELETE FROM blocks WHERE id=?1 AND page_id=?2", &[Int(*id), Int(page_id)])?;
    }
    let mut positions = HashMap::new();
    for block in page_blocks(db, page_id)? {
        let position = positions.entry(block.parent_id).or_insert(0);
        if block.position != *position {
            db.execute("UPDATE blocks SET position=?2 WHERE id=?1", &[Int(block.id), Int(*position)])?;
        }
        *position += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_subtrees_removes_decor_and_compacts_the_remaining_siblings() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let page = find_or_create_page(&db, "Outline")?;
        let parent = insert_block(&db, page.id, None, None)?;
        let child = insert_block(&db, page.id, None, Some(parent.id))?;
        let sibling = insert_block(&db, page.id, None, None)?;
        db.execute("INSERT INTO block_decor VALUES (?1,'{}')", &[Int(child.id)])?;
        db.transaction(|| delete_subtrees(&db, page.id, &[parent.id, child.id]))?;
        let remaining = page_blocks(&db, page.id)?;
        assert_eq!(remaining.len(), 1);
        assert_eq!((remaining[0].id, remaining[0].position), (sibling.id, 0));
        assert!(db.query("SELECT block_id FROM block_decor", &[], |row| row.int(0))?.is_empty());
        Ok(())
    }
}
