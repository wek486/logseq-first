//! Exchange logical notes, never SQLite files, local paths or table names.
use super::*;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

const LIMIT: usize = 64 * 1024 * 1024;
const FORMAT: &str = "logseq-first.notes/1";
const INVALID: &str = "笔记数据格式不正确或版本不兼容";
type Pages = BTreeMap<String, Sheet>;
#[cfg(desktop)]
type Base = BTreeMap<String, String>;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Report {
    pub received: usize,
    pub sent: usize,
    pub conflicts: usize,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Sheet {
    title: String,
    journal: bool,
    favorite: bool,
    blocks: Vec<Item>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Item {
    key: String,
    parent: Option<usize>,
    content: String,
    collapsed: bool,
    task: Option<(Option<i64>, Option<String>, Option<String>)>,
    timing: Option<(Option<i64>, Option<i64>, Option<i64>)>,
    card: Option<Card>,
    reviews: Vec<Review>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Card {
    due: String,
    interval: i64,
    ease: i64,
    reps: i64,
    lapses: i64,
    last: Option<String>,
    created: i64,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Review {
    at: i64,
    day: String,
    rating: String,
    new: bool,
    previous: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    uid: String,
    pages: Pages,
    // Only receipts, not the titles of deleted pages or other devices' notes.
    receipts: Vec<String>,
    hidden: BTreeSet<String>,
}
#[derive(Serialize, Deserialize)]
struct Reply {
    sender: String,
    request: String,
    pages: Pages,
    report: Report,
}
#[cfg(any(target_os = "android", test))]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable {
    format: String,
    pages: Vec<Sheet>,
    checksum: String,
}

fn json<T: Serialize>(data: &T) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    if bytes.len() > LIMIT {
        return Err("数据超过 64 MiB，请拆分图谱".into());
    }
    Ok(bytes)
}
fn parse<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T> {
    if data.len() > LIMIT {
        return Err(INVALID.into());
    }
    serde_json::from_slice(data).map_err(|_| INVALID.into())
}
fn digest(data: &[u8]) -> String {
    crate::assets::sha256::hex_digest_reader(data).expect("reading a byte slice")
}
fn hash<T: Serialize>(data: &T) -> Result<String> {
    Ok(digest(&json(data)?))
}
fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn date(s: &str) -> bool {
    s.len() == 10
        && s.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}
fn validate(pages: &Pages) -> Result<()> {
    if pages.len() > 100_000 {
        return Err(INVALID.into());
    }
    for (name, p) in pages {
        if name.is_empty()
            || name != &p.title.to_lowercase()
            || p.title.trim() != p.title
            || p.title.contains('\0')
            || (p.journal && !date(name))
        {
            return Err(INVALID.into());
        }
        let mut depths = Vec::<usize>::new();
        let mut keys = HashSet::new();
        for b in &p.blocks {
            let depth = match b.parent {
                None => 0,
                Some(i) => *depths.get(i).ok_or(INVALID)? + 1,
            };
            if depth > 256 || !valid_id(&b.key) || !keys.insert(&b.key) || b.content.contains('\0')
            {
                return Err(INVALID.into());
            }
            depths.push(depth);
            if let Some(c) = &b.card {
                if !date(&c.due)
                    || !(0..=36500).contains(&c.interval)
                    || !(130..=1000000).contains(&c.ease)
                    || !(0..=10000000).contains(&c.reps)
                    || !(0..=10000000).contains(&c.lapses)
                    || c.last.as_deref().is_some_and(|s| !date(s))
                {
                    return Err(INVALID.into());
                }
            }
            for r in &b.reviews {
                if !date(&r.day)
                    || !matches!(r.rating.as_str(), "again" | "hard" | "good" | "easy")
                    || !review::valid_previous(&r.previous)
                {
                    return Err(INVALID.into());
                }
            }
            if let Some((_, a, b)) = &b.task
                && [a, b].into_iter().flatten().any(|s| !date(s))
            {
                return Err(INVALID.into());
            }
            if let Some((at, progress, reminder)) = b.timing
                && (at.is_some_and(|n| !(0..=253402300799999).contains(&n))
                    || progress.is_some_and(|n| !(0..=100).contains(&n))
                    || reminder.is_some_and(|n| !(1..=525600).contains(&n)))
            {
                return Err(INVALID.into());
            }
        }
    }
    Ok(())
}

fn read_pages(db: &Db) -> Result<Pages> {
    db.batch("INSERT OR IGNORE INTO sync_keys(block_id,uid) SELECT id,lower(hex(randomblob(16))) FROM blocks WHERE id NOT IN (SELECT block_id FROM sync_keys)")?;
    let mut reviews = HashMap::<i64, Vec<Review>>::new();
    for (id,r) in db.query("SELECT block_id,reviewed_at,reviewed_day,rating,was_new,prev_state FROM review_log ORDER BY id",&[],|r|(r.int(0),Review{at:r.int(1),day:r.text(2).unwrap(),rating:r.text(3).unwrap(),new:r.int(4)!=0,previous:r.text(5).unwrap()}))?{
        reviews.entry(id).or_default().push(r);
    }
    let mut pages = Pages::new();
    for (id,title,journal,favorite) in db.query("SELECT p.id,p.title,p.is_journal,f.page_id FROM active_pages p LEFT JOIN favorite_pages f ON p.id=f.page_id",&[],|r|(r.int(0),r.text(1).unwrap(),r.int(2)!=0,r.optional_int(3).is_some()))?{
        let items=db.query("SELECT b.id,b.parent_id,k.uid,b.content,b.collapsed,
        m.block_id,m.completed_at,m.scheduled_day,m.deadline_day,t.block_id,t.deadline_at,t.progress,t.reminder_minutes,
        c.block_id,c.due_day,c.interval_days,c.ease,c.reps,c.lapses,c.last_reviewed_day,c.created_at
        FROM blocks b JOIN sync_keys k ON b.id=k.block_id LEFT JOIN task_meta m ON b.id=m.block_id
        LEFT JOIN task_timing t ON b.id=t.block_id LEFT JOIN cards c ON b.id=c.block_id
        WHERE b.page_id=?1 ORDER BY b.parent_id,b.position,b.id",&[Int(id)],|r|{
            (r.int(0),r.optional_int(1),Item{
                key:r.text(2).unwrap(),parent:None,content:r.text(3).unwrap(),collapsed:r.int(4)!=0,
                task:r.optional_int(5).map(|_|(r.optional_int(6),r.text(7),r.text(8))),
                timing:r.optional_int(9).map(|_|(r.optional_int(10),r.optional_int(11),r.optional_int(12))),
                card:r.optional_int(13).map(|_|Card{due:r.text(14).unwrap(),interval:r.int(15),ease:r.int(16),reps:r.int(17),lapses:r.int(18),last:r.text(19),created:r.int(20)}),
                reviews:vec![]
            })
        })?;
        let count=items.len();
        let mut children=HashMap::<Option<i64>,Vec<_>>::new();
        for (bid,parent,mut item) in items {
            item.reviews=reviews.remove(&bid).unwrap_or_default();
            children.entry(parent).or_default().push((bid,item));
        }
        let mut blocks=Vec::with_capacity(count);
        let mut queue=std::collections::VecDeque::from([(None,None)]);
        while let Some((parent,index))=queue.pop_front(){
            for (bid,mut item) in children.remove(&parent).unwrap_or_default(){
                item.parent=index;
                queue.push_back((Some(bid),Some(blocks.len())));
                blocks.push(item);
            }
        }
        if count!=blocks.len(){return Err("笔记层级异常，已停止同步".into())}
        pages.insert(title.to_lowercase(),Sheet{title,journal,favorite,blocks});
    }
    validate(&pages)?;
    Ok(pages)
}

fn opt(n: Option<i64>) -> crate::sqlite::Value<'static> {
    n.map_or(Null, Int)
}
fn text(s: &Option<String>) -> crate::sqlite::Value<'_> {
    s.as_deref().map_or(Null, Text)
}
fn write_meta(db: &Db, id: i64, b: &Item) -> Result<()> {
    db.execute("DELETE FROM task_meta WHERE block_id=?1", &[Int(id)])?;
    if let Some((completed, start, end)) = &b.task {
        db.execute("INSERT INTO task_meta(block_id,completed_at,scheduled_day,deadline_day) VALUES(?1,?2,?3,?4)",&[Int(id),opt(*completed),text(start),text(end)])?;
    }
    db.execute("DELETE FROM task_timing WHERE block_id=?1", &[Int(id)])?;
    if let Some((deadline, progress, reminder)) = b.timing {
        db.execute("INSERT INTO task_timing(block_id,deadline_at,progress,reminder_minutes) VALUES(?1,?2,?3,?4)",&[Int(id),opt(deadline),opt(progress),opt(reminder)])?;
    }
    db.execute("DELETE FROM cards WHERE block_id=?1", &[Int(id)])?;
    if let Some(c) = &b.card {
        db.execute("INSERT INTO cards(block_id,due_day,interval_days,ease,reps,lapses,last_reviewed_day,created_at)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",&[Int(id),Text(&c.due),Int(c.interval),Int(c.ease),Int(c.reps),Int(c.lapses),text(&c.last),Int(c.created)])?;
    }
    db.execute("DELETE FROM review_log WHERE block_id=?1", &[Int(id)])?;
    for r in &b.reviews {
        db.execute("INSERT INTO review_log(block_id,reviewed_at,reviewed_day,rating,was_new,prev_state) VALUES(?1,?2,?3,?4,?5,?6)",
            &[Int(id),Int(r.at),Text(&r.day),Text(&r.rating),Int(r.new.into()),Text(&r.previous)])?;
    }
    Ok(())
}

// Match stable block identities within a page. Moving retained children first avoids
// cascading deletes and keeps local comments and decorations on surviving blocks.
fn write_page(db: &Db, p: &Sheet) -> Result<()> {
    let page = find_or_create_page(db, &p.title)?.id;
    if !db
        .query(
            "SELECT 1 FROM trashed_pages WHERE page_id=?1",
            &[Int(page)],
            |_| (),
        )?
        .is_empty()
    {
        return Err("同名页面在回收站中，请先恢复".into());
    }
    db.execute(
        "UPDATE pages SET title=?1,is_journal=?2,journal_day=?3 WHERE id=?4",
        &[
            Text(&p.title),
            Int(p.journal.into()),
            if p.journal { Text(&p.title) } else { Null },
            Int(page),
        ],
    )?;
    db.execute(
        if p.favorite {
            "INSERT OR IGNORE INTO favorite_pages(page_id) VALUES(?1)"
        } else {
            "DELETE FROM favorite_pages WHERE page_id=?1"
        },
        &[Int(page)],
    )?;
    let mut old:HashMap<_,_>=db.query("SELECT k.uid,b.id FROM blocks b JOIN sync_keys k ON k.block_id=b.id WHERE b.page_id=?1",&[Int(page)],|r|(r.text(0).unwrap(),r.int(1)))?.into_iter().collect();
    let mut ids = Vec::new();
    let mut positions = HashMap::new();
    for b in &p.blocks {
        let parent = b.parent.map(|i| ids[i]);
        let position = positions.entry(parent).or_insert(0i64);
        let id = if let Some(id) = old.remove(&b.key) {
            db.execute(
                "UPDATE blocks SET parent_id=?1,position=?2 WHERE id=?3",
                &[opt(parent), Int(*position), Int(id)],
            )?;
            id
        } else {
            db.execute(
                "INSERT INTO blocks(page_id,parent_id,position) VALUES(?1,?2,?3)",
                &[Int(page), opt(parent), Int(*position)],
            )?;
            let id = db.inserted_id();
            db.execute(
                "INSERT INTO sync_keys(block_id,uid) VALUES(?1,?2)",
                &[Int(id), Text(&b.key)],
            )?;
            id
        };
        *position += 1;
        ids.push(id);
        save_block(db, id, &b.content, b.collapsed, None)?;
        write_meta(db, id, b)?;
    }
    for id in old.values() {
        db.execute("DELETE FROM blocks WHERE id=?1", &[Int(*id)])?;
    }
    Ok(())
}

#[cfg(any(target_os = "android", test))]
pub(super) fn export_json(db: &Db) -> Result<Vec<u8>> {
    db.transaction(|| {
        let pages: Vec<_> = read_pages(db)?.into_values().collect();
        json(&Portable {
            format: FORMAT.into(),
            checksum: hash(&pages)?,
            pages,
        })
    })
}
#[cfg(any(target_os = "android", test))]
pub(super) fn import_json(db: &Db, data: &[u8]) -> Result<()> {
    let file: Portable = parse(data)?;
    if file.format != FORMAT || hash(&file.pages)? != file.checksum {
        return Err("备份版本不兼容或校验失败".into());
    }
    let count = file.pages.len();
    let pages: Pages = file
        .pages
        .into_iter()
        .map(|p| (p.title.to_lowercase(), p))
        .collect();
    if count != pages.len() {
        return Err(INVALID.into());
    }
    validate(&pages)?;
    db.transaction(|| {
        if !db
            .query("SELECT 1 FROM pages LIMIT 1", &[], |_| ())?
            .is_empty()
        {
            return Err("便携备份只能导入空图谱".into());
        }
        for p in pages.values() {
            write_page(db, p)?
        }
        Ok(())
    })
}

fn uid(db: &Db) -> Result<String> {
    db.batch(
        "INSERT OR IGNORE INTO sync_meta(singleton,uid) VALUES(1,lower(hex(randomblob(16))))",
    )?;
    Ok(db
        .query("SELECT uid FROM sync_meta", &[], |r| r.text(0).unwrap())?
        .remove(0))
}
fn hidden(db: &Db) -> Result<BTreeSet<String>> {
    Ok(db
        .query(
            "SELECT title_lower FROM pages JOIN trashed_pages ON pages.id=page_id",
            &[],
            |r| digest(r.text(0).unwrap().as_bytes()),
        )?
        .into_iter()
        .collect())
}
fn envelope(db: &Db) -> Result<Envelope> {
    let receipts = db
        .query(
            "SELECT peer,title_lower,digest FROM sync_base ORDER BY peer,title_lower",
            &[],
            |r| hash(&(r.text(0).unwrap(), r.text(1).unwrap(), r.text(2).unwrap())),
        )?
        .into_iter()
        .collect::<Result<_>>()?;
    Ok(Envelope {
        format: FORMAT.into(),
        uid: uid(db)?,
        pages: read_pages(db)?,
        receipts,
        hidden: hidden(db)?,
    })
}
pub(super) fn offer(database: &Database, graph_id: i64) -> Result<Vec<u8>> {
    let db = Db::open(&backup::checked_path(database, graph_id)?)?;
    db.transaction(|| json(&envelope(&db)?))
}

#[cfg(desktop)]
fn same_body(a: &Sheet, b: &Sheet) -> bool {
    a.title == b.title
        && a.journal == b.journal
        && a.favorite == b.favorite
        && a.blocks.len() == b.blocks.len()
        && a.blocks.iter().zip(&b.blocks).all(|(x, y)| {
            let mut x = x.clone();
            x.key.clone_from(&y.key);
            &x == y
        })
}
#[cfg(desktop)]
fn blank(p: &Sheet) -> bool {
    !p.favorite
        && (p.blocks.is_empty()
            || p.blocks.len() == 1
                && p.blocks[0].content.is_empty()
                && p.blocks[0].card.is_none()
                && p.blocks[0].task.is_none())
}

#[cfg(desktop)]
fn merge(db: &Db, local: &Pages, remote: Envelope) -> Result<(Pages, Report)> {
    if remote.format != FORMAT || !valid_id(&remote.uid) {
        return Err(INVALID.into());
    }
    validate(&remote.pages)?;
    let me = uid(db)?;
    if remote.uid == me {
        return Err("两端图谱身份重复，请恢复为新图谱再同步".into());
    }
    let base: Base = db
        .query(
            "SELECT title_lower,digest FROM sync_base WHERE peer=?1",
            &[Text(&remote.uid)],
            |r| (r.text(0).unwrap(), r.text(1).unwrap()),
        )?
        .into_iter()
        .collect();
    let receipts: HashSet<_> = remote.receipts.into_iter().collect();
    let mut skipped = remote.hidden;
    skipped.extend(hidden(db)?);
    let mut merged = local.clone();
    merged.retain(|k, _| !skipped.contains(&digest(k.as_bytes())));
    let mut report = Report::default();
    for (name, mobile) in &remote.pages {
        if skipped.contains(&digest(name.as_bytes())) {
            continue;
        }
        let Some(pc) = local.get(name) else {
            merged.insert(name.clone(), mobile.clone());
            continue;
        };
        if pc == mobile {
            continue;
        }
        let old = base.get(name);
        let pc_hash = hash(pc)?;
        let mobile_hash = hash(mobile)?;
        // A receipt records what the phone actually committed. A lost reply
        // cannot advance this proof even when the desktop transaction succeeded.
        let unchanged =
            |h: &str| -> Result<bool> { Ok(receipts.contains(&hash(&(&me, name, h))?)) };
        if unchanged(&mobile_hash)? {
            continue;
        }
        if (old == Some(&pc_hash) && unchanged(&pc_hash)?)
            || (old.is_none() && blank(pc) && !blank(mobile))
        {
            merged.insert(name.clone(), mobile.clone());
        } else if same_body(pc, mobile) || (old.is_none() && blank(mobile)) {
            continue;
        } else {
            let mut copy = mobile.clone();
            copy.journal = false;
            let mut suffix = 1;
            loop {
                copy.title = format!(
                    "{} · 手机冲突 {}{}",
                    mobile.title,
                    &mobile_hash[..12],
                    if suffix == 1 {
                        String::new()
                    } else {
                        format!("-{suffix}")
                    }
                );
                let key = copy.title.to_lowercase();
                if !skipped.contains(&digest(key.as_bytes()))
                    && [&merged, &remote.pages]
                        .iter()
                        .all(|pages| pages.get(&key).is_none_or(|v| v == &copy))
                {
                    merged.insert(key, copy);
                    break;
                }
                suffix += 1;
            }
            report.conflicts += 1;
        }
    }
    for (k, p) in &merged {
        report.received += usize::from(local.get(k) != Some(p));
        report.sent += usize::from(remote.pages.get(k) != Some(p));
    }
    Ok((merged, report))
}

fn apply(
    database: &Database,
    graph: i64,
    db: &Db,
    peer: &str,
    before: &Pages,
    after: &Pages,
) -> Result<()> {
    let path = backup::checked_path(database, graph)?;
    if after.iter().any(|(k, p)| before.get(k) != Some(p)) {
        backup::before_sync(&path, database.asset_root(), graph)?;
    }
    for (k, page) in after {
        if before.get(k) != Some(page) {
            write_page(db, page)?;
        }
        db.execute(
            "INSERT INTO sync_base(peer,title_lower,digest) VALUES(?1,?2,?3)
        ON CONFLICT(peer,title_lower) DO UPDATE SET digest=excluded.digest WHERE digest<>excluded.digest",
            &[Text(peer), Text(k), Text(&hash(page)?)],
        )?;
    }
    backup::checked_path(database, graph)?;
    Ok(())
}
#[cfg(desktop)]
pub(super) fn exchange(
    database: &Database,
    graph_id: i64,
    offer: &[u8],
) -> Result<(Vec<u8>, Report)> {
    let remote: Envelope = parse(offer)?;
    let peer = remote.uid.clone();
    let _lock = backup::lock()?;
    backup::checked_path(database, graph_id)?;
    let db = database.edit()?;
    db.transaction(|| {
        let local = read_pages(&db)?;
        let (pages, report) = merge(&db, &local, remote)?;
        let reply = Reply {
            sender: uid(&db)?,
            request: digest(offer),
            pages,
            report: report.clone(),
        };
        let bytes = json(&reply)?;
        apply(database, graph_id, &db, &peer, &local, &reply.pages)?;
        Ok((bytes, report))
    })
}
pub(super) fn finish(
    database: &Database,
    graph_id: i64,
    offer: &[u8],
    reply: &[u8],
) -> Result<Report> {
    let mut response: Reply = parse(reply)?;
    if !valid_id(&response.sender) || response.request != digest(offer) {
        return Err(INVALID.into());
    }
    validate(&response.pages)?;
    let _lock = backup::lock()?;
    backup::checked_path(database, graph_id)?;
    let db = database.edit()?;
    db.transaction(|| {
        let now = envelope(&db)?;
        if json(&now)? != offer {
            return Err("同步期间手机笔记已修改，未覆盖本机内容，请重新配对".into());
        }
        apply(
            database,
            graph_id,
            &db,
            &response.sender,
            &now.pages,
            &response.pages,
        )?;
        std::mem::swap(&mut response.report.received, &mut response.report.sent);
        Ok(response.report)
    })
}
#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    fn pair(run: impl FnOnce(&Database, &Database) -> Result<()>) -> Result<()> {
        let root = std::env::temp_dir().join(format!("lf-merge-{}", getrandom::u64().unwrap()));
        let create = |name: &str| -> Result<Database> {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            Database::new(dir)
        };
        let pc = create("pc")?;
        let phone = create("phone")?;
        pc.open()?.batch(
            "INSERT INTO pages(title,title_lower) VALUES('中文','中文');
            INSERT INTO blocks(page_id,position,content) VALUES(1,0,'原文')",
        )?;
        let result = run(&pc, &phone);
        std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
        result
    }
    fn round(pc: &Database, mobile: &Database) -> Result<Report> {
        let data = offer(mobile, 1)?;
        let (reply, _) = exchange(pc, 1, &data)?;
        finish(mobile, 1, &data, &reply)
    }
    fn contents(db: &Database) -> Result<Vec<String>> {
        db.open()?
            .query("SELECT content FROM blocks ORDER BY content", &[], |r| {
                r.text(0).unwrap()
            })
    }

    #[test]
    fn simultaneous_edits_and_lost_response_preserve_both_once() -> Result<()> {
        pair(|pc, m| {
            assert_eq!(round(pc, m)?.received, 1);
            pc.open()?.batch("UPDATE blocks SET content='PC'")?;
            m.open()?.batch("UPDATE blocks SET content='Android'")?;
            let data = offer(m, 1)?;
            let (_, r) = exchange(pc, 1, &data)?;
            assert_eq!(r.conflicts, 1);
            // Lost reply. Re-run the complete handshake before either peer edits again.
            round(pc, m)?;
            for db in [pc, m] {
                assert_eq!(contents(db)?, ["Android", "PC"])
            }
            let r = round(pc, m)?;
            assert_eq!((r.sent, r.received, r.conflicts), (0, 0, 0));
            Ok(())
        })
    }
    #[test]
    fn one_sided_edits_deletion_trash_and_stale_phone_snapshot() -> Result<()> {
        pair(|pc, m| {
            round(pc, m)?;
            m.open()?.batch("UPDATE blocks SET content='手机'")?;
            assert_eq!(round(pc, m)?.sent, 1);
            assert_eq!(contents(pc)?, ["手机"]);
            pc.open()?.batch("UPDATE blocks SET content='电脑'")?;
            let data = offer(m, 1)?;
            let (reply, _) = exchange(pc, 1, &data)?;
            m.open()?.batch("UPDATE blocks SET content='并发'")?;
            assert!(finish(m, 1, &data, &reply).is_err());
            assert_eq!(contents(m)?, ["并发"]);
            assert_eq!(round(pc, m)?.conflicts, 1);
            m.open()?.batch("DELETE FROM blocks WHERE content='电脑'")?;
            round(pc, m)?;
            assert_eq!(contents(pc)?, ["并发"]);
            pc.open()?
                .batch("INSERT INTO trashed_pages(page_id) SELECT page_id FROM blocks")?;
            m.open()?
                .batch("UPDATE blocks SET content='不覆盖回收站'")?;
            assert_eq!(round(pc, m)?.sent, 0);
            assert_eq!(contents(pc)?, ["并发"]);
            Ok(())
        })
    }
    #[test]
    fn portable_round_trip_rejects_corrupt_or_cyclic_data() -> Result<()> {
        pair(|pc, m| {
            let db = pc.open()?;
            db.batch(
                "INSERT INTO blocks(page_id,parent_id,position,content) VALUES(1,1,0,'答案');
              INSERT INTO favorite_pages(page_id) VALUES(1)",
            )?;
            save_block(&db, 1, "TODO 问题 #card", false, Some("2026-12-19"))?;
            db.batch("INSERT INTO task_timing(block_id,progress) VALUES(1,25)")?;
            let data = export_json(&db)?;
            let mut portable: Portable = parse(&data)?;
            let block = portable
                .pages
                .iter_mut()
                .flat_map(|s| &mut s.blocks)
                .next()
                .unwrap();
            block.parent = Some(0);
            assert!(import_json(&m.open()?, &json(&portable)?).is_err());
            portable.checksum = hash(&portable.pages)?;
            assert!(import_json(&m.open()?, &json(&portable)?).is_err());
            assert!(contents(m)?.is_empty());
            import_json(&m.open()?, &data)?;
            assert!(export_json(&m.open()?)? == data);
            Ok(())
        })
    }
}
