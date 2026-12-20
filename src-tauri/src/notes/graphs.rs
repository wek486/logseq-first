use super::*;
use std::{fs, sync::Mutex};

pub struct Database {
    root: PathBuf,
    selected: Mutex<i64>,
}

#[derive(Serialize)]
pub struct GraphInfo { id: i64, name: String }

#[derive(Serialize)]
pub struct GraphList { active_id: i64, graphs: Vec<GraphInfo> }

impl Database {
    pub fn new(root: PathBuf) -> Result<Self> {
        let registry = Db::open(&root.join("graphs.sqlite3"))?;
        registry.batch(
            "CREATE TABLE IF NOT EXISTS graphs(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL COLLATE NOCASE UNIQUE);
             CREATE TABLE IF NOT EXISTS graph_selection(singleton INTEGER PRIMARY KEY CHECK(singleton=1),
               graph_id INTEGER NOT NULL REFERENCES graphs(id));
             INSERT OR IGNORE INTO graphs(id,name) VALUES(1,'Demo');
             INSERT OR IGNORE INTO graph_selection(singleton,graph_id) VALUES(1,1);",
        )?;
        let selected = registry.query("SELECT graph_id FROM graph_selection", &[], |row| row.int(0))?[0];
        let database = Self { root, selected: Mutex::new(selected) };
        let path = database.path_for(selected);
        if selected != 1 && !path.is_file() { return Err("找不到所选图谱的数据库文件".into()); }
        init(&path)?;
        Ok(database)
    }

    pub(super) fn registry(&self) -> Result<Db> { Db::open(&self.root.join("graphs.sqlite3")) }

    pub(super) fn path_for(&self, id: i64) -> PathBuf {
        if id == 1 { self.root.join("notes.sqlite3") }
        else { self.root.join("graphs").join(format!("{id}.sqlite3")) }
    }

    pub(crate) fn current_id(&self) -> Result<i64> {
        self.selected.lock().map(|id| *id).map_err(|_| "无法读取当前图谱".into())
    }

    pub fn path(&self) -> Result<PathBuf> {
        Ok(self.path_for(self.current_id()?))
    }

    pub fn open(&self) -> Result<Db> { Db::open(&self.path()?) }

    pub fn asset_root(&self) -> &Path { &self.root }
}

#[cfg(desktop)]
pub(super) fn graph_name(database: &Database, id: i64) -> Result<String> {
    database.registry()?
        .query("SELECT name FROM graphs WHERE id=?1", &[Int(id)], |r| r.text(0).unwrap_or_default())?
        .pop()
        .ok_or_else(|| "图谱不存在".into())
}

#[tauri::command]
pub fn list_workspace_graphs(database: State<Database>) -> Result<GraphList> {
    let id = *database.selected.lock().map_err(|_| "无法读取当前图谱")?;
    let graphs = database.registry()?.query("SELECT id,name FROM graphs ORDER BY id", &[], |row| GraphInfo {
        id: row.int(0), name: row.text(1).unwrap_or_default(),
    })?;
    Ok(GraphList { active_id: id, graphs })
}

#[tauri::command]
pub fn create_workspace_graph(
    database: State<Database>, name: String, pages: Option<Vec<workspace::ImportPage>>, day: String,
) -> Result<i64> {
    create_graph(&database, &name, pages, &day)
}

fn create_graph(database: &Database, name: &str, pages: Option<Vec<workspace::ImportPage>>, day: &str) -> Result<i64> {
    create_from(database, name, pages, day, None)
}

pub(super) fn create_from(database: &Database, name: &str, pages: Option<Vec<workspace::ImportPage>>, day: &str, snapshot: Option<&Path>) -> Result<i64> {
    create_initialized(database, name, snapshot, |db| {
        if let Some(pages) = pages {
            db.transaction(|| workspace::import_pages(db, pages, day))?;
        }
        Ok(())
    })
}

pub(super) fn create_initialized(database: &Database, name: &str, snapshot: Option<&Path>, populate: impl FnOnce(&Db) -> Result<()>) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err("请输入 1–60 个字符的图谱名称".into());
    }
    let registry = database.registry()?;
    let mut created = None;
    let result = registry.transaction(|| {
        if !registry.query("SELECT id FROM graphs WHERE name=?1", &[Text(name)], |r| r.int(0))?.is_empty() {
            return Err("已经有同名图谱".into());
        }
        registry.execute("INSERT INTO graphs(name) VALUES (?1)", &[Text(name)])?;
        let id = registry.inserted_id();
        let path = database.path_for(id);
        fs::create_dir_all(path.parent().ok_or("找不到图谱目录")?).map_err(|error| error.to_string())?;
        fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|error| error.to_string())?;
        created = Some(path.clone());
        if let Some(source) = snapshot {
            fs::copy(source, &path).map_err(|e| e.to_string())?;
        }
        init(&path)?;
        let db = Db::open(&path)?;
        if snapshot.is_some() {
            // A restored copy has no relationship with the original sync target.
            db.batch("DELETE FROM sync_meta; DELETE FROM sync_base;")?;
        }
        populate(&db)?;
        Ok(id)
    });
    if result.is_err() && let Some(path) = created {
        let _ = fs::remove_file(path);
    }
    result
}

#[tauri::command]
pub fn switch_workspace_graph(database: State<Database>, id: i64) -> Result<()> {
    switch_graph(&database, id)
}

pub(super) fn switch_graph(database: &Database, id: i64) -> Result<()> {
    // Pairing, backup and restore pin the active graph for their whole write.
    let _guard = backup::lock()?;
    let mut selected = database.selected.lock().map_err(|_| "无法切换图谱")?;
    if *selected == id { return Ok(()); }
    let registry = database.registry()?;
    if registry.query("SELECT id FROM graphs WHERE id=?1", &[Int(id)], |r| r.int(0))?.is_empty() {
        return Err("图谱不存在".into());
    }
    let path = database.path_for(id);
    if !path.is_file() { return Err("图谱数据库文件不存在".into()); }
    init(&path)?;
    registry.execute("UPDATE graph_selection SET graph_id=?1 WHERE singleton=1", &[Int(id)])?;
    *selected = id;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_selection_and_failed_creation_preserve_existing_data() -> Result<()> {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("logseq-graphs-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).map_err(|error| error.to_string())?;
        let result = (|| {
            let db = Database::new(root.clone())?;
            find_or_create_page(&db.open()?, "Demo only")?;
            assert!(create_graph(&db, "demo", None, "2026-11-30").is_err());
            let invalid = serde_json::from_str(
                r#"[{"title":"Broken","journal_day":null,"blocks":[{"depth":2,"content":"orphan"}]}]"#,
            ).map_err(|error| error.to_string())?;
            assert!(create_graph(&db, "Broken", Some(invalid), "2026-11-30").is_err());
            assert!(!db.path_for(2).exists());
            let work = create_graph(&db, "Work", None, "2026-11-30")?;
            assert_eq!(work, 2);
            switch_graph(&db, work)?;
            assert!(db.open()?.query("SELECT id FROM pages", &[], |row| row.int(0))?.is_empty());
            find_or_create_page(&db.open()?, "Work only")?;
            let reopened = Database::new(root.clone())?;
            assert_eq!(reopened.path()?, db.path_for(work));
            switch_graph(&reopened, 1)?;
            assert_eq!(reopened.open()?.query("SELECT title FROM pages", &[], |row| row.text(0).unwrap_or_default())?, ["Demo only"]);
            Ok(())
        })();
        for file in ["graphs.sqlite3", "notes.sqlite3", "graphs/2.sqlite3"] {
            let _ = fs::remove_file(root.join(file));
        }
        let _ = fs::remove_dir(root.join("graphs"));
        let _ = fs::remove_dir(&root);
        result
    }
}
