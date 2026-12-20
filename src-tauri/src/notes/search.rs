use super::*;

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    All,
    Page,
    Block,
    Task,
    Card,
    Video,
}

#[derive(Serialize)]
pub struct Hit {
    page_id: i64,
    title: String,
    block_id: Option<i64>,
    snippet: Option<String>,
    kind: String,
}

#[derive(Serialize)]
pub struct Results {
    hits: Vec<Hit>,
    more: bool,
}

#[tauri::command]
pub async fn search_notes(
    database: State<'_, Database>,
    query: String,
    scope: Scope,
    offset: u32,
) -> Result<Results> {
    let path = database.path()?;
    tauri::async_runtime::spawn_blocking(move || search(&Db::open(&path)?, &query, scope, offset))
        .await
        .map_err(|e| e.to_string())?
}

pub(crate) fn search(db: &Db, query: &str, scope: Scope, offset: u32) -> Result<Results> {
    const LIMIT: usize = 30;
    let query = query.trim();
    let scope = match scope {
        Scope::All => "all",
        Scope::Page => "page",
        Scope::Block => "block",
        Scope::Task => "task",
        Scope::Card => "card",
        Scope::Video => "video",
    };
    // Literal substrings also work for single Chinese characters and code punctuation.
    // Keep the excerpt around the first match, using SQLite character offsets.
    let mut hits = db.query(
        "WITH RECURSIVE
         video_tree(id,page_id) AS (
           SELECT b.id,b.page_id FROM block_videos v JOIN blocks b ON b.id=v.block_id
           UNION SELECT b.id,b.page_id FROM blocks b JOIN video_tree v ON b.page_id=v.page_id AND b.parent_id=v.id
         ),
         matches AS (
           SELECT p.id AS page_id,p.title,NULL AS block_id,NULL AS snippet,'page' AS kind,
                  CASE WHEN p.title_lower=?1 THEN 0 WHEN instr(p.title_lower,?1)=1 THEN 1 ELSE 2 END AS rank,
                  p.title_lower AS sort_title
           FROM active_pages p WHERE ?3 IN ('all','page') AND instr(p.title_lower,?1)>0
           UNION ALL
           SELECT p.id,p.title,b.id,
                  CASE WHEN pos>37 THEN '…' ELSE '' END ||
                  substr(b.content,max(1,pos-36),112+length(?2)) ||
                  CASE WHEN length(b.content)>=max(1,pos-36)+112+length(?2) THEN '…' ELSE '' END,
                  CASE WHEN ?3 IN ('task','card','video') THEN ?3
                       WHEN b.marker IS NOT NULL THEN 'task'
                       WHEN c.block_id IS NOT NULL THEN 'card'
                       WHEN b.id IN (SELECT id FROM video_tree) THEN 'video'
                       ELSE 'block' END,
                  CASE WHEN pos=1 THEN 3 ELSE 4 END, ''
           FROM (SELECT *,instr(lower(content),lower(?2)) AS pos FROM blocks) b
           JOIN active_pages p ON p.id=b.page_id
           LEFT JOIN cards c ON c.block_id=b.id
           WHERE ?2<>'' AND ?3<>'page' AND pos>0
             AND (?3 IN ('all','block') OR (?3='task' AND b.marker IS NOT NULL)
                  OR (?3='card' AND (c.block_id IS NOT NULL OR b.parent_id IN (SELECT block_id FROM cards)))
                  OR (?3='video' AND b.id IN (SELECT id FROM video_tree)))
         )
         SELECT page_id,title,block_id,snippet,kind FROM matches
         ORDER BY rank,sort_title,block_id DESC,page_id LIMIT ?4 OFFSET ?5",
        &[Text(&query.to_lowercase()),Text(query),Text(scope),Int(LIMIT as i64 + 1),Int(offset.into())],
        |row| Hit {
            page_id:row.int(0),title:row.text(1).unwrap_or_default(),block_id:row.optional_int(2),
            snippet:row.text(3),kind:row.text(4).unwrap_or_default(),
        }
    )?;
    let more = hits.len() > LIMIT;
    hits.truncate(LIMIT);
    Ok(Results { hits, more })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Db {
        let db = Db::open(Path::new(":memory:")).unwrap();
        db.batch(include_str!("../schema.sql")).unwrap();
        db.batch("INSERT INTO pages(id,title,title_lower) VALUES(1,'Rust','rust'),(2,'Rust 入门','rust 入门'),(3,'Rust 隐藏','rust 隐藏');
         INSERT INTO trashed_pages(page_id) VALUES(3);
         INSERT INTO blocks(id,page_id,parent_id,position,content,marker) VALUES
         (1,1,NULL,0,'TODO Rust 三级缓存','TODO'),(2,2,NULL,0,'Rust #card',NULL),
         (3,2,2,0,'答案 100%_ Rust',NULL),(4,3,NULL,0,'Rust',NULL),
         (5,1,NULL,1,'课程',NULL),(6,1,5,0,'[01:23] Rust',NULL);
         INSERT INTO cards(block_id,due_day,created_at) VALUES(2,'2026-01-01',1);
         INSERT INTO video_resources(id,platform,external_id) VALUES(1,'local','test');
         INSERT INTO block_videos VALUES(5,0,1);").unwrap();
        db
    }
    #[test]
    fn scopes_and_literal_matching() {
        use Scope::*;
        let db = fixture();
        let ids = |q, s| {
            search(&db, q, s, 0)
                .unwrap()
                .hits
                .into_iter()
                .map(|h| h.block_id.unwrap_or(-h.page_id))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(" RUST ", All), [-1, -2, 2, 6, 3, 1]);
        assert_eq!(ids("rust", Page), [-1, -2]);
        assert_eq!(ids(" 缓 ", Block), [1]);
        assert_eq!(ids("%_", All), [3]);
        assert_eq!(ids("rust", Task), [1]);
        assert_eq!(ids("rust", Card), [2, 3]);
        assert_eq!(ids("rust", Video), [6]);
        assert_eq!(ids("", All), [-1, -2]);
    }
    #[test]
    fn excerpt_and_paging() {
        let db = fixture();
        db.batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<31)
         INSERT INTO blocks(page_id,position,content) SELECT 1,i+2,replace(hex(zeroblob(100)),'0','文')||'定位' FROM n;").unwrap();
        let first = search(&db, "定位", Scope::All, 0).unwrap();
        assert!(first.more);
        assert_eq!(first.hits.len(), 30);
        assert_eq!(
            first.hits[0].snippet.as_deref(),
            Some(format!("…{}定位", "文".repeat(36)).as_str())
        );
        let last = search(&db, "定位", Scope::All, 30).unwrap();
        assert!(!last.more);
        assert_eq!(last.hits.len(), 1);
        assert!(
            !first
                .hits
                .iter()
                .any(|h| h.block_id == last.hits[0].block_id)
        );
    }
}
