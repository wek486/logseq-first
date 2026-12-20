use crate::sqlite::{
    Db, Result, Row,
    Value::{Int, Null, Text},
};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tauri::State;

#[cfg(desktop)]
pub mod ai_io;
pub mod backup;
pub mod sync;
pub mod lan;
pub mod devices;
pub mod files;
#[cfg(any(target_os = "android", test))]
pub mod portable;
#[cfg(desktop)]
pub mod courses;
#[cfg(desktop)]
pub mod subtitles;
pub mod history;
pub mod review;
pub mod search;
pub mod graph;
pub mod graphs;
pub mod decor;
pub mod task_timing;
#[cfg(desktop)]
pub mod tools;
#[cfg(desktop)]
pub mod video;
pub mod workspace;

pub use graphs::Database;

pub fn init(path: &Path) -> Result<()> {
    let db = Db::open(path)?;
    db.transaction(|| {
        db.batch(include_str!("schema.sql"))?;
        db.batch("UPDATE blocks SET content = marker || ' ' || content
                  WHERE marker IS NOT NULL AND substr(content,1,5) NOT IN ('TODO ', 'DONE ')
                    AND substr(content,1,6) <> 'DOING ';
                  UPDATE blocks SET marker = substr(content, 1, instr(content,' ') - 1)
                  WHERE marker IS NOT substr(content, 1, instr(content,' ') - 1)
                    AND (substr(content,1,5) IN ('TODO ', 'DONE ') OR substr(content,1,6) = 'DOING ');")?;
        #[cfg(desktop)]
        video::reindex_if_needed(&db)?;
        Ok(())
    })
}

#[derive(Serialize)]
pub struct Page {
    id: i64,
    title: String,
    journal_day: Option<String>,
}

impl Page {
    fn read(row: Row<'_>) -> Self {
        Self {
            id: row.int(0),
            title: row.text(1).unwrap_or_default(),
            journal_day: row.text(2),
        }
    }
}

#[derive(Serialize)]
pub struct Block {
    id: i64,
    page_id: i64,
    parent_id: Option<i64>,
    position: i64,
    content: String,
    marker: Option<String>,
    collapsed: bool,
}

impl Block {
    fn read(row: Row<'_>) -> Self {
        Self {
            id: row.int(0),
            page_id: row.int(1),
            parent_id: row.optional_int(2),
            position: row.int(3),
            content: row.text(4).unwrap_or_default(),
            marker: row.text(5),
            collapsed: row.int(6) != 0,
        }
    }
}

#[derive(Serialize)]
pub struct Note {
    page: Page,
    blocks: Vec<Block>,
    threads: Vec<CommentThread>,
}

#[derive(Serialize)]
pub struct CommentThread {
    id: i64,
    block_ids: Vec<i64>,
}

#[derive(Serialize)]
pub struct Comment {
    id: i64,
    body: String,
    created_at: String,
}

fn page_threads(db: &Db, page_id: i64) -> Result<Vec<CommentThread>> {
    let mut threads = Vec::<CommentThread>::new();
    let links = db.query(
        "SELECT t.id, b.block_id FROM comment_threads t
         JOIN comment_thread_blocks b ON b.thread_id = t.id
         WHERE t.page_id = ?1 ORDER BY t.id, b.block_id",
        &[Int(page_id)],
        |row| (row.int(0), row.int(1)),
    )?;
    for (id, block_id) in links {
        if let Some(thread) = threads.last_mut().filter(|thread| thread.id == id) {
            thread.block_ids.push(block_id);
        } else {
            threads.push(CommentThread { id, block_ids: vec![block_id] });
        }
    }
    Ok(threads)
}

fn insert_comment(db: &Db, thread_id: i64, body: &str) -> Result<Comment> {
    let body = body.trim();
    if body.is_empty() {
        return Err("请输入评论内容".into());
    }
    db.execute(
        "INSERT INTO comments(thread_id, body) VALUES (?1, ?2)",
        &[Int(thread_id), Text(body)],
    )?;
    db.query(
        "SELECT id, body, created_at FROM comments WHERE id = ?1",
        &[Int(db.inserted_id())],
        read_comment,
    )?.pop().ok_or_else(|| "评论不存在".into())
}

fn read_comment(row: Row<'_>) -> Comment {
    Comment {
        id: row.int(0),
        body: row.text(1).unwrap_or_default(),
        created_at: row.text(2).unwrap_or_default(),
    }
}

#[tauri::command]
pub fn list_comments(database: State<Database>, thread_id: i64) -> Result<Vec<Comment>> {
    database.open()?.query(
        "SELECT id, body, created_at FROM comments WHERE thread_id = ?1 ORDER BY id",
        &[Int(thread_id)],
        read_comment,
    )
}

#[tauri::command]
pub fn reply_to_thread(database: State<Database>, thread_id: i64, body: String) -> Result<Comment> {
    let db = database.open()?;
    db.transaction(|| insert_comment(&db, thread_id, &body))
}

#[tauri::command]
pub fn create_comment_thread(
    database: State<Database>,
    block_ids: Vec<i64>,
    body: String,
) -> Result<(CommentThread, Comment)> {
    let db = database.open()?;
    db.transaction(|| {
        let mut block_ids = block_ids;
        block_ids.sort_unstable();
        block_ids.dedup();
        let first = *block_ids.first().ok_or("请先选择笔记块")?;
        let page_id = get_block(&db, first)?.page_id;
        db.execute("INSERT INTO comment_threads(page_id) VALUES (?1)", &[Int(page_id)])?;
        let id = db.inserted_id();
        for &block_id in &block_ids {
            if get_block(&db, block_id)?.page_id != page_id {
                return Err("请选择同一页面的笔记块".into());
            }
            db.execute(
                "INSERT INTO comment_thread_blocks(thread_id, block_id) VALUES (?1, ?2)",
                &[Int(id), Int(block_id)],
            )?;
        }
        let comment = insert_comment(&db, id, &body)?;
        Ok((CommentThread { id, block_ids }, comment))
    })
}

#[tauri::command]
pub fn set_blocks_marker(
    database: State<Database>,
    block_ids: Vec<i64>,
    marker: Option<String>,
) -> Result<Vec<Block>> {
    let db = database.edit()?;
    db.transaction(|| {
        let mut updated = Vec::with_capacity(block_ids.len());
        for id in block_ids {
            let old = get_block(&db, id)?;
            let body = task_body(&old.content);
            let content = marker.as_ref().map_or_else(|| body.to_owned(), |state| format!("{state} {body}"));
            db.execute(
                "UPDATE blocks SET marker = ?2, content = ?3, updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
                &[Int(id), marker.as_deref().map_or(Null, Text), Text(&content)],
            )?;
            updated.push(get_block(&db, id)?);
        }
        Ok(updated)
    })
}

#[derive(Serialize)]
pub struct Reference {
    block_id: i64,
    page_id: i64,
    title: String,
    content: String,
    marker: Option<String>,
}

impl Reference {
    fn read(row: Row<'_>) -> Self {
        Self {
            block_id: row.int(0),
            page_id: row.int(1),
            title: row.text(2).unwrap_or_default(),
            content: row.text(3).unwrap_or_default(),
            marker: row.text(4),
        }
    }
}

fn find_or_create_page(db: &Db, title: &str) -> Result<Page> {
    let title = title.trim();
    if title.is_empty() {
        return Err("请输入页面名称".into());
    }
    let key = title.to_lowercase();
    db.execute(
        "INSERT INTO pages(title, title_lower) VALUES (?1, ?2)
         ON CONFLICT(title_lower) DO NOTHING",
        &[Text(title), Text(&key)],
    )?;
    db.query(
        "SELECT id, title, journal_day FROM pages WHERE title_lower = ?1",
        &[Text(&key)],
        Page::read,
    )?
    .pop()
    .ok_or_else(|| "页面不存在".into())
}

fn page_blocks(db: &Db, page_id: i64) -> Result<Vec<Block>> {
    db.query(
        "SELECT id, page_id, parent_id, position, content, marker, collapsed FROM blocks
         WHERE page_id = ?1 ORDER BY parent_id, position, id",
        &[Int(page_id)],
        Block::read,
    )
}

fn get_block(db: &Db, id: i64) -> Result<Block> {
    db.query(
        "SELECT id, page_id, parent_id, position, content, marker, collapsed FROM blocks WHERE id = ?1",
        &[Int(id)], Block::read,
    )?.pop().ok_or_else(|| "块不存在".into())
}

#[tauri::command]
pub fn get_or_create_journal(database: State<Database>, day: String) -> Result<Page> {
    ensure_journal(&database.open()?, &day)
}

pub(crate) fn ensure_journal(db: &Db, day: &str) -> Result<Page> {
    let valid_shape = day.len() == 10
        && day.bytes().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
    if !valid_shape {
        return Err("日志日期必须使用 YYYY-MM-DD 格式".into());
    }
    db.transaction(|| {
        db.execute(
            "INSERT OR IGNORE INTO pages(title, title_lower, is_journal, journal_day)
             VALUES (?1, ?1, 1, ?1)",
            &[Text(day)],
        )?;
        // A date may already exist as a regular page created by a wiki link.
        db.execute(
            "UPDATE pages SET is_journal = 1, journal_day = ?1, updated_at = CURRENT_TIMESTAMP
             WHERE title_lower = ?1 AND is_journal = 0
               AND NOT EXISTS (SELECT 1 FROM pages WHERE journal_day = ?1)",
            &[Text(day)],
        )?;
        let page = db.query(
            "SELECT id, title, journal_day FROM pages WHERE journal_day = ?1",
            &[Text(day)],
            Page::read,
        )?.pop().ok_or("日志页面不存在")?;
        db.execute(
            "INSERT INTO blocks(page_id, position)
             SELECT ?1, 0 WHERE NOT EXISTS (SELECT 1 FROM blocks WHERE page_id = ?1)",
            &[Int(page.id)],
        )?;
        Ok(page)
    })
}

#[derive(Serialize)]
pub struct JournalBatch {
    notes: Vec<Note>,
    has_more: bool,
}

#[tauri::command]
pub fn list_journals_before(database: State<Database>, cursor: String, limit: i64) -> Result<JournalBatch> {
    journals_before(&database.open()?, &cursor, limit)
}

fn journals_before(db: &Db, cursor: &str, limit: i64) -> Result<JournalBatch> {
    let limit = limit.clamp(1, 50);
    let mut notes = db.query(
        "SELECT p.id, p.title, p.journal_day FROM active_pages p
         WHERE p.is_journal = 1 AND p.journal_day < ?1
           AND EXISTS (SELECT 1 FROM blocks b WHERE b.page_id = p.id AND b.content <> '')
         ORDER BY p.journal_day DESC LIMIT ?2",
        &[Text(cursor), Int(limit + 1)],
        |row| Note {
            page: Page::read(row),
            blocks: Vec::new(),
            threads: Vec::new(),
        },
    )?;
    let has_more = notes.len() > limit as usize;
    notes.truncate(limit as usize);
    if notes.is_empty() {
        return Ok(JournalBatch { notes, has_more });
    }
    let placeholders = vec!["?"; notes.len()].join(", ");
    let sql = format!(
        "SELECT id, page_id, parent_id, position, content, marker, collapsed FROM blocks
         WHERE page_id IN ({placeholders}) ORDER BY page_id, parent_id, position, id",
    );
    let ids: Vec<_> = notes.iter().map(|note| Int(note.page.id)).collect();
    for block in db.query(&sql, &ids, Block::read)? {
        if let Some(note) = notes.iter_mut().find(|note| note.page.id == block.page_id) {
            note.blocks.push(block);
        }
    }
    for note in &mut notes {
        note.threads = page_threads(db, note.page.id)?;
    }
    Ok(JournalBatch { notes, has_more })
}

#[tauri::command]
pub fn adjacent_journal(
    database: State<Database>,
    day: String,
    older: bool,
) -> Result<Option<Page>> {
    let db = database.open()?;
    let (comparison, order) = if older { ("<", "DESC") } else { (">", "ASC") };
    let sql = format!(
        "SELECT p.id, p.title, p.journal_day FROM active_pages p
         WHERE p.is_journal = 1 AND p.journal_day {comparison} ?1
           AND EXISTS (SELECT 1 FROM blocks b WHERE b.page_id = p.id
                     AND (length(trim(b.content, char(9, 10, 13, 32))) > 0 OR b.marker IS NOT NULL))
         ORDER BY p.journal_day {order} LIMIT 1",
    );
    Ok(db.query(&sql, &[Text(&day)], Page::read)?.pop())
}

#[tauri::command]
pub fn find_pages(database: State<Database>, query: String) -> Result<Vec<Page>> {
    database.open()?.query(
        "SELECT id, title, journal_day FROM active_pages WHERE instr(title_lower, ?1) > 0
         ORDER BY (title_lower = ?1) DESC, (instr(title_lower, ?1) = 1) DESC, title_lower LIMIT 30",
        &[Text(&query.trim().to_lowercase())],
        Page::read,
    )
}

#[tauri::command]
pub fn list_page_choices(database: State<Database>) -> Result<Vec<Page>> {
    database.open()?.query(
        "SELECT id, title, journal_day FROM active_pages ORDER BY title_lower",
        &[], Page::read,
    )
}

#[derive(Serialize)]
pub struct PageIndexEntry {
    #[serde(flatten)]
    page: Page,
    backlinks: i64,
    tags: BTreeSet<String>,
    created_at: String,
    updated_at: String,
}

#[tauri::command]
pub fn list_page_index(database: State<Database>) -> Result<Vec<PageIndexEntry>> {
    page_index(&database.open()?)
}

fn page_index(db: &Db) -> Result<Vec<PageIndexEntry>> {
    let sources = db.query(
        "SELECT page_id, content FROM blocks WHERE instr(content, '#') > 0",
        &[],
        |row| (row.int(0), row.text(1).unwrap_or_default()),
    )?;
    let mut tags_by_page = HashMap::<i64, BTreeSet<String>>::new();
    for (page_id, content) in sources {
        let content = link_source(&content);
        for capture in LINKS.captures_iter(content) {
            let Some(token) = capture.get(0) else { continue };
            if !token.as_str().starts_with('#') || !is_tag_boundary(content, token.start()) {
                continue;
            }
            let tag = capture.get(1).or_else(|| capture.get(2)).unwrap().as_str().trim();
            if !tag.is_empty() {
                tags_by_page.entry(page_id).or_default().insert(tag.to_owned());
            }
        }
    }

    let mut entries = db.query(
        "SELECT p.id, p.title, p.journal_day, p.created_at,
                MAX(p.updated_at, COALESCE(activity.last_edit, p.updated_at)),
                COALESCE(refs.total, 0)
         FROM active_pages p
         LEFT JOIN (SELECT page_id, MAX(updated_at) AS last_edit FROM blocks GROUP BY page_id) activity
                   ON activity.page_id = p.id
         LEFT JOIN (SELECT target_page_id, COUNT(*) AS total FROM links l
                    JOIN blocks b ON b.id=l.source_block_id JOIN active_pages src ON src.id=b.page_id
                    GROUP BY target_page_id) refs
                   ON refs.target_page_id = p.id",
        &[],
        |row| {
            let created_at = row.text(3).unwrap_or_default();
            let updated_at = row.text(4).unwrap_or_default();
            let backlinks = row.int(5);
            PageIndexEntry { page: Page::read(row), backlinks, tags: BTreeSet::new(), created_at, updated_at }
        },
    )?;
    for entry in &mut entries {
        entry.tags = tags_by_page.remove(&entry.page.id).unwrap_or_default();
        if entry.page.journal_day.is_some() {
            entry.tags.insert("Journal".to_owned());
        }
    }
    Ok(entries)
}

#[tauri::command]
pub fn open_page(database: State<Database>, title: String) -> Result<Page> {
    find_or_create_page(&database.open()?, &title)
}

#[derive(Serialize)]
pub struct RecentPage {
    #[serde(flatten)]
    page: Page,
    is_journal: bool,
}

#[tauri::command]
pub fn touch_recent_page(database: State<Database>, page_id: i64, now: i64) -> Result<()> {
    record_recent_page(&database.open()?, page_id, now)
}

fn record_recent_page(db: &Db, page_id: i64, now: i64) -> Result<()> {
    db.transaction(|| {
        // Preserve navigation order when two opens have the same clock time.
        db.execute(
            "INSERT INTO recent_pages(page_id, last_opened_at)
             VALUES (?1, (SELECT MAX(?2, COALESCE(MAX(last_opened_at) + 1, ?2)) FROM recent_pages))
             ON CONFLICT(page_id) DO UPDATE SET
                 last_opened_at = excluded.last_opened_at, open_count = recent_pages.open_count + 1",
            &[Int(page_id), Int(now)],
        )?;
        db.execute(
            "DELETE FROM recent_pages WHERE page_id NOT IN (
                 SELECT page_id FROM recent_pages ORDER BY last_opened_at DESC, page_id DESC LIMIT 20
             )",
            &[],
        )?;
        Ok(())
    })
}

#[tauri::command]
pub fn list_recent_pages(database: State<Database>, limit: i64) -> Result<Vec<RecentPage>> {
    recent_pages(&database.open()?, limit)
}

fn recent_pages(db: &Db, limit: i64) -> Result<Vec<RecentPage>> {
    db.query(
        "SELECT p.id, p.title, p.journal_day, p.is_journal FROM recent_pages r
         JOIN active_pages p ON p.id = r.page_id
         ORDER BY r.last_opened_at DESC, r.page_id DESC LIMIT ?1",
        &[Int(limit.clamp(0, 20))],
        |row| {
            let is_journal = row.int(3) != 0;
            RecentPage { page: Page::read(row), is_journal }
        },
    )
}

#[tauri::command]
pub fn remove_recent_page(database: State<Database>, page_id: i64) -> Result<()> {
    database.open()?.execute("DELETE FROM recent_pages WHERE page_id = ?1", &[Int(page_id)])?;
    Ok(())
}

#[tauri::command]
pub fn load_page(database: State<Database>, page_id: i64) -> Result<Note> {
    let db = database.open()?;
    let page = db
        .query(
            "SELECT id, title, journal_day FROM active_pages WHERE id = ?1",
            &[Int(page_id)],
            Page::read,
        )?
        .pop()
        .ok_or("页面不存在")?;
    Ok(Note {
        page,
        blocks: page_blocks(&db, page_id)?,
        threads: page_threads(&db, page_id)?,
    })
}

#[tauri::command]
pub fn list_tasks(database: State<Database>) -> Result<Vec<TaskEntry>> {
    database.open()?.query(
        "SELECT b.id, p.id, p.title, b.content, b.marker, p.journal_day,
                m.completed_at, m.scheduled_day, m.deadline_day,
                (SELECT COUNT(*) FROM blocks c WHERE c.parent_id = b.id AND c.marker IS NOT NULL),
                (SELECT COUNT(*) FROM blocks c WHERE c.parent_id = b.id AND c.marker = 'DONE'),
                t.deadline_at, t.progress, t.reminder_minutes
         FROM blocks b JOIN active_pages p ON p.id = b.page_id LEFT JOIN task_meta m ON m.block_id = b.id
         LEFT JOIN task_timing t ON t.block_id = b.id
         WHERE b.marker IS NOT NULL ORDER BY p.journal_day DESC, p.title_lower, b.position, b.id",
        &[], |row| {
            let journal_day = row.text(5);
            let completed_at = row.optional_int(6);
            let scheduled_day = row.text(7);
            let deadline_day = row.text(8);
            let children = row.int(9);
            let done = row.int(10);
            let timing = task_timing::Timing::read(&row, 11);
            TaskEntry { entry: Reference::read(row), journal_day, completed_at, scheduled_day, deadline_day, children, done, timing }
        },
    )
}

#[derive(Serialize)]
pub struct TaskEntry {
    #[serde(flatten)]
    entry: Reference,
    journal_day: Option<String>,
    completed_at: Option<i64>,
    scheduled_day: Option<String>,
    deadline_day: Option<String>,
    children: i64,
    done: i64,
    #[serde(flatten)]
    timing: task_timing::Timing,
}

#[tauri::command]
pub fn set_task_dates(database: State<Database>, id: i64, scheduled_day: Option<String>, deadline_day: Option<String>) -> Result<()> {
    let db = database.open()?;
    db.execute("INSERT INTO task_meta(block_id, scheduled_day, deadline_day) VALUES (?1,?2,?3)
                ON CONFLICT(block_id) DO UPDATE SET scheduled_day=excluded.scheduled_day, deadline_day=excluded.deadline_day",
               &[Int(id), scheduled_day.as_deref().map_or(Null, Text), deadline_day.as_deref().map_or(Null, Text)])?;
    Ok(())
}

#[tauri::command]
pub fn list_backlinks(database: State<Database>, page_id: i64) -> Result<Vec<Reference>> {
    database.open()?.query(
        "SELECT b.id, p.id, p.title, b.content, b.marker FROM links l
         JOIN blocks b ON b.id = l.source_block_id JOIN active_pages p ON p.id = b.page_id
         WHERE l.target_page_id = ?1 ORDER BY p.journal_day DESC, p.title_lower, b.position, b.id",
        &[Int(page_id)],
        Reference::read,
    )
}

#[tauri::command]
pub fn create_block(
    database: State<Database>,
    page_id: i64,
    after_id: Option<i64>,
    parent_id: Option<i64>,
) -> Result<Block> {
    let db = database.edit()?;
    db.transaction(|| insert_block(&db, page_id, after_id, parent_id))
}

fn insert_block(db: &Db, page_id: i64, after_id: Option<i64>, parent_id: Option<i64>) -> Result<Block> {
    let (parent, position) = match after_id {
        Some(id) => {
            let sibling = get_block(db, id)?;
            if sibling.page_id != page_id {
                return Err("不能跨页面插入块".into());
            }
            (sibling.parent_id.map_or(Null, Int), sibling.position + 1)
        }
        None => {
            if let Some(id) = parent_id
                && get_block(db, id)?.page_id != page_id
            {
                return Err("不能跨页面插入块".into());
            }
            let parent = parent_id.map_or(Null, Int);
            let position = db.query(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM blocks WHERE page_id = ?1 AND parent_id IS ?2",
                &[Int(page_id), parent_id.map_or(Null, Int)], |row| row.int(0),
            )?[0];
            (parent, position)
        }
    };
    let values = [Int(page_id), parent, Int(position)];
    db.execute(
        "UPDATE blocks SET position = position + 1 WHERE page_id = ?1 AND parent_id IS ?2 AND position >= ?3",
        &values,
    )?;
    db.execute("INSERT INTO blocks(page_id, parent_id, position) VALUES (?1, ?2, ?3)", &values)?;
    get_block(db, db.inserted_id())
}

static LINKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#?\[\[([^\[\]\r\n]+)\]\]|#([\p{L}\p{M}\p{N}_-]+)").expect("valid link regex")
});
static TAG_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}_/#]").expect("valid tag boundary regex"));

fn is_tag_boundary(content: &str, hash: usize) -> bool {
    content[..hash].char_indices().next_back()
        .is_none_or(|(previous, _)| !TAG_PREFIX.is_match(&content[previous..hash]))
}

fn task_marker(content: &str) -> Option<&'static str> {
    let (first, _) = content.split_once(' ')?;
    ["TODO", "DOING", "DONE"].into_iter().find(|state| *state == first)
}

fn task_body(content: &str) -> &str {
    task_marker(content).map_or(content, |state| &content[state.len() + 1..])
}

fn link_source(content: &str) -> &str {
    let body = task_body(content);
    if body.len() != content.len() && ["[#A] ", "[#B] ", "[#C] "].iter().any(|prefix| body.starts_with(prefix)) {
        &body[5..]
    } else {
        content
    }
}

#[tauri::command]
pub fn update_block(
    database: State<Database>,
    id: i64,
    content: String,
    collapsed: bool,
    day: Option<String>,
    base: Option<String>,
) -> Result<Block> {
    let db = database.edit()?;
    db.transaction(|| {
        // An editor that passes the text it started from never overwrites a
        // change that arrived meanwhile, for example from LAN sync.
        if let Some(base) = base
            && get_block(&db, id)?.content != base
        {
            return Err(EDIT_CONFLICT.into());
        }
        save_block(&db, id, &content, collapsed, day.as_deref())
    })
}

pub const EDIT_CONFLICT: &str = "EDIT_CONFLICT: 此块已被其他设备修改";

fn save_block(db: &Db, id: i64, content: &str, collapsed: bool, day: Option<&str>) -> Result<Block> {
    let old = get_block(db, id)?;
    let marker = task_marker(content);
    if old.content == content && old.marker.as_deref() == marker && old.collapsed == collapsed {
        return Ok(old);
    }
    db.execute(
        "UPDATE blocks SET content = ?2, marker = ?3, collapsed = ?4, updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
        &[Int(id), Text(content), marker.map_or(Null, Text), Int(i64::from(collapsed))],
    )?;
    if old.content != content {
        review::sync_card(db, id, content, day)?;
        #[cfg(desktop)]
        video::sync_block(db, id, content)?;
        db.execute("DELETE FROM links WHERE source_block_id = ?1", &[Int(id)])?;
        let source = link_source(content);
        for capture in LINKS.captures_iter(source) {
            let title = if let Some(page) = capture.get(1) {
                page.as_str()
            } else {
                let tag = capture.get(2).expect("tag capture");
                let hash = tag.start() - 1;
                if !is_tag_boundary(source, hash) {
                    continue;
                }
                tag.as_str()
            }.trim();
            if title.is_empty() {
                continue;
            }
            let target = find_or_create_page(db, title)?;
            db.execute(
                "INSERT INTO links(source_block_id, target_page_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                &[Int(id), Int(target.id)],
            )?;
        }
    }
    get_block(db, id)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelItem {
    kind: String,
    page_id: Option<i64>,
    page_title: Option<String>,
    content: String,
    answer: Option<String>,
    day: String,
}

#[tauri::command]
pub fn create_panel_item(database: State<Database>, item: PanelItem) -> Result<Vec<Block>> {
    let db = database.edit()?;
    db.transaction(|| insert_panel_item(&db, item))
}

fn insert_panel_item(db: &Db, item: PanelItem) -> Result<Vec<Block>> {
    let content = item.content.trim();
    if content.is_empty() {
        return Err("请输入内容".into());
    }
    let root_content = match item.kind.as_str() {
        "task" => format!("TODO {content}"),
        "card" => format!("{content}\n\n#card"),
        _ => return Err("未知的新增项目类型".into()),
    };
    let answer = item.answer.as_deref().unwrap_or_default().trim();
    if item.kind == "card" && answer.is_empty() {
        return Err("请输入卡片答案".into());
    }
    let page = match (item.page_id, item.page_title) {
        (Some(id), None) => id,
        (None, Some(title)) => find_or_create_page(db, &title)?.id,
        _ => return Err("请选择保存页面".into()),
    };
    let root = insert_block(db, page, None, None)?;
    let mut blocks = vec![save_block(db, root.id, &root_content, false, Some(&item.day))?];
    if item.kind == "card" {
        let child = insert_block(db, page, None, Some(root.id))?;
        blocks.push(save_block(db, child.id, answer, false, Some(&item.day))?);
    }
    Ok(blocks)
}

#[tauri::command]
pub fn delete_block(database: State<Database>, id: i64) -> Result<()> {
    let db = database.edit()?;
    // Only delete an empty leaf so the editor cannot erase a hidden subtree.
    db.transaction(|| {
        let block = get_block(&db, id)?;
        let children = db.query(
            "SELECT 1 FROM blocks WHERE parent_id = ?1 LIMIT 1",
            &[Int(id)],
            |row| row.int(0),
        )?;
        if !block.content.is_empty() || block.marker.is_some() || !children.is_empty() {
            return Err("只能用 Backspace 删除空白且没有子块的块".into());
        }
        db.execute("DELETE FROM blocks WHERE id = ?1", &[Int(id)])
    })
}

fn sibling_ids(blocks: &[Block], parent: Option<i64>) -> Vec<i64> {
    blocks
        .iter()
        .filter(|block| block.parent_id == parent)
        .map(|block| block.id)
        .collect()
}

fn write_siblings(db: &Db, siblings: &[i64], parent: Option<i64>) -> Result<()> {
    for (position, id) in siblings.iter().enumerate() {
        db.execute(
            "UPDATE blocks SET position = ?2, parent_id = ?3, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND (position != ?2 OR parent_id IS NOT ?3)",
            &[Int(*id), Int(position as i64), parent.map_or(Null, Int)],
        )?;
    }
    Ok(())
}

#[tauri::command]
pub fn drop_block(
    database: State<Database>,
    id: i64,
    target_id: i64,
    placement: String,
) -> Result<Vec<Block>> {
    let db = database.edit()?;
    db.transaction(|| move_subtree(&db, id, target_id, &placement))
}

fn move_subtree(db: &Db, id: i64, target_id: i64, placement: &str) -> Result<Vec<Block>> {
    let source = get_block(db, id)?;
    let target = get_block(db, target_id)?;
    if source.page_id != target.page_id {
        return Err("请在同一页面内拖动块".into());
    }
    let parent = match placement {
        "inside" => Some(target_id),
        "before" | "after" => target.parent_id,
        _ => return Err("未知的放置位置".into()),
    };
    let blocks = page_blocks(db, source.page_id)?;
    if id == target_id {
        return Ok(blocks);
    }
    let parents: std::collections::HashMap<_, _> =
        blocks.iter().map(|block| (block.id, block.parent_id)).collect();
    let mut ancestor = parent;
    while let Some(current) = ancestor {
        if current == id {
            return Err("不能把块拖入自己的子树".into());
        }
        ancestor = parents.get(&current).copied().flatten();
    }
    let mut destination = sibling_ids(&blocks, parent);
    destination.retain(|&sibling| sibling != id);
    let position = if placement == "inside" {
        destination.len()
    } else {
        let index = destination.iter().position(|&sibling| sibling == target_id)
            .ok_or("目标块不存在")?;
        index + usize::from(placement == "after")
    };
    destination.insert(position, id);
    if source.parent_id != parent {
        let mut previous = sibling_ids(&blocks, source.parent_id);
        previous.retain(|&sibling| sibling != id);
        write_siblings(db, &previous, source.parent_id)?;
    }
    write_siblings(db, &destination, parent)?;
    if placement == "inside" {
        db.execute(
            "UPDATE blocks SET collapsed = 0 WHERE id = ?1 AND collapsed = 1",
            &[Int(target_id)],
        )?;
    }
    page_blocks(db, source.page_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_creation_preserves_block_structure_and_rolls_back_partial_cards() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        let page = find_or_create_page(&db, "Workspace")?;
        let task = db.transaction(|| insert_panel_item(&db, PanelItem {
            kind: "task".into(), page_id: Some(page.id), page_title: None,
            content: "Write tests".into(), answer: None, day: "2026-11-30".into(),
        }))?;
        assert_eq!(task[0].content, "TODO Write tests");
        assert_eq!(task[0].marker.as_deref(), Some("TODO"));
        let create_card = |title: &str| db.transaction(|| insert_panel_item(&db, PanelItem {
            kind: "card".into(), page_id: None, page_title: Some(title.into()),
            content: "Question".into(), answer: Some("Answer".into()), day: "2026-11-30".into(),
        }));
        let card = create_card("Review")?;
        assert_eq!(card[1].parent_id, Some(card[0].id));
        assert_eq!(card[1].content, "Answer");
        assert_eq!(db.query("SELECT block_id FROM cards", &[], |row| row.int(0))?, [card[0].id]);
        db.batch("CREATE TRIGGER fail_child BEFORE INSERT ON blocks WHEN NEW.parent_id IS NOT NULL
                  BEGIN SELECT RAISE(ABORT, 'test failure'); END;")?;
        assert!(create_card("Rollback").is_err());
        assert!(db.query("SELECT id FROM pages WHERE title = 'Rollback'", &[], |row| row.int(0))?.is_empty());
        assert_eq!(db.query("SELECT COUNT(*) FROM cards", &[], |row| row.int(0))?, [1]);
        Ok(())
    }

    #[test]
    fn task_prefix_is_exact_and_priority_is_not_a_tag() {
        for (content, marker) in [
            ("TODO 写代码", Some("TODO")), ("DOING ", Some("DOING")), ("DONE 完成", Some("DONE")),
            ("句中 TODO 写代码", None), ("todo 写代码", None), ("TODO", None), ("TODO\n下一行", None), ("", None),
        ] {
            assert_eq!(task_marker(content), marker);
        }
        assert_eq!(link_source("TODO [#A] [[Tauri]]"), "[[Tauri]]");
    }

    #[test]
    fn page_index_reports_backlinks_tags_and_edit_activity() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        let journal = ensure_journal(&db, "2026-11-27")?;
        let page = find_or_create_page(&db, "Example")?;
        let block = page_blocks(&db, journal.id)?.remove(0);
        db.execute(
            "UPDATE blocks SET content = '[[Example]] #work #[[Long tag]] note#ignored #work' WHERE id = ?1",
            &[Int(block.id)],
        )?;
        db.execute("INSERT INTO links VALUES (?1, ?2)", &[Int(block.id), Int(page.id)])?;
        db.execute("UPDATE pages SET updated_at = '2000-01-01 00:00:00' WHERE id = ?1", &[Int(journal.id)])?;
        let entries = page_index(&db)?;
        let journal_entry = entries.iter().find(|entry| entry.page.id == journal.id).unwrap();
        assert_eq!(journal_entry.tags.iter().map(String::as_str).collect::<Vec<_>>(), ["Journal", "Long tag", "work"]);
        assert!(journal_entry.updated_at.as_str() > "2000-01-01 00:00:00");
        assert_eq!(entries.iter().find(|entry| entry.page.id == page.id).unwrap().backlinks, 1);
        db.execute("DELETE FROM blocks WHERE id = ?1", &[Int(block.id)])?;
        let entries = page_index(&db)?;
        let journal_entry = entries.iter().find(|entry| entry.page.id == journal.id).unwrap();
        assert!(journal_entry.updated_at.as_str() > "2000-01-01 00:00:00");
        assert_eq!(entries.iter().find(|entry| entry.page.id == page.id).unwrap().backlinks, 0);
        Ok(())
    }

    #[test]
    fn recent_pages_reorder_without_duplicates_and_keep_twenty() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        let pages: Vec<_> = (0..21)
            .map(|i| find_or_create_page(&db, &format!("Page {i}")))
            .collect::<Result<_>>()?;
        for page in &pages {
            record_recent_page(&db, page.id, 10)?;
        }
        let ids: Vec<_> = recent_pages(&db, 20)?.into_iter().map(|item| item.page.id).collect();
        assert_eq!(ids, pages[1..].iter().rev().map(|page| page.id).collect::<Vec<_>>());
        assert_eq!(recent_pages(&db, 10)?.len(), 10);
        record_recent_page(&db, pages[1].id, 10)?;
        let list = recent_pages(&db, 20)?;
        assert_eq!(list[0].page.id, pages[1].id);
        assert_eq!(list.len(), 20);
        assert_eq!(db.query("SELECT open_count FROM recent_pages WHERE page_id = ?1",
            &[Int(pages[1].id)], |row| row.int(0))?, [2]);
        Ok(())
    }

    #[test]
    fn recent_pages_reflect_renames_and_cascade_on_delete() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        let page = find_or_create_page(&db, "Before")?;
        record_recent_page(&db, page.id, 10)?;
        db.execute("UPDATE pages SET title = 'After', title_lower = 'after' WHERE id = ?1", &[Int(page.id)])?;
        assert_eq!(recent_pages(&db, 10)?[0].page.title, "After");
        db.execute("DELETE FROM pages WHERE id = ?1", &[Int(page.id)])?;
        assert!(db.query("SELECT page_id FROM recent_pages", &[], |row| row.int(0))?.is_empty());
        Ok(())
    }

    #[test]
    fn journal_creation_is_idempotent_and_preserves_existing_blocks() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;

        let day = "2026-11-27";
        let page = ensure_journal(&db, day)?;
        assert_eq!(page.title, day);
        assert_eq!(page.journal_day.as_deref(), Some(day));
        let blocks = page_blocks(&db, page.id)?;
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].parent_id.is_none());
        assert_eq!(blocks[0].position, 0);
        assert!(blocks[0].content.is_empty());
        assert_eq!(ensure_journal(&db, day)?.id, page.id);
        db.execute("UPDATE blocks SET content = 'draft' WHERE id = ?1", &[Int(blocks[0].id)])?;
        assert_eq!(ensure_journal(&db, day)?.id, page.id);
        let blocks = page_blocks(&db, page.id)?;
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].content, "draft");

        let linked_day = "2026-11-28";
        let linked = find_or_create_page(&db, linked_day)?;
        assert_eq!(ensure_journal(&db, linked_day)?.id, linked.id);
        assert_eq!(page_blocks(&db, linked.id)?.len(), 1);
        Ok(())
    }

    #[test]
    fn journal_cursor_excludes_empty_and_future_pages_and_stops_at_last_batch() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;

        for day in 18..=28 {
            let page = ensure_journal(&db, &format!("2026-11-{day}"))?;
            if ![18, 25, 27].contains(&day) {
                db.execute("UPDATE blocks SET content = 'entry' WHERE page_id = ?1", &[Int(page.id)])?;
            }
        }
        let first = journals_before(&db, "2026-11-27", 5)?;
        let days: Vec<_> = first.notes.iter().map(|note| note.page.journal_day.as_deref().unwrap()).collect();
        assert_eq!(days, ["2026-11-26", "2026-11-24", "2026-11-23", "2026-11-22", "2026-11-21"]);
        assert!(first.has_more);
        assert!(first.notes.iter().all(|note| note.blocks[0].content == "entry"));

        let last = journals_before(&db, days[4], 2)?;
        let days: Vec<_> = last.notes.iter().map(|note| note.page.journal_day.as_deref().unwrap()).collect();
        assert_eq!(days, ["2026-11-20", "2026-11-19"]);
        assert!(!last.has_more);
        assert!(journals_before(&db, days[1], 5)?.notes.is_empty());
        Ok(())
    }

    fn move_fixture() -> Result<Db> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        db.batch(
            "INSERT INTO pages(id, title, title_lower) VALUES (1, 'Notes', 'notes'), (2, 'Other', 'other');
             INSERT INTO blocks(id, page_id, parent_id, position) VALUES
                 (1, 1, NULL, 0), (2, 1, NULL, 1), (3, 1, NULL, 2),
                 (4, 1, 2, 0), (5, 1, 4, 0), (6, 1, 1, 0),
                 (7, 2, NULL, 0), (8, 2, 7, 0);
             INSERT INTO links(source_block_id, target_page_id) VALUES (5, 1);",
        )?;
        Ok(db)
    }

    #[test]
    fn move_block_reorders_siblings_forward_and_backward() -> Result<()> {
        let db = move_fixture()?;
        db.transaction(|| move_block_to(&db, 3, None, 0))?;
        assert_eq!(sibling_positions(&db, 1, None)?, [(3, 0), (1, 1), (2, 2)]);
        db.transaction(|| move_block_to(&db, 3, None, 2))?;
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (2, 1), (3, 2)]);
        Ok(())
    }

    #[test]
    fn legacy_keyboard_move_still_reorders_and_indents() -> Result<()> {
        let db = move_fixture()?;
        move_block_by_direction(&db, 3, "up")?;
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (3, 1), (2, 2)]);
        move_block_by_direction(&db, 3, "indent")?;
        assert_eq!(sibling_positions(&db, 1, Some(1))?, [(6, 0), (3, 1)]);
        move_block_by_direction(&db, 3, "outdent")?;
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (3, 1), (2, 2)]);
        Ok(())
    }

    #[test]
    fn move_block_inserts_the_subtree_and_compacts_old_positions() -> Result<()> {
        let db = move_fixture()?;
        db.batch("UPDATE blocks SET position = position + 5 WHERE page_id = 1 AND parent_id IS NULL;
                  UPDATE blocks SET position = 10 WHERE id = 6;")?;
        db.transaction(|| move_block_to(&db, 2, Some(1), 0))?;
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (3, 1)]);
        assert_eq!(sibling_positions(&db, 1, Some(1))?, [(2, 0), (6, 1)]);
        assert_eq!(sibling_positions(&db, 1, Some(2))?, [(4, 0)]);
        assert_eq!(sibling_positions(&db, 1, Some(4))?, [(5, 0)]);
        Ok(())
    }

    #[test]
    fn move_block_rejects_self_descendants_and_invalid_positions() -> Result<()> {
        let db = move_fixture()?;
        for (parent, position) in [(Some(2), 0), (Some(4), 0), (Some(5), 0), (None, -1), (None, 3)] {
            assert!(db.transaction(|| move_block_to(&db, 2, parent, position)).is_err());
        }
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (2, 1), (3, 2)]);
        assert_eq!(sibling_positions(&db, 1, Some(2))?, [(4, 0)]);
        assert_eq!(sibling_positions(&db, 1, Some(4))?, [(5, 0)]);
        Ok(())
    }

    #[test]
    fn move_block_changes_page_for_the_entire_subtree() -> Result<()> {
        let db = move_fixture()?;
        let moved = db.transaction(|| move_block_to(&db, 2, Some(7), 0))?;
        assert!(moved.iter().all(|block| block.page_id == 2));
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (3, 1)]);
        assert_eq!(sibling_positions(&db, 2, Some(7))?, [(2, 0), (8, 1)]);
        assert_eq!(sibling_positions(&db, 2, Some(2))?, [(4, 0)]);
        assert_eq!(sibling_positions(&db, 2, Some(4))?, [(5, 0)]);
        assert_eq!(db.query("SELECT source_block_id, target_page_id FROM links", &[],
            |row| (row.int(0), row.int(1)))?, [(5, 1)]);
        assert!(db.query("PRAGMA foreign_key_check", &[], |_| ())?.is_empty());
        Ok(())
    }

    #[test]
    fn move_block_rolls_back_all_writes_when_the_final_update_fails() -> Result<()> {
        let db = move_fixture()?;
        db.batch(
            "CREATE TRIGGER fail_final_move BEFORE UPDATE OF parent_id ON blocks
             WHEN OLD.id = 2 BEGIN SELECT RAISE(ABORT, 'test move failure'); END;",
        )?;
        let result = db.transaction(|| move_block_to(&db, 2, Some(7), 0));
        assert!(result.err().is_some_and(|error| error.contains("test move failure")));
        assert_eq!(sibling_positions(&db, 1, None)?, [(1, 0), (2, 1), (3, 2)]);
        assert_eq!(sibling_positions(&db, 2, Some(7))?, [(8, 0)]);
        assert_eq!(sibling_positions(&db, 1, Some(2))?, [(4, 0)]);
        assert_eq!(sibling_positions(&db, 1, Some(4))?, [(5, 0)]);
        Ok(())
    }

    #[test]
    fn dragging_moves_the_subtree_and_keeps_its_comment_links() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        db.batch(
            "INSERT INTO pages(id, title, title_lower) VALUES (1, 'Notes', 'notes'), (2, 'Other', 'other');
             INSERT INTO blocks(id, page_id, parent_id, position, collapsed) VALUES
                 (1, 1, NULL, 0, 0), (2, 1, 1, 0, 0), (3, 1, NULL, 1, 1),
                 (4, 1, NULL, 2, 0), (5, 2, NULL, 0, 0);
             INSERT INTO comment_threads(id, page_id) VALUES (1, 1);
             INSERT INTO comment_thread_blocks(thread_id, block_id) VALUES (1, 1), (1, 2);",
        )?;
        assert!(db.transaction(|| move_subtree(&db, 1, 2, "after")).is_err());
        assert!(db.transaction(|| move_subtree(&db, 1, 5, "inside")).is_err());
        assert_eq!(sibling_ids(&page_blocks(&db, 1)?, None), [1, 3, 4]);

        let blocks = db.transaction(|| move_subtree(&db, 1, 3, "inside"))?;
        assert_eq!(sibling_ids(&blocks, None), [3, 4]);
        assert_eq!(sibling_ids(&blocks, Some(3)), [1]);
        assert_eq!(sibling_ids(&blocks, Some(1)), [2]);
        assert!(!get_block(&db, 3)?.collapsed);
        assert_eq!(page_threads(&db, 1)?[0].block_ids, [1, 2]);

        let blocks = db.transaction(|| move_subtree(&db, 1, 4, "after"))?;
        assert_eq!(sibling_ids(&blocks, None), [3, 4, 1]);
        let blocks = db.transaction(|| move_subtree(&db, 1, 3, "before"))?;
        assert_eq!(sibling_ids(&blocks, None), [1, 3, 4]);
        Ok(())
    }

    #[test]
    fn folding_a_subtree_keeps_other_branches_and_leaves_untouched() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("schema.sql"))?;
        db.batch(
            "INSERT INTO pages(id, title, title_lower) VALUES (1, 'Notes', 'notes');
             INSERT INTO blocks(id, page_id, parent_id, position) VALUES
                 (1, 1, NULL, 0), (2, 1, 1, 0), (3, 1, 2, 0),
                 (4, 1, NULL, 1), (5, 1, 4, 0);",
        )?;
        let blocks = db.transaction(|| update_subtrees_collapsed(&db, 1, &[1, 2], true))?;
        let folded: Vec<_> = blocks.iter().filter(|block| block.collapsed).map(|block| block.id).collect();
        assert_eq!(folded, [1, 2]);
        let blocks = db.transaction(|| update_subtrees_collapsed(&db, 1, &[1], false))?;
        assert!(blocks.iter().all(|block| !block.collapsed));
        Ok(())
    }
}

#[tauri::command]
pub fn set_subtrees_collapsed(
    database: State<Database>,
    page_id: i64,
    block_ids: Vec<i64>,
    collapsed: bool,
) -> Result<Vec<Block>> {
    let db = database.open()?;
    db.transaction(|| update_subtrees_collapsed(&db, page_id, &block_ids, collapsed))
}

fn update_subtrees_collapsed(
    db: &Db,
    page_id: i64,
    block_ids: &[i64],
    collapsed: bool,
) -> Result<Vec<Block>> {
    for &id in block_ids {
        db.execute(
            "WITH RECURSIVE subtree(id) AS (
                 SELECT id FROM blocks WHERE id = ?1 AND page_id = ?2
                 UNION
                 SELECT b.id FROM blocks b JOIN subtree s ON b.parent_id = s.id
                 WHERE b.page_id = ?2
             )
             UPDATE blocks SET collapsed = ?3, updated_at = CURRENT_TIMESTAMP
             WHERE id IN (SELECT id FROM subtree) AND collapsed != ?3
               AND EXISTS (SELECT 1 FROM blocks child WHERE child.parent_id = blocks.id)",
            &[Int(id), Int(page_id), Int(i64::from(collapsed))],
        )?;
    }
    page_blocks(db, page_id)
}

#[tauri::command]
pub fn move_block(
    database: State<Database>,
    block_id: Option<i64>,
    new_parent_id: Option<i64>,
    new_position: Option<i64>,
    id: Option<i64>,
    direction: Option<String>,
) -> Result<Vec<Block>> {
    let db = database.edit()?;
    match (block_id, new_position, id, direction) {
        (Some(block_id), Some(new_position), None, None) => {
            db.transaction(|| move_block_to(&db, block_id, new_parent_id, new_position))
        }
        (None, None, Some(id), Some(direction)) if new_parent_id.is_none() => {
            move_block_by_direction(&db, id, &direction)
        }
        _ => Err("请提供块 ID 和目标位置".into()),
    }
}

const BLOCK_SUBTREE: &str = "WITH RECURSIVE subtree(id) AS (
    SELECT id FROM blocks WHERE id = ?1
    UNION
    SELECT b.id FROM blocks b JOIN subtree s ON b.parent_id = s.id
)";

fn sibling_positions(db: &Db, page_id: i64, parent_id: Option<i64>) -> Result<Vec<(i64, i64)>> {
    db.query(
        "SELECT id, position FROM blocks WHERE page_id = ?1 AND parent_id IS ?2 ORDER BY position, id",
        &[Int(page_id), parent_id.map_or(Null, Int)],
        |row| (row.int(0), row.int(1)),
    )
}

fn normalize_positions(db: &Db, siblings: &[(i64, i64)], parent_id: Option<i64>) -> Result<()> {
    // Older edits can leave gaps. Keep the visible order when assigning contiguous positions.
    if siblings
        .iter()
        .enumerate()
        .any(|(index, &(_, position))| position != index as i64)
    {
        let ids: Vec<_> = siblings.iter().map(|&(id, _)| id).collect();
        write_siblings(db, &ids, parent_id)?;
    }
    Ok(())
}

fn move_block_to(
    db: &Db,
    block_id: i64,
    new_parent_id: Option<i64>,
    new_position: i64,
) -> Result<Vec<Block>> {
    let source = get_block(db, block_id)?;
    let target_page = if let Some(parent_id) = new_parent_id {
        let parent = get_block(db, parent_id)?;
        let in_subtree = db.query(
            &format!("{BLOCK_SUBTREE} SELECT EXISTS (SELECT 1 FROM subtree WHERE id = ?2)"),
            &[Int(block_id), Int(parent_id)],
            |row| row.int(0) != 0,
        )?[0];
        if in_subtree {
            return Err("不能把块移到自身或其后代下".into());
        }
        parent.page_id
    } else {
        source.page_id
    };

    let old_siblings = sibling_positions(db, source.page_id, source.parent_id)?;
    let old_position = old_siblings
        .iter()
        .position(|&(id, _)| id == block_id)
        .ok_or("源块不存在于原位置")? as i64;
    let same_group = source.page_id == target_page && source.parent_id == new_parent_id;
    let target_siblings = if same_group {
        None
    } else {
        Some(sibling_positions(db, target_page, new_parent_id)?)
    };
    let last_position = target_siblings.as_ref().map_or(old_siblings.len() - 1, Vec::len) as i64;
    if !(0..=last_position).contains(&new_position) {
        return Err(format!("目标位置超出范围，应在 0 到 {last_position} 之间"));
    }

    normalize_positions(db, &old_siblings, source.parent_id)?;
    if let Some(siblings) = &target_siblings {
        normalize_positions(db, siblings, new_parent_id)?;
    }
    if same_group && old_position == new_position {
        return page_blocks(db, target_page);
    }

    db.execute(
        "UPDATE blocks SET position = position - 1, updated_at = CURRENT_TIMESTAMP
         WHERE page_id = ?1 AND parent_id IS ?2 AND position > ?3",
        &[Int(source.page_id), source.parent_id.map_or(Null, Int), Int(old_position)],
    )?;
    db.execute(
        "UPDATE blocks SET position = position + 1, updated_at = CURRENT_TIMESTAMP
         WHERE page_id = ?1 AND parent_id IS ?2 AND position >= ?3 AND id != ?4",
        &[Int(target_page), new_parent_id.map_or(Null, Int), Int(new_position), Int(block_id)],
    )?;
    if source.page_id != target_page {
        db.execute(
            &format!(
                "{BLOCK_SUBTREE} UPDATE blocks SET page_id = ?2, updated_at = CURRENT_TIMESTAMP
                 WHERE id IN (SELECT id FROM subtree) AND id != ?1"
            ),
            &[Int(block_id), Int(target_page)],
        )?;
    }
    db.execute(
        "UPDATE blocks SET page_id = ?2, parent_id = ?3, position = ?4, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1",
        &[Int(block_id), Int(target_page), new_parent_id.map_or(Null, Int), Int(new_position)],
    )?;
    page_blocks(db, target_page)
}

fn move_block_by_direction(db: &Db, id: i64, direction: &str) -> Result<Vec<Block>> {
    db.transaction(|| {
        let block = get_block(db, id)?;
        let blocks = page_blocks(db, block.page_id)?;
        let mut siblings = sibling_ids(&blocks, block.parent_id);
        let index = siblings.iter().position(|&sibling| sibling == id).ok_or("块不存在")?;
        match direction {
            "up" if index > 0 => siblings.swap(index, index - 1),
            "down" if index + 1 < siblings.len() => siblings.swap(index, index + 1),
            "indent" if index > 0 => {
                let parent = siblings[index - 1];
                let mut children = sibling_ids(&blocks, Some(parent));
                children.push(id);
                siblings.remove(index);
                write_siblings(db, &children, Some(parent))?;
                db.execute("UPDATE blocks SET collapsed = 0, updated_at = CURRENT_TIMESTAMP WHERE id = ?1 AND collapsed = 1", &[Int(parent)])?;
            }
            "outdent" if block.parent_id.is_some() => {
                let parent = get_block(db, block.parent_id.unwrap())?;
                let mut outer = sibling_ids(&blocks, parent.parent_id);
                let index_in_outer = outer.iter().position(|&id| id == parent.id).ok_or("父块不存在")?;
                outer.insert(index_in_outer + 1, id);
                siblings.remove(index);
                write_siblings(db, &outer, parent.parent_id)?;
            }
            "up" | "down" | "indent" | "outdent" => return Ok(blocks),
            _ => return Err("未知的块移动方向".into()),
        }
        write_siblings(db, &siblings, block.parent_id)?;
        page_blocks(db, block.page_id)
    })
}

#[tauri::command]
pub fn reveal_block(database: State<Database>, id: i64) -> Result<()> {
    let db = database.open()?;
    db.execute(
        "WITH RECURSIVE ancestors(id) AS (
             SELECT parent_id FROM blocks WHERE id = ?1
             UNION SELECT b.parent_id FROM blocks b JOIN ancestors a ON a.id = b.id
         ) UPDATE blocks SET collapsed = 0, updated_at = CURRENT_TIMESTAMP
           WHERE collapsed = 1 AND id IN (SELECT id FROM ancestors)",
        &[Int(id)],
    )
}
