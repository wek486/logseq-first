//! 笔记工具层：MCP 服务（以后也给内置 AI 的工具循环）调用的读写操作。
//!
//! 每个函数只接收 `&Db`，写入函数要在调用方开的事务里执行。读出的内容会隐藏带私密标签的块，
//! 写入的块和普通编辑一样经过 `save_block`，所以 [[链接]]、#标签、闪卡、视频时间点都会自动生效。

use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

/// 工具需要的权限，从低到高。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Append,
    Modify,
}

/// 一次写入的结果：返回给 AI 的内容，以及改动过的页面（用来刷新界面）。
pub struct Written {
    pub value: Value,
    pub pages: Vec<i64>,
}

impl Page {
    pub(crate) fn id(&self) -> i64 {
        self.id
    }
}

/// 外部 AI 写入的顶层块带这个图标，方便辨认。
pub const AI_ICON: &str = "🤖";
const MAX_BLOCKS: usize = 200;
const MAX_TASKS: usize = 50;

fn is_day(day: &str) -> bool {
    day.len() == 10
        && day.bytes().enumerate().all(|(index, byte)| if index == 4 || index == 7 { byte == b'-' } else { byte.is_ascii_digit() })
        && day[5..7].parse::<u8>().is_ok_and(|month| (1..=12).contains(&month))
        && day[8..10].parse::<u8>().is_ok_and(|date| (1..=31).contains(&date))
}

fn check_day(day: Option<&str>, name: &str) -> Result<()> {
    match day {
        Some(day) if !is_day(day) => Err(format!("{name} 必须是 YYYY-MM-DD 格式的日期")),
        _ => Ok(()),
    }
}

fn private(text: &str, tag: &str) -> bool {
    ai_io::has_private_tag(text, tag)
}

/// 块自己或任何祖先带私密标签。
fn block_is_private(db: &Db, id: i64, tag: &str) -> Result<bool> {
    let mut next = Some(id);
    while let Some(id) = next {
        let block = get_block(db, id)?;
        if private(&block.content, tag) {
            return Ok(true);
        }
        next = block.parent_id;
    }
    Ok(false)
}

fn active_page(db: &Db, id: i64) -> Result<Page> {
    db.query("SELECT id, title, journal_day FROM active_pages WHERE id = ?1", &[Int(id)], Page::read)?
        .pop()
        .ok_or_else(|| "页面不存在或在回收站里".into())
}

fn page_by_title(db: &Db, title: &str) -> Result<Option<Page>> {
    Ok(db
        .query(
            "SELECT id, title, journal_day FROM active_pages WHERE title_lower = ?1",
            &[Text(&title.trim().to_lowercase())],
            Page::read,
        )?
        .pop())
}

/// 搜索页面名和块内容，跳过私密内容。
pub fn search_notes(db: &Db, query: &str, scope: search::Scope, offset: u32, tag: &str) -> Result<Value> {
    let results = serde_json::to_value(search::search(db, query, scope, offset)?).map_err(|e| e.to_string())?;
    let more = results["more"].clone();
    let mut hits = Vec::new();
    for hit in results["hits"].as_array().into_iter().flatten() {
        let hidden = match hit["block_id"].as_i64() {
            Some(id) => block_is_private(db, id, tag)?,
            None => private(hit["title"].as_str().unwrap_or_default(), tag),
        };
        if !hidden {
            hits.push(hit.clone());
        }
    }
    Ok(json!({ "hits": hits, "more": more }))
}

/// 按大纲顺序把页面写成缩进列表，每块前面带 `[块 id]`。私密块和它的子块只留一行占位。
fn page_markdown(db: &Db, page_id: i64, tag: &str) -> Result<(String, usize)> {
    let blocks = page_blocks(db, page_id)?;
    let mut children: HashMap<Option<i64>, Vec<&Block>> = HashMap::new();
    for block in &blocks {
        children.entry(block.parent_id).or_default().push(block);
    }
    for list in children.values_mut() {
        list.sort_by_key(|block| (block.position, block.id));
    }
    fn visit(
        parent: Option<i64>,
        depth: usize,
        children: &HashMap<Option<i64>, Vec<&Block>>,
        tag: &str,
        lines: &mut Vec<String>,
        count: &mut usize,
    ) {
        for block in children.get(&parent).into_iter().flatten() {
            let indent = "  ".repeat(depth);
            if private(&block.content, tag) {
                lines.push(format!("{indent}- [{}] （私密内容，已隐藏）", block.id));
                continue;
            }
            let content = ai_io::sanitize(&block.content);
            let content = content.trim_end().replace('\n', &format!("\n{indent}  "));
            lines.push(format!("{indent}- [{}] {content}", block.id));
            *count += 1;
            visit(Some(block.id), depth + 1, children, tag, lines, count);
        }
    }
    let mut lines = Vec::new();
    let mut count = 0;
    visit(None, 0, &children, tag, &mut lines, &mut count);
    Ok((lines.join("\n"), count))
}

fn page_value(db: &Db, page: &Page, tag: &str) -> Result<Value> {
    if private(&page.title, tag) {
        return Err("这个页面是私密的，不能读取".into());
    }
    let (markdown, blocks) = page_markdown(db, page.id, tag)?;
    Ok(json!({
        "page_id": page.id,
        "title": page.title,
        "journal_day": page.journal_day,
        "blocks": blocks,
        "markdown": markdown,
    }))
}

pub fn read_page(db: &Db, title: Option<&str>, page_id: Option<i64>, tag: &str) -> Result<Value> {
    let page = match (page_id, title.map(str::trim).filter(|title| !title.is_empty())) {
        (Some(id), _) => active_page(db, id)?,
        (None, Some(title)) => page_by_title(db, title)?.ok_or_else(|| format!("没有名为「{title}」的页面，可以先用 search_notes 查找"))?,
        (None, None) => return Err("请提供 title 或 page_id".into()),
    };
    page_value(db, &page, tag)
}

pub fn read_journal(db: &Db, day: &str, tag: &str) -> Result<Value> {
    check_day(Some(day), "day")?;
    let page = db
        .query("SELECT id, title, journal_day FROM active_pages WHERE journal_day = ?1", &[Text(day)], Page::read)?
        .pop();
    match page {
        Some(page) => page_value(db, &page, tag),
        None => Ok(json!({ "journal_day": day, "blocks": 0, "markdown": "", "exists": false })),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskFilter {
    #[default]
    Open,
    Done,
    All,
}

/// 列出任务，可以按状态和标签（例如 目标）筛选。
pub fn list_tasks(db: &Db, filter: TaskFilter, tag_filter: Option<&str>, limit: usize, tag: &str) -> Result<Value> {
    let rows = db.query(
        "SELECT b.id, p.id, p.title, b.content, b.marker, m.scheduled_day, m.deadline_day, t.progress,
                (SELECT COUNT(*) FROM blocks c WHERE c.parent_id = b.id AND c.marker IS NOT NULL),
                (SELECT COUNT(*) FROM blocks c WHERE c.parent_id = b.id AND c.marker = 'DONE')
         FROM blocks b JOIN active_pages p ON p.id = b.page_id
         LEFT JOIN task_meta m ON m.block_id = b.id LEFT JOIN task_timing t ON t.block_id = b.id
         WHERE b.marker IS NOT NULL
         ORDER BY (b.marker = 'DONE'), COALESCE(m.deadline_day, m.scheduled_day, '9999'), p.journal_day DESC, b.id DESC",
        &[],
        |row| {
            (
                row.int(0),
                row.int(1),
                row.text(2).unwrap_or_default(),
                row.text(3).unwrap_or_default(),
                row.text(4).unwrap_or_default(),
                row.text(5),
                row.text(6),
                row.optional_int(7),
                row.int(8),
                row.int(9),
            )
        },
    )?;
    let mut tasks = Vec::new();
    for (id, page_id, title, content, marker, scheduled, deadline, progress, children, done) in rows {
        let keep = match filter {
            TaskFilter::Open => marker != "DONE",
            TaskFilter::Done => marker == "DONE",
            TaskFilter::All => true,
        };
        if !keep || tag_filter.is_some_and(|wanted| !private(&content, wanted)) || block_is_private(db, id, tag)? {
            continue;
        }
        tasks.push(json!({
            "block_id": id, "page_id": page_id, "page": title, "status": marker,
            "text": task_body(&content).trim(), "scheduled": scheduled, "deadline": deadline,
            "progress": progress, "subtasks": children, "subtasks_done": done,
        }));
        if tasks.len() >= limit {
            break;
        }
    }
    Ok(json!({ "tasks": tasks }))
}

fn mark_ai_block(db: &Db, id: i64) -> Result<()> {
    let decor = json!({ "color": null, "heading": null, "icon": AI_ICON, "numbered": false, "reactions": [] });
    db.execute(
        "INSERT OR IGNORE INTO block_decor(block_id, data) VALUES (?1, ?2)",
        &[Int(id), Text(&decor.to_string())],
    )?;
    Ok(())
}

/// 把 (深度, 内容) 写进页面：有 `after` 时接在那个块后面，否则有 `parent` 时放在它的子块末尾，
/// 都没有就放在页面末尾。日志页只有一个空块时直接用它。返回顶层块 id。
fn write_tree(
    db: &Db,
    page_id: i64,
    after: Option<i64>,
    parent: Option<i64>,
    blocks: &[(usize, String)],
    day: &str,
) -> Result<Vec<i64>> {
    if blocks.is_empty() {
        return Err("markdown 里没有可以写入的列表项".into());
    }
    if blocks.len() > MAX_BLOCKS {
        return Err(format!("一次最多写入 {MAX_BLOCKS} 个块"));
    }
    for id in after.into_iter().chain(parent) {
        if get_block(db, id)?.page_id != page_id {
            return Err("指定的块不在这个页面里".into());
        }
    }
    let existing = page_blocks(db, page_id)?;
    let mut reuse = (after.is_none() && parent.is_none() && existing.len() == 1 && existing[0].content.trim().is_empty())
        .then(|| existing[0].id);
    let mut tops = Vec::new();
    let mut stack: Vec<i64> = Vec::new();
    let mut last_top = after;
    for (depth, content) in blocks {
        let depth = (*depth).min(stack.len());
        stack.truncate(depth);
        let id = if let Some(&parent) = stack.last() {
            insert_block(db, page_id, None, Some(parent))?.id
        } else if let Some(id) = reuse.take() {
            id
        } else if let Some(previous) = last_top {
            insert_block(db, page_id, Some(previous), None)?.id
        } else {
            insert_block(db, page_id, None, parent)?.id
        };
        save_block(db, id, content, false, Some(day))?;
        if depth == 0 {
            mark_ai_block(db, id)?;
            last_top = Some(id);
            tops.push(id);
        }
        stack.push(id);
    }
    Ok(tops)
}

fn parse_markdown(markdown: &str) -> Vec<(usize, String)> {
    crate::ai::outline::parse(markdown)
}

/// 追加到某天日志末尾（日志页要先用 `ensure_journal` 建好，它自己开事务）。
pub fn append_to_journal(db: &Db, journal: &Page, markdown: &str, today: &str) -> Result<Written> {
    let ids = write_tree(db, journal.id, None, None, &parse_markdown(markdown), today)?;
    Ok(Written {
        value: json!({ "page_id": journal.id, "journal_day": journal.journal_day, "block_ids": ids }),
        pages: vec![journal.id],
    })
}

/// 写到指定页面。页面不存在时按 `create_page` 决定是否新建。
#[allow(clippy::too_many_arguments)]
pub fn insert_blocks(
    db: &Db,
    title: &str,
    markdown: &str,
    after: Option<i64>,
    parent: Option<i64>,
    create_page: bool,
    today: &str,
    tag: &str,
) -> Result<Written> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err("页面名需要 1 到 200 个字符".into());
    }
    let (page, created) = match page_by_title(db, title)? {
        Some(page) => (page, false),
        None if create_page => {
            let page = find_or_create_page(db, title)?;
            active_page(db, page.id).map_err(|_| format!("页面「{title}」在回收站里，请先恢复"))?;
            (page, true)
        }
        None => return Err(format!("没有名为「{title}」的页面。确认要新建时把 create_page 设为 true")),
    };
    for id in after.into_iter().chain(parent) {
        if block_is_private(db, id, tag)? {
            return Err("不能写到私密块旁边".into());
        }
    }
    let ids = write_tree(db, page.id, after, parent, &parse_markdown(markdown), today)?;
    Ok(Written {
        value: json!({ "page_id": page.id, "title": page.title, "page_created": created, "block_ids": ids }),
        pages: vec![page.id],
    })
}

#[derive(Deserialize)]
pub struct NewTask {
    pub text: String,
    #[serde(default)]
    pub scheduled: Option<String>,
    #[serde(default)]
    pub deadline: Option<String>,
}

fn store_dates(db: &Db, id: i64, scheduled: Option<&str>, deadline: Option<&str>) -> Result<()> {
    db.execute(
        "INSERT INTO task_meta(block_id, scheduled_day, deadline_day) VALUES (?1,?2,?3)
         ON CONFLICT(block_id) DO UPDATE SET scheduled_day=excluded.scheduled_day, deadline_day=excluded.deadline_day",
        &[Int(id), scheduled.map_or(Null, Text), deadline.map_or(Null, Text)],
    )?;
    Ok(())
}

/// 在页面末尾或某个块下面建一批待办，可以带计划日期和截止日期。
pub fn create_tasks(db: &Db, page_id: i64, parent: Option<i64>, tasks: &[NewTask], today: &str) -> Result<Written> {
    if tasks.is_empty() || tasks.len() > MAX_TASKS {
        return Err(format!("一次可以建 1 到 {MAX_TASKS} 个任务"));
    }
    let mut blocks = Vec::new();
    for task in tasks {
        let text = task.text.trim().replace('\n', " ");
        if text.is_empty() {
            return Err("任务内容不能为空".into());
        }
        check_day(task.scheduled.as_deref(), "scheduled")?;
        check_day(task.deadline.as_deref(), "deadline")?;
        let content = if task_marker(&text).is_some() { text } else { format!("TODO {text}") };
        blocks.push((0, content));
    }
    let ids = write_tree(db, page_id, None, parent, &blocks, today)?;
    for (id, task) in ids.iter().zip(tasks) {
        if task.scheduled.is_some() || task.deadline.is_some() {
            store_dates(db, *id, task.scheduled.as_deref(), task.deadline.as_deref())?;
        }
    }
    Ok(Written { value: json!({ "page_id": page_id, "block_ids": ids }), pages: vec![page_id] })
}

pub fn set_task_dates(db: &Db, id: i64, scheduled: Option<&str>, deadline: Option<&str>, tag: &str) -> Result<Written> {
    check_day(scheduled, "scheduled")?;
    check_day(deadline, "deadline")?;
    let block = get_block(db, id)?;
    if block.marker.is_none() {
        return Err("这个块不是任务（没有 TODO / DOING / DONE）".into());
    }
    if block_is_private(db, id, tag)? {
        return Err("不能修改私密块".into());
    }
    store_dates(db, id, scheduled, deadline)?;
    Ok(Written { value: json!({ "block_id": id, "scheduled": scheduled, "deadline": deadline }), pages: vec![block.page_id] })
}

pub fn update_block(db: &Db, id: i64, content: &str, today: &str, tag: &str) -> Result<Written> {
    let block = get_block(db, id)?;
    active_page(db, block.page_id)?;
    if block_is_private(db, id, tag)? {
        return Err("不能修改私密块".into());
    }
    let content = content.trim_end();
    if content.chars().count() > 4000 {
        return Err("块内容最多 4000 字".into());
    }
    save_block(db, id, content, block.collapsed, Some(today))?;
    Ok(Written { value: json!({ "block_id": id, "page_id": block.page_id }), pages: vec![block.page_id] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Result<(Db, i64)> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let page = find_or_create_page(&db, "Rust")?;
        let a = insert_block(&db, page.id, None, None)?;
        save_block(&db, a.id, "所有权", false, None)?;
        let b = insert_block(&db, page.id, None, Some(a.id))?;
        save_block(&db, b.id, "借用\n第二行", false, None)?;
        let c = insert_block(&db, page.id, None, None)?;
        save_block(&db, c.id, "密码 #私密", false, None)?;
        let d = insert_block(&db, page.id, None, Some(c.id))?;
        save_block(&db, d.id, "子块也不能看", false, None)?;
        Ok((db, page.id))
    }

    #[test]
    fn read_page_lists_ids_and_hides_private_subtrees() -> Result<()> {
        let (db, page) = setup()?;
        let value = read_page(&db, Some(" rust "), None, "私密")?;
        assert_eq!(value["page_id"], page);
        let markdown = value["markdown"].as_str().unwrap_or_default();
        assert!(markdown.starts_with("- [1] 所有权\n  - [2] 借用\n    第二行\n- [3] （私密内容"));
        assert!(!markdown.contains("子块也不能看"));
        assert!(read_page(&db, Some("没有"), None, "私密").is_err());
        let hits = search_notes(&db, "能看", search::Scope::All, 0, "私密")?;
        assert_eq!(hits["hits"].as_array().map(Vec::len), Some(0));
        let hits = search_notes(&db, "借用", search::Scope::All, 0, "私密")?;
        assert_eq!(hits["hits"][0]["block_id"], 2);
        Ok(())
    }

    #[test]
    fn insert_blocks_creates_page_links_and_marks_top_level() -> Result<()> {
        let (db, _) = setup()?;
        assert!(insert_blocks(&db, "新页", "- a", None, None, false, "2026-12-19", "私密").is_err());
        let written = insert_blocks(&db, "新页", "- 学了 [[Rust]] #card\n  - 答案", None, None, true, "2026-12-19", "私密")?;
        assert_eq!(written.value["page_created"], true);
        let page = written.pages[0];
        let blocks = page_blocks(&db, page)?;
        assert_eq!(blocks.len(), 2);
        let top = written.value["block_ids"][0].as_i64().unwrap_or_default();
        let links = db.query("SELECT COUNT(*) FROM links WHERE source_block_id = ?1", &[Int(top)], |row| row.int(0))?;
        assert_eq!(links[0], 2);
        let cards = db.query("SELECT COUNT(*) FROM cards WHERE block_id = ?1", &[Int(top)], |row| row.int(0))?;
        assert_eq!(cards[0], 1);
        let icon = db.query("SELECT data FROM block_decor WHERE block_id = ?1", &[Int(top)], |row| row.text(0))?;
        assert!(icon[0].as_deref().unwrap_or_default().contains(AI_ICON));
        // 接在指定块后面、放到父块下面
        let after = insert_blocks(&db, "Rust", "- 生命周期", Some(1), None, false, "2026-12-19", "私密")?;
        let id = after.value["block_ids"][0].as_i64().unwrap_or_default();
        let block = get_block(&db, id)?;
        assert_eq!((block.parent_id, block.position), (None, 1));
        let child = insert_blocks(&db, "Rust", "- 可变借用", None, Some(1), false, "2026-12-19", "私密")?;
        let child = get_block(&db, child.value["block_ids"][0].as_i64().unwrap_or_default())?;
        assert_eq!((child.parent_id, child.position), (Some(1), 1));
        assert!(insert_blocks(&db, "Rust", "- x", None, Some(3), false, "2026-12-19", "私密").is_err());
        Ok(())
    }

    #[test]
    fn journal_append_reuses_the_empty_first_block() -> Result<()> {
        let (db, _) = setup()?;
        let journal = ensure_journal(&db, "2026-12-19")?;
        let written = append_to_journal(&db, &journal, "- 今天学了 [[Rust]]\n- 第二条", "2026-12-19")?;
        let blocks = page_blocks(&db, journal.id)?;
        assert_eq!(blocks.len(), 2);
        assert_eq!(written.value["block_ids"].as_array().map(Vec::len), Some(2));
        assert!(blocks.iter().all(|block| !block.content.is_empty()));
        append_to_journal(&db, &journal, "- 第三条", "2026-12-19")?;
        let last = page_blocks(&db, journal.id)?.into_iter().max_by_key(|block| block.position).map(|block| block.content);
        assert_eq!(last.as_deref(), Some("第三条"));
        assert_eq!(read_journal(&db, "2026-12-19", "私密")?["blocks"], 3);
        assert_eq!(read_journal(&db, "2026-12-20", "私密")?["exists"], false);
        Ok(())
    }

    #[test]
    fn tasks_are_created_with_dates_and_filtered() -> Result<()> {
        let (db, page) = setup()?;
        let tasks = vec![
            NewTask { text: "学完 [[Rust]] #目标".into(), scheduled: Some("2026-12-20".into()), deadline: Some("2026-12-31".into()) },
            NewTask { text: "DONE 读第一章".into(), scheduled: None, deadline: None },
        ];
        let written = create_tasks(&db, page, None, &tasks, "2026-12-19")?;
        let first = written.value["block_ids"][0].as_i64().unwrap_or_default();
        assert_eq!(get_block(&db, first)?.marker.as_deref(), Some("TODO"));
        let open = list_tasks(&db, TaskFilter::Open, Some("目标"), 20, "私密")?;
        assert_eq!(open["tasks"][0]["deadline"], "2026-12-31");
        assert_eq!(open["tasks"].as_array().map(Vec::len), Some(1));
        assert_eq!(list_tasks(&db, TaskFilter::Done, None, 20, "私密")?["tasks"][0]["text"], "读第一章");
        assert!(create_tasks(&db, page, None, &[NewTask { text: "x".into(), scheduled: Some("12/20".into()), deadline: None }], "2026-12-19").is_err());
        set_task_dates(&db, first, None, Some("2027-01-05"), "私密")?;
        assert_eq!(list_tasks(&db, TaskFilter::All, Some("目标"), 20, "私密")?["tasks"][0]["deadline"], "2027-01-05");
        assert!(set_task_dates(&db, 1, None, None, "私密").is_err());
        Ok(())
    }

    #[test]
    fn update_refuses_private_blocks() -> Result<()> {
        let (db, _) = setup()?;
        assert!(update_block(&db, 4, "改掉", "2026-12-19", "私密").is_err());
        update_block(&db, 2, "借用规则 [[借用]]", "2026-12-19", "私密")?;
        assert_eq!(get_block(&db, 2)?.content, "借用规则 [[借用]]");
        assert!(is_day("2026-02-28") && !is_day("2026-13-01") && !is_day("2026-1-1"));
        Ok(())
    }
}
