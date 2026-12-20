//! 视频知识时间轴的数据层。
//!
//! 视频和时间锚点的真源是 Block 文本：`{{video bilibili:BV…?p=2}}` 这类写法声明视频资源，
//! 块开头的 `[12:35]` 或 `[12:35-16:48]` 声明时间锚点。保存块时从文本派生出
//! `block_videos` 和 `video_anchors` 两张索引表，做法与 `links` 相同，所以导入、导出、
//! 图谱 JSON 迁移都不需要额外处理，删除块时由外键级联清理。
//! 锚点属于“最近的视频祖先块”，查询时用递归 CTE 现算，拖动块换父节点不会留下过期数据。
//! 播放进度只在前端流转，这里只负责节流后的持久化。

use super::{Database, task_body};
use crate::sqlite::{
    Db, Result, Row,
    Value::{Int, Null, Text},
};
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use tauri::State;

/// 索引格式版本。升级后首次打开数据库时会按新规则重建一次索引。
const INDEX_VERSION: i64 = 1;

static VIDEO_EMBED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\{\{video (?:(assets/[0-9a-f]{12}(?:[0-9a-f]{52})?\.(?:mp4|webm))",
        r"|bilibili:(BV[0-9A-Za-z]{10}|av[1-9][0-9]{0,11})(?:\?p=([1-9][0-9]{0,3}))?",
        r"|youtube:([A-Za-z0-9_-]{11}))\}\}",
    ))
    .expect("valid video regex")
});

const CLOCK: &str = r"(?:([0-9]{1,3}):)?([0-9]{1,2}):([0-5][0-9])";
static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"^\[{CLOCK}(?:\s*[-–~]\s*{CLOCK})?\]")).expect("valid anchor regex")
});

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum VideoPlatform {
    Bilibili,
    YouTube,
    Local,
}

impl VideoPlatform {
    fn as_str(self) -> &'static str {
        match self {
            Self::Bilibili => "bilibili",
            Self::YouTube => "youtube",
            Self::Local => "local",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct VideoRef<'a> {
    pub platform: VideoPlatform,
    pub external_id: &'a str,
    pub part: i64,
}

/// 块文本里按出现顺序列出的视频。
pub fn parse_videos(content: &str) -> Vec<VideoRef<'_>> {
    VIDEO_EMBED
        .captures_iter(content)
        .map(|capture| {
            if let Some(path) = capture.get(1) {
                VideoRef { platform: VideoPlatform::Local, external_id: path.as_str(), part: 1 }
            } else if let Some(id) = capture.get(2) {
                let part = capture.get(3).map_or(1, |part| part.as_str().parse().unwrap_or(1));
                VideoRef { platform: VideoPlatform::Bilibili, external_id: id.as_str(), part }
            } else {
                let id = capture.get(4).expect("youtube capture");
                VideoRef { platform: VideoPlatform::YouTube, external_id: id.as_str(), part: 1 }
            }
        })
        .collect()
}

fn clock_ms(hours: Option<&str>, minutes: &str, seconds: &str) -> Option<i64> {
    let minutes: i64 = minutes.parse().ok()?;
    if hours.is_some() && minutes > 59 {
        return None;
    }
    let hours: i64 = hours.map_or(Ok(0), str::parse).ok()?;
    let seconds: i64 = seconds.parse().ok()?;
    Some((hours * 3600 + minutes * 60 + seconds) * 1000)
}

/// 和前端 taskText 一致：去掉任务标记和优先级后再看开头。
fn anchor_source(content: &str) -> &str {
    let body = task_body(content);
    if body.len() == content.len() {
        return body;
    }
    ["[#A] ", "[#B] ", "[#C] "].iter().find_map(|prefix| body.strip_prefix(prefix)).unwrap_or(body)
}

/// 块开头的时间锚点，返回毫秒 `(开始, 结束)`。结束时间不晚于开始时间时不算锚点。
pub fn parse_anchor(content: &str) -> Option<(i64, Option<i64>)> {
    let capture = ANCHOR.captures(anchor_source(content))?;
    let text = |index| capture.get(index).map(|value| value.as_str());
    let start = clock_ms(text(1), text(2)?, text(3)?)?;
    let Some(end_minutes) = text(5) else { return Some((start, None)) };
    let end = clock_ms(text(4), end_minutes, text(6)?)?;
    (end > start).then_some((start, Some(end)))
}

fn resource_id(db: &Db, video: &VideoRef<'_>) -> Result<i64> {
    let values = [Text(video.platform.as_str()), Text(video.external_id), Int(video.part)];
    db.execute(
        "INSERT INTO video_resources(platform, external_id, part) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
        &values,
    )?;
    Ok(db.query(
        "SELECT id FROM video_resources WHERE platform = ?1 AND external_id = ?2 AND part = ?3",
        &values,
        |row| row.int(0),
    )?[0])
}

/// 根据块的新文本重建这个块的视频和锚点索引。调用方负责事务。
pub(crate) fn sync_block(db: &Db, block_id: i64, content: &str) -> Result<()> {
    db.execute("DELETE FROM block_videos WHERE block_id = ?1", &[Int(block_id)])?;
    db.execute("DELETE FROM video_anchors WHERE block_id = ?1", &[Int(block_id)])?;
    for (position, video) in parse_videos(content).iter().enumerate() {
        let video_id = resource_id(db, video)?;
        db.execute(
            "INSERT INTO block_videos(block_id, position, video_id) VALUES (?1, ?2, ?3)",
            &[Int(block_id), Int(position as i64), Int(video_id)],
        )?;
    }
    if let Some((start, end)) = parse_anchor(content) {
        db.execute(
            "INSERT INTO video_anchors(block_id, start_ms, end_ms) VALUES (?1, ?2, ?3)",
            &[Int(block_id), Int(start), end.map_or(Null, Int)],
        )?;
    }
    Ok(())
}

/// 索引版本落后时，从所有块的文本重建视频索引。旧版本写下的 `[mm:ss]` 笔记也会被收录。
pub(crate) fn reindex_if_needed(db: &Db) -> Result<()> {
    let version = db.query("SELECT version FROM video_index_state", &[], |row| row.int(0))?;
    if version.first() == Some(&INDEX_VERSION) {
        return Ok(());
    }
    db.batch("DELETE FROM block_videos; DELETE FROM video_anchors;")?;
    let blocks = db.query(
        "SELECT id, content FROM blocks WHERE instr(content, '{{video ') > 0 OR instr(content, '[') > 0",
        &[],
        |row| (row.int(0), row.text(1).unwrap_or_default()),
    )?;
    for (id, content) in blocks {
        sync_block(db, id, &content)?;
    }
    db.execute(
        "INSERT INTO video_index_state(singleton, version) VALUES (1, ?1)
         ON CONFLICT(singleton) DO UPDATE SET version = excluded.version",
        &[Int(INDEX_VERSION)],
    )
}

#[derive(Serialize, Debug, PartialEq)]
pub struct VideoAnchor {
    block_id: i64,
    start_ms: i64,
    end_ms: Option<i64>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct VideoResource {
    id: i64,
    platform: String,
    external_id: String,
    part: i64,
    title: Option<String>,
    duration_ms: Option<i64>,
    progress_ms: Option<i64>,
}

impl VideoResource {
    const COLUMNS: &str = "r.id, r.platform, r.external_id, r.part, r.title, r.duration_ms, p.position_ms";

    fn read(row: Row<'_>) -> Self {
        Self {
            id: row.int(0),
            platform: row.text(1).unwrap_or_default(),
            external_id: row.text(2).unwrap_or_default(),
            part: row.int(3),
            title: row.text(4),
            duration_ms: row.optional_int(5),
            progress_ms: row.optional_int(6),
        }
    }
}

/// 视频块下属于它的全部时间锚点，按开始时间排序。
/// 子树里另有视频块时，那棵子树的锚点归更近的视频，不算在这里。
fn anchors_for_block(db: &Db, video_block_id: i64) -> Result<Vec<VideoAnchor>> {
    db.query(
        "WITH RECURSIVE tree(id) AS (
             SELECT id FROM blocks WHERE parent_id = ?1
             UNION ALL
             SELECT b.id FROM blocks b JOIN tree t ON b.parent_id = t.id
             WHERE NOT EXISTS (SELECT 1 FROM block_videos v WHERE v.block_id = t.id)
         )
         SELECT a.block_id, a.start_ms, a.end_ms FROM tree JOIN video_anchors a ON a.block_id = tree.id
         ORDER BY a.start_ms, a.end_ms IS NOT NULL, a.end_ms, a.block_id",
        &[Int(video_block_id)],
        |row| VideoAnchor { block_id: row.int(0), start_ms: row.int(1), end_ms: row.optional_int(2) },
    )
}

/// 块里第一个视频对应的资源。
fn block_video(db: &Db, block_id: i64) -> Result<Option<VideoResource>> {
    Ok(db
        .query(
            &format!(
                "SELECT {} FROM block_videos v JOIN video_resources r ON r.id = v.video_id
                 LEFT JOIN video_progress p ON p.video_id = r.id
                 WHERE v.block_id = ?1 ORDER BY v.position LIMIT 1",
                VideoResource::COLUMNS
            ),
            &[Int(block_id)],
            VideoResource::read,
        )?
        .pop())
}

fn resources(db: &Db) -> Result<Vec<VideoResource>> {
    db.query(
        &format!(
            "SELECT {} FROM video_resources r LEFT JOIN video_progress p ON p.video_id = r.id
             WHERE EXISTS (SELECT 1 FROM block_videos v WHERE v.video_id = r.id)
             ORDER BY COALESCE(p.updated_at, r.created_at) DESC, r.id DESC",
            VideoResource::COLUMNS
        ),
        &[],
        VideoResource::read,
    )
}

fn save_progress(db: &Db, video_id: i64, position_ms: i64) -> Result<()> {
    if position_ms < 0 {
        return Err("播放进度不能为负数".into());
    }
    db.execute(
        "INSERT INTO video_progress(video_id, position_ms) VALUES (?1, ?2)
         ON CONFLICT(video_id) DO UPDATE SET position_ms = excluded.position_ms, updated_at = CURRENT_TIMESTAMP",
        &[Int(video_id), Int(position_ms)],
    )
}

/// 记录播放器报告的标题和时长。B 站拿不到这些信息时由用户手动填写，传 None 的字段保持不变。
fn save_meta(db: &Db, video_id: i64, title: Option<&str>, duration_ms: Option<i64>) -> Result<()> {
    if duration_ms.is_some_and(|duration| duration <= 0) {
        return Err("视频时长必须大于 0".into());
    }
    let title = title.map(str::trim).filter(|title| !title.is_empty()).map(|title| {
        title.chars().take(500).collect::<String>()
    });
    db.execute(
        "UPDATE video_resources SET title = COALESCE(?2, title), duration_ms = COALESCE(?3, duration_ms) WHERE id = ?1",
        &[Int(video_id), title.as_deref().map_or(Null, Text), duration_ms.map_or(Null, Int)],
    )
}

#[tauri::command]
pub fn list_video_anchors(database: State<Database>, block_id: i64) -> Result<Vec<VideoAnchor>> {
    anchors_for_block(&database.open()?, block_id)
}

#[tauri::command]
pub fn get_block_video(database: State<Database>, block_id: i64) -> Result<Option<VideoResource>> {
    block_video(&database.open()?, block_id)
}

#[tauri::command]
pub fn list_video_resources(database: State<Database>) -> Result<Vec<VideoResource>> {
    resources(&database.open()?)
}

#[tauri::command]
pub fn save_video_progress(database: State<Database>, graph_id: Option<i64>, video_id: i64, position_ms: i64, duration_ms: Option<i64>, watched_ms: Option<i64>) -> Result<()> {
    let db = match graph_id {
        Some(id) => Db::open(&super::backup::checked_path(&database, id)?)?,
        None => database.open()?,
    };
    record_sample(&db,video_id,position_ms,duration_ms,watched_ms)
}

pub(super) fn record_sample(db:&Db,video_id:i64,position_ms:i64,duration_ms:Option<i64>,watched_ms:Option<i64>)->Result<()> {
    db.transaction(|| {
        if duration_ms.is_some() { save_meta(db, video_id, None, duration_ms)?; }
        if let Some(delta) = watched_ms.filter(|ms| (1..=60000).contains(ms)) {
            db.execute("INSERT INTO video_study(video_id,watched_ms) VALUES(?1,?2)
               ON CONFLICT(video_id) DO UPDATE SET watched_ms=watched_ms+excluded.watched_ms",
               &[Int(video_id),Int(delta)])?;
        }
        save_progress(db, video_id, position_ms)
    })
}

#[tauri::command]
pub fn set_video_meta(
    database: State<Database>,
    video_id: i64,
    title: Option<String>,
    duration_ms: Option<i64>,
) -> Result<()> {
    save_meta(&database.open()?, video_id, title.as_deref(), duration_ms)
}

#[cfg(test)]
mod tests {
    use super::super::{find_or_create_page, insert_block, save_block};
    use super::*;
    use std::path::Path;

    fn fixture() -> Result<Db> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        Ok(db)
    }

    fn block(db: &Db, page: i64, parent: Option<i64>, content: &str) -> Result<i64> {
        let id = insert_block(db, page, None, parent)?.id;
        save_block(db, id, content, false, None)?;
        Ok(id)
    }

    #[test]
    fn parses_video_embeds_and_keeps_bilibili_parts_apart() {
        let videos = parse_videos(
            "{{video bilibili:BV1sFUtzoErg?p=2}}{width=560 align=center} {{video youtube:dQw4w9WgXcQ}} \
             {{video assets/0123456789ab.mp4}} {{video https://youtu.be/dQw4w9WgXcQ}}",
        );
        assert_eq!(videos, [
            VideoRef { platform: VideoPlatform::Bilibili, external_id: "BV1sFUtzoErg", part: 2 },
            VideoRef { platform: VideoPlatform::YouTube, external_id: "dQw4w9WgXcQ", part: 1 },
            VideoRef { platform: VideoPlatform::Local, external_id: "assets/0123456789ab.mp4", part: 1 },
        ]);
    }

    #[test]
    fn parses_anchor_points_and_ranges_in_milliseconds() {
        assert_eq!(parse_anchor("[12:35] 所有权"), Some((755_000, None)));
        assert_eq!(parse_anchor("[12:35-16:48] 片段"), Some((755_000, Some(1_008_000))));
        assert_eq!(parse_anchor("TODO [1:02:03] 复习"), Some((3_723_000, None)));
        assert_eq!(parse_anchor("DOING [#A] [00:05-00:09] 重点"), Some((5_000, Some(9_000))));
        assert_eq!(parse_anchor("[16:48-12:35]"), None);
        assert_eq!(parse_anchor("[1:60:00]"), None);
        assert_eq!(parse_anchor("正文 [12:35]"), None);
    }

    #[test]
    fn anchors_follow_the_nearest_video_ancestor_and_are_removed_with_blocks() -> Result<()> {
        let db = fixture()?;
        let page = find_or_create_page(&db, "Rust")?.id;
        let video = block(&db, page, None, "{{video youtube:dQw4w9WgXcQ}}")?;
        let late = block(&db, page, Some(video), "[16:00-18:00] 借用")?;
        let early = block(&db, page, Some(video), "[01:00] 所有权")?;
        let nested = block(&db, page, Some(early), "[02:00] 嵌套的子块也算")?;
        let other = block(&db, page, Some(video), "{{video bilibili:BV1sFUtzoErg?p=2}}")?;
        let other_note = block(&db, page, Some(other), "[00:30] 属于 B站分 P")?;
        block(&db, page, Some(video), "没有时间戳")?;

        let anchors = anchors_for_block(&db, video)?;
        assert_eq!(anchors.iter().map(|anchor| anchor.block_id).collect::<Vec<_>>(), [early, nested, late]);
        assert_eq!(anchors[2], VideoAnchor { block_id: late, start_ms: 960_000, end_ms: Some(1_080_000) });
        assert_eq!(anchors_for_block(&db, other)?.iter().map(|anchor| anchor.block_id).collect::<Vec<_>>(), [other_note]);

        save_block(&db, late, "改成普通文字", false, None)?;
        db.execute("DELETE FROM blocks WHERE id = ?1", &[Int(early)])?;
        assert!(anchors_for_block(&db, video)?.is_empty());
        assert_eq!(db.query("SELECT COUNT(*) FROM video_anchors", &[], |row| row.int(0))?, [1]);
        Ok(())
    }

    #[test]
    fn resources_progress_and_meta_round_trip() -> Result<()> {
        let db = fixture()?;
        let page = find_or_create_page(&db, "视频")?.id;
        let first = block(&db, page, None, "{{video bilibili:BV1sFUtzoErg}}")?;
        let second = block(&db, page, None, "再次引用 {{video bilibili:BV1sFUtzoErg}}")?;
        let part_two = block(&db, page, None, "{{video bilibili:BV1sFUtzoErg?p=2}}")?;
        let resource = block_video(&db, first)?.expect("video");
        assert_eq!(block_video(&db, second)?.expect("video").id, resource.id);
        assert_ne!(block_video(&db, part_two)?.expect("video").id, resource.id);

        save_progress(&db, resource.id, 61_500)?;
        save_progress(&db, resource.id, 62_000)?;
        save_meta(&db, resource.id, Some("  Rust 所有权  "), Some(197_000))?;
        save_meta(&db, resource.id, None, None)?;
        assert!(save_progress(&db, resource.id, -1).is_err());
        assert!(save_meta(&db, resource.id, None, Some(0)).is_err());
        let saved = block_video(&db, first)?.expect("video");
        assert_eq!((saved.title.as_deref(), saved.duration_ms, saved.progress_ms), (Some("Rust 所有权"), Some(197_000), Some(62_000)));
        assert_eq!(resources(&db)?.len(), 2);
        Ok(())
    }

    #[test]
    fn reindex_picks_up_notes_written_before_the_index_existed() -> Result<()> {
        let db = fixture()?;
        let page = find_or_create_page(&db, "旧笔记")?.id;
        let video = insert_block(&db, page, None, None)?.id;
        let note = insert_block(&db, page, None, Some(video))?.id;
        db.execute("UPDATE blocks SET content = '{{video assets/0123456789ab.mp4}}' WHERE id = ?1", &[Int(video)])?;
        db.execute("UPDATE blocks SET content = '[03:20] 旧时间戳' WHERE id = ?1", &[Int(note)])?;
        assert!(anchors_for_block(&db, video)?.is_empty());
        reindex_if_needed(&db)?;
        assert_eq!(anchors_for_block(&db, video)?, [VideoAnchor { block_id: note, start_ms: 200_000, end_ms: None }]);
        db.execute("DELETE FROM video_anchors", &[])?;
        reindex_if_needed(&db)?;
        assert!(anchors_for_block(&db, video)?.is_empty(), "已是最新版本时不应重复重建");
        Ok(())
    }
}
