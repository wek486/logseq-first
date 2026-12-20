//! AI 梳理读写笔记用的辅助函数：把页面或选中块整理成缩进文本，把结果写回成块树。

use super::*;

/// 发给模型的原文，以及发送前给用户看的统计。
pub struct Source {
    pub title: String,
    pub text: String,
    pub blocks: usize,
    pub chars: usize,
}

static ASSET_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[[^\]\n]*\]\(assets/[^)\s]+\)").expect("valid image regex"));
static ASSET_VIDEO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{video assets/[^}\s]+\}\}(?:\{width=\d+ align=\w+\})?").expect("valid video regex")
});
static MEDIA_COMMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" ?<!-- (?:image|video)[^>]*-->").expect("valid comment regex"));

/// 去掉本机媒体路径和排版注释，只留占位符，不把本机路径发出去。
pub(crate) fn sanitize(content: &str) -> String {
    let content = MEDIA_COMMENT.replace_all(content, "");
    let content = ASSET_IMAGE.replace_all(&content, "[图片]");
    ASSET_VIDEO.replace_all(&content, "[视频]").into_owned()
}

/// 读取页面，或页面里选中的块（含子块），按大纲顺序拼成缩进列表。
pub fn load_source(db: &Db, page_id: i64, ids: &[i64]) -> Result<Source> {
    let page = db
        .query("SELECT id, title, journal_day FROM active_pages WHERE id = ?1", &[Int(page_id)], Page::read)?
        .pop()
        .ok_or("页面不存在")?;
    let blocks = page_blocks(db, page_id)?;
    let by_id: HashMap<i64, &Block> = blocks.iter().map(|block| (block.id, block)).collect();
    let mut children: HashMap<Option<i64>, Vec<&Block>> = HashMap::new();
    for block in &blocks {
        children.entry(block.parent_id).or_default().push(block);
    }
    for list in children.values_mut() {
        list.sort_by_key(|block| (block.position, block.id));
    }
    let chosen: BTreeSet<i64> = ids.iter().copied().collect();
    for id in &chosen {
        if !by_id.contains_key(id) {
            return Err("选中的块不在这个页面里".into());
        }
    }
    // 选中块里只保留最上层的那些，它们的子块会一起带上。
    let is_root = |block: &Block| {
        if chosen.is_empty() {
            return block.parent_id.is_none();
        }
        if !chosen.contains(&block.id) {
            return false;
        }
        let mut parent = block.parent_id;
        while let Some(id) = parent {
            if chosen.contains(&id) {
                return false;
            }
            parent = by_id.get(&id).and_then(|block| block.parent_id);
        }
        true
    };
    let mut lines = Vec::new();
    let mut count = 0;
    fn visit<'a>(
        block: &'a Block,
        depth: usize,
        children: &HashMap<Option<i64>, Vec<&'a Block>>,
        lines: &mut Vec<String>,
        count: &mut usize,
    ) {
        let indent = "  ".repeat(depth);
        let content = sanitize(&block.content);
        let content = content.trim_end();
        lines.push(format!("{indent}- {}", content.replace('\n', &format!("\n{indent}  "))));
        *count += 1;
        for child in children.get(&Some(block.id)).into_iter().flatten() {
            visit(child, depth + 1, children, lines, count);
        }
    }
    // 按大纲顺序遍历，找到每个根就整棵输出。
    fn walk<'a>(
        parent: Option<i64>,
        children: &HashMap<Option<i64>, Vec<&'a Block>>,
        is_root: &dyn Fn(&Block) -> bool,
        lines: &mut Vec<String>,
        count: &mut usize,
    ) {
        for block in children.get(&parent).into_iter().flatten() {
            if is_root(block) {
                visit(block, 0, children, lines, count);
            } else {
                walk(Some(block.id), children, is_root, lines, count);
            }
        }
    }
    walk(None, &children, &is_root, &mut lines, &mut count);
    let text = lines.join("\n");
    Ok(Source { chars: text.chars().count(), title: page.title, text, blocks: count })
}

/// 内容里有没有私密标签（#私密 或 [[私密]]）。
pub fn has_private_tag(text: &str, tag: &str) -> bool {
    let tag = tag.trim().trim_start_matches('#');
    if tag.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    let tag = tag.to_lowercase();
    if lower.contains(&format!("[[{tag}]]")) {
        return true;
    }
    let needle = format!("#{tag}");
    lower.match_indices(&needle).any(|(start, _)| {
        let before_ok = is_tag_boundary(&lower, start);
        let after = &lower[start + needle.len()..];
        let after_ok = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '-'));
        before_ok && after_ok
    })
}

/// 把 (深度, 内容) 列表写进页面。`root` 有值时先建一个父块，结果作为它的子块；
/// `after_id` 有值时插在那个块后面，否则放在页面末尾。返回第一个顶层块的 id。
/// 带时间戳的结果要挂在视频块下面，时间点才能跳转：从 `after_id` 往上找视频块，
/// 找到就返回它最后一个子块（结果接在后面，成为视频块的子块）。
pub fn video_anchor(db: &Db, after_id: i64) -> Result<Option<i64>> {
    let mut next = Some(after_id);
    while let Some(id) = next {
        let block = get_block(db, id)?;
        if block.content.contains("{{video ") {
            let last = db.query(
                "SELECT id FROM blocks WHERE parent_id = ?1 ORDER BY position DESC, id DESC LIMIT 1",
                &[Int(block.id)],
                |row| row.int(0),
            )?;
            return Ok(last.into_iter().next());
        }
        next = block.parent_id;
    }
    Ok(None)
}

/// 页面里只有一个视频块时返回它（整页梳理时用来放带时间戳的结果）。
pub fn only_video(db: &Db, page_id: i64) -> Result<Option<i64>> {
    let ids = db.query(
        "SELECT id FROM blocks WHERE page_id = ?1 AND instr(content, '{{video ') > 0 LIMIT 2",
        &[Int(page_id)],
        |row| row.int(0),
    )?;
    Ok(if ids.len() == 1 { ids.first().copied() } else { None })
}

pub fn insert_tree(
    db: &Db,
    page_id: i64,
    after_id: Option<i64>,
    root: Option<&str>,
    blocks: &[(usize, String)],
    day: &str,
) -> Result<i64> {
    if blocks.is_empty() {
        return Err("没有可以写入的内容".into());
    }
    if let Some(id) = after_id
        && get_block(db, id)?.page_id != page_id
    {
        return Err("不能跨页面插入块".into());
    }
    let mut after = after_id;
    let mut top_level = |db: &Db, content: &str| -> Result<i64> {
        let block = match after {
            Some(id) => insert_block(db, page_id, Some(id), None)?,
            None => insert_block(db, page_id, None, None)?,
        };
        save_block(db, block.id, content, false, Some(day))?;
        after = Some(block.id);
        Ok(block.id)
    };
    let mut parents: Vec<i64> = Vec::new();
    let mut first = None;
    if let Some(title) = root {
        let id = top_level(db, title)?;
        first = Some(id);
        parents.push(id);
    }
    let base = parents.len();
    for (depth, content) in blocks {
        let depth = (*depth).min(parents.len() - base) + base;
        parents.truncate(depth);
        let id = match parents.last() {
            Some(&parent) => {
                let block = insert_block(db, page_id, None, Some(parent))?;
                save_block(db, block.id, content, false, Some(day))?;
                block.id
            }
            None => top_level(db, content)?,
        };
        first.get_or_insert(id);
        parents.push(id);
    }
    Ok(first.expect("at least one block"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Result<(Db, i64)> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let page = find_or_create_page(&db, "笔记")?;
        Ok((db, page.id))
    }

    #[test]
    fn source_keeps_selected_subtrees_and_hides_asset_paths() -> Result<()> {
        let (db, page) = setup()?;
        let a = insert_block(&db, page, None, None)?;
        save_block(&db, a.id, "第一块 ![图](assets/0123456789ab.png)", false, None)?;
        let b = insert_block(&db, page, None, Some(a.id))?;
        save_block(&db, b.id, "子块\n第二行", false, None)?;
        let c = insert_block(&db, page, None, None)?;
        save_block(&db, c.id, "{{video assets/0123456789ab.mp4}}{width=560 align=center} 视频", false, None)?;

        let whole = load_source(&db, page, &[])?;
        assert_eq!(whole.blocks, 3);
        assert_eq!(whole.text, "- 第一块 [图片]\n  - 子块\n    第二行\n- [视频] 视频");

        let picked = load_source(&db, page, &[a.id, b.id])?;
        assert_eq!(picked.blocks, 2);
        assert_eq!(picked.text, "- 第一块 [图片]\n  - 子块\n    第二行");

        let child_only = load_source(&db, page, &[b.id])?;
        assert_eq!(child_only.text, "- 子块\n  第二行");
        Ok(())
    }

    #[test]
    fn private_tag_matches_whole_tags_only() {
        assert!(has_private_tag("今天 #私密", "私密"));
        assert!(has_private_tag("见 [[私密]] 页", "#私密"));
        assert!(!has_private_tag("#私密笔记", "私密"));
        assert!(!has_private_tag("abc#私密", "私密"));
        assert!(!has_private_tag("任何内容", ""));
    }

    #[test]
    fn timestamped_results_go_under_the_video_block() -> Result<()> {
        let (db, page) = setup()?;
        let video = insert_block(&db, page, None, None)?;
        save_block(&db, video.id, "{{video bilibili:BV1hp4y1k7SV}}", false, None)?;
        let first = insert_block(&db, page, None, Some(video.id))?;
        save_block(&db, first.id, "[00:45] 开头", false, None)?;
        let last = insert_block(&db, page, Some(first.id), None)?;
        save_block(&db, last.id, "[03:10] 后面", false, None)?;
        let plain = insert_block(&db, page, None, None)?;
        save_block(&db, plain.id, "普通块", false, None)?;

        assert_eq!(video_anchor(&db, video.id)?, Some(last.id));
        assert_eq!(video_anchor(&db, first.id)?, Some(last.id));
        assert_eq!(video_anchor(&db, plain.id)?, None);
        assert_eq!(only_video(&db, page)?, Some(video.id));
        let root = insert_tree(&db, page, Some(last.id), Some("AI 梳理"), &[(0, "[00:45] 章节".into())], "2026-12-19")?;
        assert_eq!(get_block(&db, root)?.parent_id, Some(video.id));
        Ok(())
    }

    #[test]
    fn tree_goes_under_root_after_anchor_and_derives_links() -> Result<()> {
        let (db, page) = setup()?;
        let a = insert_block(&db, page, None, None)?;
        save_block(&db, a.id, "原文", false, None)?;
        let z = insert_block(&db, page, None, None)?;
        save_block(&db, z.id, "末尾", false, None)?;
        let blocks = vec![
            (0, "主题 [[Rust]]".to_string()),
            (1, "要点 #card".to_string()),
            (3, "跳级会被拉平".to_string()),
            (0, "第二个主题".to_string()),
        ];
        let root = insert_tree(&db, page, Some(a.id), Some("AI 梳理"), &blocks, "2026-12-18")?;
        let all = page_blocks(&db, page)?;
        let get = |id: i64| all.iter().find(|block| block.id == id).unwrap();
        let root_block = get(root);
        assert_eq!(root_block.parent_id, None);
        assert_eq!(root_block.position, get(a.id).position + 1);
        assert!(get(z.id).position > root_block.position);
        let kids: Vec<_> = all.iter().filter(|block| block.parent_id == Some(root)).collect();
        assert_eq!(kids.len(), 2);
        let point = all.iter().find(|block| block.content == "要点 #card").unwrap();
        let flat = all.iter().find(|block| block.content == "跳级会被拉平").unwrap();
        assert_eq!(flat.parent_id, Some(point.id));
        let linked = db.query(
            "SELECT p.title FROM links l JOIN pages p ON p.id = l.target_page_id", &[], |row| row.text(0),
        )?;
        assert!(linked.contains(&Some("Rust".into())));
        assert_eq!(db.query("SELECT COUNT(*) FROM cards", &[], |row| row.int(0))?[0], 1);

        let first = insert_tree(&db, page, None, None, &[(0, "页尾".into())], "2026-12-18")?;
        assert_eq!(page_blocks(&db, page)?.iter().filter(|b| b.parent_id.is_none()).max_by_key(|b| b.position).unwrap().id, first);
        Ok(())
    }
}
