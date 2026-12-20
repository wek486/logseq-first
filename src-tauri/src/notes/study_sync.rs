//! Learning progress travels with the notes: playback position, "watch later" and completion
//! marks, courses and the daily goal. Records are matched by natural keys (a video is
//! platform:id:part, a course its lower-case name, a lesson block its sync uid) and each one
//! keeps the side that changed it last (study_stamps, filled by triggers).
use super::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Study {
    videos: BTreeMap<String, Clip>,
    courses: BTreeMap<String, Course>,
    goal: Option<Stamped<i64>>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(deny_unknown_fields)]
struct Clip {
    position: Option<Stamped<i64>>,
    mark: Option<Stamped<Mark>>,
    /// Watched time can only grow; both sides keep the larger total.
    watched: i64,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Mark {
    later: bool,
    done: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Course {
    name: String,
    /// (video, lesson block uid, title) in order. Empty for a deleted course.
    lessons: Vec<(String, String, String)>,
    at: i64,
    gone: bool,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Stamped<T> {
    value: T,
    at: i64,
}

fn valid_video(key: &str) -> bool {
    let mut parts = key.splitn(3, ':');
    let (Some(platform), Some(id), Some(part)) = (parts.next(), parts.next(), parts.next()) else { return false };
    matches!(platform, "bilibili" | "youtube" | "local")
        && !id.is_empty() && id.len() <= 200 && !id.contains(':')
        && part.parse::<i64>().is_ok_and(|n| (1..=9999).contains(&n))
}

pub(super) fn validate(study: &Study) -> Result<()> {
    let bad = study.videos.len() > 100_000
        || study.courses.len() > 10_000
        || study.goal.as_ref().is_some_and(|g| !(1..=100).contains(&g.value))
        || study.videos.iter().any(|(k, v)| {
            !valid_video(k)
                || v.watched < 0
                || v.position.as_ref().is_some_and(|p| p.value < 0)
                || v.mark.as_ref().is_some_and(|m| m.value.done.as_ref().is_some_and(|d| d.len() != 10))
        })
        || study.courses.iter().any(|(k, c)| {
            c.name.trim().is_empty()
                || c.name.chars().count() > 100
                || *k != c.name.to_ascii_lowercase()
                || c.lessons.len() > 1000
                || (c.gone && !c.lessons.is_empty())
                || c.lessons.iter().any(|(v, uid, title)| {
                    !valid_video(v) || uid.len() != 32 || title.trim().is_empty() || title.chars().count() > 300
                })
        });
    if bad { Err("学习记录格式不正确".into()) } else { Ok(()) }
}

fn stamps(db: &Db) -> Result<BTreeMap<String, (i64, bool)>> {
    Ok(db.query("SELECT key,at,gone FROM study_stamps", &[], |r| (r.text(0).unwrap_or_default(), (r.int(1), r.int(2) != 0)))?
        .into_iter()
        .collect())
}

/// This device's learning records. Blocks must already have sync uids (read_pages assigns them).
pub(super) fn export(db: &Db) -> Result<Study> {
    let stamps = stamps(db)?;
    let at = |key: &str| stamps.get(key).map_or(0, |s| s.0);
    let mut study = Study::default();
    for (key, position, later, done, watched) in db.query(
        "SELECT r.platform||':'||r.external_id||':'||r.part,g.position_ms,s.later,s.completed_day,s.watched_ms
         FROM video_resources r LEFT JOIN video_progress g ON g.video_id=r.id LEFT JOIN video_study s ON s.video_id=r.id
         WHERE g.video_id IS NOT NULL OR s.video_id IS NOT NULL",
        &[],
        |r| (r.text(0).unwrap_or_default(), r.optional_int(1), r.optional_int(2), r.text(3), r.optional_int(4)),
    )? {
        let marked = later.is_some_and(|n| n != 0) || done.is_some() || stamps.contains_key(&format!("mark:{key}"));
        study.videos.insert(key.clone(), Clip {
            position: position.map(|value| Stamped { value, at: at(&format!("pos:{key}")) }),
            mark: marked.then(|| Stamped {
                value: Mark { later: later.is_some_and(|n| n != 0), done },
                at: at(&format!("mark:{key}")),
            }),
            watched: watched.unwrap_or(0),
        });
    }
    for (id, name) in db.query("SELECT id,name FROM courses", &[], |r| (r.int(0), r.text(1).unwrap_or_default()))? {
        let lessons = db.query(
            "SELECT r.platform||':'||r.external_id||':'||r.part,k.uid,l.title FROM course_lessons l
             JOIN video_resources r ON r.id=l.video_id JOIN sync_keys k ON k.block_id=l.block_id
             WHERE l.course_id=?1 ORDER BY l.position",
            &[Int(id)],
            |r| (r.text(0).unwrap_or_default(), r.text(1).unwrap_or_default(), r.text(2).unwrap_or_default()),
        )?;
        // Same folding as SQLite lower() and NOCASE, which the triggers and the unique index use.
        let key = name.to_ascii_lowercase();
        let at = at(&format!("course:{key}"));
        study.courses.insert(key, Course { name, lessons, at, gone: false });
    }
    for (key, (at, gone)) in &stamps {
        if let Some(name) = key.strip_prefix("course:").filter(|_| *gone) {
            study.courses.entry(name.to_string()).or_insert(Course { name: name.to_string(), lessons: vec![], at: *at, gone: true });
        }
    }
    let goal = db.query("SELECT daily_goal FROM study_settings WHERE id=1", &[], |r| r.int(0))?;
    study.goal = goal.first().map(|&value| Stamped { value, at: at("goal") });
    Ok(study)
}

/// Combine two record sets. `ties` decides equal timestamps: the desktop keeps its own,
/// the phone takes the desktop's merged answer, so both end up identical.
pub(super) fn merge(local: &Study, remote: &Study, remote_wins_ties: bool) -> Study {
    fn pick<T: Clone>(a: &Option<Stamped<T>>, b: &Option<Stamped<T>>, ties: bool) -> Option<Stamped<T>> {
        match (a, b) {
            (Some(a), Some(b)) => Some(if b.at > a.at || (ties && b.at == a.at) { b } else { a }.clone()),
            (a, b) => a.clone().or_else(|| b.clone()),
        }
    }
    let mut out = Study { goal: pick(&local.goal, &remote.goal, remote_wins_ties), ..Study::default() };
    for key in local.videos.keys().chain(remote.videos.keys()) {
        let empty = Clip::default();
        let (a, b) = (local.videos.get(key).unwrap_or(&empty), remote.videos.get(key).unwrap_or(&empty));
        out.videos.insert(key.clone(), Clip {
            position: pick(&a.position, &b.position, remote_wins_ties),
            mark: pick(&a.mark, &b.mark, remote_wins_ties),
            watched: a.watched.max(b.watched),
        });
    }
    for key in local.courses.keys().chain(remote.courses.keys()) {
        let course = match (local.courses.get(key), remote.courses.get(key)) {
            (Some(a), Some(b)) => if b.at > a.at || (remote_wins_ties && b.at == a.at) { b } else { a },
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => continue,
        };
        out.courses.insert(key.clone(), course.clone());
    }
    out
}

fn stamp(db: &Db, key: &str, at: i64, gone: bool) -> Result<()> {
    db.execute(
        "INSERT INTO study_stamps(key,at,gone) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=excluded.gone",
        &[Text(key), Int(at), Int(gone.into())],
    )
}

fn video_id(db: &Db, key: &str) -> Result<Option<i64>> {
    let mut parts = key.splitn(3, ':');
    let (platform, id, part) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    Ok(db.query(
        "SELECT id FROM video_resources WHERE platform=?1 AND external_id=?2 AND part=?3",
        &[Text(platform), Text(id), Int(part.parse().unwrap_or(0))],
        |r| r.int(0),
    )?.pop())
}

/// Write the records of `target` that differ from `local`. Videos and lesson blocks this
/// device does not have yet are skipped; they arrive again with the next round.
pub(super) fn apply(db: &Db, local: &Study, target: &Study) -> Result<()> {
    if let Some(goal) = target.goal.as_ref().filter(|g| Some(*g) != local.goal.as_ref()) {
        db.execute("UPDATE study_settings SET daily_goal=?1 WHERE id=1", &[Int(goal.value)])?;
        stamp(db, "goal", goal.at, false)?;
    }
    for (key, clip) in &target.videos {
        let before = local.videos.get(key);
        if before == Some(clip) { continue }
        let Some(id) = video_id(db, key)? else { continue };
        if let Some(p) = clip.position.as_ref().filter(|p| before.and_then(|b| b.position.as_ref()) != Some(*p)) {
            db.execute(
                "INSERT INTO video_progress(video_id,position_ms) VALUES(?1,?2)
                 ON CONFLICT(video_id) DO UPDATE SET position_ms=excluded.position_ms,updated_at=CURRENT_TIMESTAMP",
                &[Int(id), Int(p.value)],
            )?;
            stamp(db, &format!("pos:{key}"), p.at, false)?;
        }
        let mark = clip.mark.as_ref().filter(|m| before.and_then(|b| b.mark.as_ref()) != Some(*m));
        if mark.is_some() || before.map_or(0, |b| b.watched) < clip.watched {
            let (later, done) = clip.mark.as_ref().map_or((false, None), |m| (m.value.later, m.value.done.as_deref()));
            db.execute(
                "INSERT INTO video_study(video_id,watched_ms,later,completed_day) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(video_id) DO UPDATE SET watched_ms=max(watched_ms,excluded.watched_ms),later=excluded.later,
                   completed_day=excluded.completed_day",
                &[Int(id), Int(clip.watched), Int(later.into()), done.map_or(Null, Text)],
            )?;
            match mark {
                Some(m) => stamp(db, &format!("mark:{key}"), m.at, false)?,
                // Only the watched total changed: keep the existing mark stamp.
                None => if let Some(m) = before.and_then(|b| b.mark.as_ref()) { stamp(db, &format!("mark:{key}"), m.at, false)? }
                    else { db.execute("DELETE FROM study_stamps WHERE key=?1", &[Text(&format!("mark:{key}"))])? },
            }
        }
    }
    for (key, course) in &target.courses {
        if local.courses.get(key) == Some(course) { continue }
        db.execute("DELETE FROM courses WHERE lower(name)=?1", &[Text(key)])?;
        if !course.gone {
            db.execute("INSERT INTO courses(name) VALUES(?1)", &[Text(&course.name)])?;
            let id = db.inserted_id();
            let mut seen = BTreeSet::new();
            for (position, (video, uid, title)) in course.lessons.iter().enumerate() {
                let Some(video) = video_id(db, video)? else { continue };
                let Some(block) = db.query("SELECT block_id FROM sync_keys WHERE uid=?1", &[Text(uid)], |r| r.int(0))?.pop() else { continue };
                if !seen.insert(video) { continue }
                db.execute(
                    "INSERT INTO course_lessons(course_id,video_id,block_id,title,position) VALUES(?1,?2,?3,?4,?5)",
                    &[Int(id), Int(video), Int(block), Text(title), Int(position as i64)],
                )?;
            }
        }
        stamp(db, &format!("course:{key}"), course.at, course.gone)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Result<Db> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        Ok(db)
    }
    fn lesson_page(db: &Db, uid: &str) -> Result<i64> {
        let page = find_or_create_page(db, "课程 · P1")?;
        let block = insert_block(db, page.id, None, None)?.id;
        save_block(db, block, "{{video bilibili:BV1234567890?p=1}}", false, None)?;
        db.execute("INSERT INTO sync_keys(block_id,uid) VALUES(?1,?2)", &[Int(block), Text(uid)])?;
        Ok(block)
    }
    const UID: &str = "0123456789abcdef0123456789abcdef";
    const KEY: &str = "bilibili:BV1234567890:1";

    #[test]
    fn newer_records_win_and_both_sides_converge() -> Result<()> {
        let (pc, phone) = (fixture()?, fixture()?);
        let (pc_block, phone_block) = (lesson_page(&pc, UID)?, lesson_page(&phone, UID)?);
        let vid = |db: &Db| video_id(db, KEY).map(|v| v.unwrap());
        // Desktop: course, completion, goal. Phone later: position and watched time.
        pc.execute("INSERT INTO courses(name) VALUES('Rust 入门')", &[])?;
        pc.execute("INSERT INTO course_lessons(course_id,video_id,block_id,title,position) VALUES(1,?1,?2,'第一课',0)", &[Int(vid(&pc)?), Int(pc_block)])?;
        pc.execute("INSERT INTO video_study(video_id,completed_day,watched_ms) VALUES(?1,'2026-12-20',60000)", &[Int(vid(&pc)?)])?;
        pc.execute("UPDATE study_settings SET daily_goal=3", &[])?;
        pc.execute("INSERT INTO video_progress(video_id,position_ms) VALUES(?1,1000)", &[Int(vid(&pc)?)])?;
        phone.execute("INSERT INTO video_progress(video_id,position_ms) VALUES(?1,5000)", &[Int(vid(&phone)?)])?;
        phone.execute("UPDATE study_stamps SET at=at+1000 WHERE key LIKE 'pos:%'", &[])?;
        // Watching on the phone alone must not undo the desktop's completion.
        phone.execute("INSERT INTO video_study(video_id,watched_ms) VALUES(?1,90000)", &[Int(vid(&phone)?)])?;

        let (a, b) = (export(&pc)?, export(&phone)?);
        validate(&b)?;
        let merged = merge(&a, &b, false);
        apply(&pc, &a, &merged)?;
        let mine = export(&phone)?;
        apply(&phone, &mine, &merge(&mine, &merged, true))?;
        assert_eq!(export(&pc)?, export(&phone)?);
        let s = export(&phone)?;
        let clip = &s.videos[KEY];
        assert_eq!(clip.position.as_ref().unwrap().value, 5000);
        assert_eq!(clip.mark.as_ref().unwrap().value.done.as_deref(), Some("2026-12-20"));
        assert_eq!(clip.watched, 90000);
        assert_eq!(s.goal.as_ref().unwrap().value, 3);
        assert_eq!(s.courses["rust 入门"].lessons, [(KEY.into(), UID.into(), "第一课".into())]);
        assert_eq!(phone.query("SELECT block_id FROM course_lessons", &[], |r| r.int(0))?, [phone_block]);

        // A later deletion on one side removes the course on the other.
        pc.execute("DELETE FROM courses", &[])?;
        pc.execute("UPDATE study_stamps SET at=at+5000 WHERE key LIKE 'course:%'", &[])?;
        let (a, b) = (export(&pc)?, export(&phone)?);
        let merged = merge(&a, &b, false);
        apply(&pc, &a, &merged)?;
        apply(&phone, &b, &merge(&b, &merged, true))?;
        assert!(phone.query("SELECT 1 FROM courses", &[], |_| ())?.is_empty());
        assert!(pc.query("SELECT 1 FROM courses", &[], |_| ())?.is_empty());
        Ok(())
    }

    #[test]
    fn rejects_malformed_records() {
        let mut s = Study::default();
        s.videos.insert("file:/etc/passwd:1".into(), Clip::default());
        assert!(validate(&s).is_err());
        let mut s = Study::default();
        s.courses.insert("x".into(), Course { name: "Y".into(), lessons: vec![], at: 0, gone: false });
        assert!(validate(&s).is_err());
    }
}
