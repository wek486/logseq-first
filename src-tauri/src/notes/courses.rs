use super::*;

#[derive(Serialize)]
pub struct Library {
    courses: Vec<Course>,
    videos: Vec<Video>,
    goal: i64,
}
#[derive(Serialize)]
struct Course {
    id: i64,
    name: String,
    lessons: Vec<Lesson>,
}
#[derive(Serialize)]
struct Lesson {
    video_id: i64,
    block_id: i64,
    title: String,
}
#[derive(Serialize)]
struct Video {
    id: i64,
    block_id: i64,
    page_id: i64,
    page: String,
    platform: String,
    external_id: String,
    part: i64,
    title: Option<String>,
    duration: i64,
    progress: i64,
    last: Option<String>,
    later: bool,
    done: Option<String>,
    notes: i64,
    cards: i64,
    watched: i64,
}

// Course membership points to the source block as well as the resource. Rebuilding
// the video index or restoring a deleted block must not erase course membership.
fn library(db: &Db) -> Result<Library> {
    let mut courses = db.query("SELECT id,name FROM courses ORDER BY id DESC", &[], |r| {
        Course {
            id: r.int(0),
            name: r.text(1).unwrap_or_default(),
            lessons: vec![],
        }
    })?;
    let rows = db.query(
        "SELECT course_id,video_id,block_id,title FROM course_lessons ORDER BY position",
        &[],
        |r| {
            (
                r.int(0),
                Lesson {
                    video_id: r.int(1),
                    block_id: r.int(2),
                    title: r.text(3).unwrap_or_default(),
                },
            )
        },
    )?;
    for (id, item) in rows {
        if let Some(c) = courses.iter_mut().find(|c| c.id == id) {
            c.lessons.push(item)
        }
    }
    let videos=db.query(
      "WITH RECURSIVE roots(id,page_id) AS (
         SELECT DISTINCT b.id,b.page_id FROM block_videos v JOIN blocks b ON b.id=v.block_id
         JOIN active_pages p ON p.id=b.page_id
       ), tree(root,id,page_id) AS (
         SELECT id,id,page_id FROM roots
         UNION ALL
         SELECT t.root,b.id,t.page_id FROM tree t JOIN blocks b ON b.page_id=t.page_id AND b.parent_id=t.id
          WHERE NOT EXISTS(SELECT 1 FROM block_videos v WHERE v.block_id=b.id)
       ), totals AS (
         SELECT t.root,count(a.block_id) AS notes,count(c.block_id) AS cards FROM tree t
         LEFT JOIN video_anchors a ON a.block_id=t.id LEFT JOIN cards c ON c.block_id=t.id WHERE t.root<>t.id GROUP BY t.root
       )
       SELECT DISTINCT r.id,b.id,b.page_id,p.title,r.platform,r.external_id,r.part,r.title,r.duration_ms,
           g.position_ms,g.updated_at,s.later,s.completed_day,t.notes,t.cards,s.watched_ms
       FROM roots base LEFT JOIN totals t ON t.root=base.id JOIN blocks b ON b.id=base.id JOIN pages p ON p.id=b.page_id
       JOIN block_videos v ON v.block_id=b.id JOIN video_resources r ON r.id=v.video_id
       LEFT JOIN video_progress g ON g.video_id=r.id LEFT JOIN video_study s ON s.video_id=r.id
       ORDER BY g.updated_at DESC,r.id DESC,b.id DESC", &[],|r|Video{
          id:r.int(0),block_id:r.int(1),page_id:r.int(2),page:r.text(3).unwrap_or_default(),
          platform:r.text(4).unwrap_or_default(),external_id:r.text(5).unwrap_or_default(),part:r.int(6),
          title:r.text(7),duration:r.int(8),progress:r.int(9),last:r.text(10),later:r.int(11)!=0,done:r.text(12),
          notes:r.int(13),cards:r.int(14),watched:r.int(15)
       })?;
    let goal = db.query(
        "SELECT daily_goal FROM study_settings WHERE id=1",
        &[],
        |r| r.int(0),
    )?[0];
    Ok(Library {
        courses,
        videos,
        goal,
    })
}

#[tauri::command]
pub fn study_library(database: State<Database>) -> Result<Library> {
    library(&database.open()?)
}

#[derive(serde::Deserialize)]
pub struct Input {
    title: String,
    block_id: Option<i64>,
    video_id: Option<i64>,
    path: Option<String>,
}

fn store(db: &Db, id: Option<i64>, name: &str, items: Vec<Input>) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || items.is_empty() || items.len() > 1000 {
        return Err("请输入课程名称，单门课程最多 1000 课".into());
    }
    db.transaction(||{
        let mut previous = BTreeSet::new();
        let id=if let Some(id)=id {
            if db.query("SELECT 1 FROM courses WHERE id=?1",&[Int(id)],|_|())?.is_empty(){return Err("课程已不存在".into())}
            previous.extend(db.query("SELECT block_id,video_id FROM course_lessons WHERE course_id=?1",&[Int(id)],|r|(r.int(0),r.int(1)))?);
            db.execute("UPDATE courses SET name=?2 WHERE id=?1",&[Int(id),Text(name)])?;
            db.execute("DELETE FROM course_lessons WHERE course_id=?1",&[Int(id)])?;
            id
        }else{
            db.execute("INSERT INTO courses(name) VALUES(?1)",&[Text(name)])?;
            db.inserted_id()
        };
        let mut seen=BTreeSet::new();
        for (index,item) in items.into_iter().enumerate(){
            let title=item.title.trim();
            if title.is_empty() || title.chars().count()>300{return Err("请填写 1–300 字的课时名称".into())}
            let (block,video)=match (item.block_id,item.video_id,item.path){
                (Some(block),Some(video),None)=>{
                    // An unavailable lesson may remain in its original course until the page is restored.
                    if !previous.contains(&(block,video)) && db.query("SELECT 1 FROM block_videos v JOIN blocks b ON b.id=v.block_id
                        JOIN active_pages p ON p.id=b.page_id WHERE v.block_id=?1 AND v.video_id=?2",&[Int(block),Int(video)],|_|())?.is_empty(){
                        return Err("视频已移除，请刷新后重新选择".into())
                    }
                    (block,video)
                }
                (None,None,Some(path))=>{
                    let markup=format!("{{{{video {path}}}}}{{width=560 align=center}}");
                    if path.contains(['{','}']) || video::parse_videos(&markup).len()!=1{return Err("视频地址无效".into())}
                    if path.starts_with("assets/") && db.query("SELECT 1 FROM assets WHERE rel_path=?1",&[Text(&path)],|_|())?.is_empty(){return Err("本地视频尚未导入".into())}
                    let page_title=format!("{name} · {title}");
                    let page=find_or_create_page(db,&page_title)?;
                    if db.query("SELECT 1 FROM active_pages WHERE id=?1",&[Int(page.id)],|_|())?.is_empty(){return Err(format!("请先从回收站恢复「{page_title}」"))}
                    let block=insert_block(db,page.id,None,None)?;
                    save_block(db,block.id,&markup,false,None)?;
                    let video=db.query("SELECT video_id FROM block_videos WHERE block_id=?1",&[Int(block.id)],|r|r.int(0))?.pop().ok_or("未识别视频")?;
                    (block.id,video)
                }
                _=>return Err("课时数据不完整".into())
            };
            if !seen.insert(video){return Err(format!("课程中有重复视频「{title}」，请移除重复课时"))}
            db.execute("INSERT INTO course_lessons(course_id,video_id,block_id,title,position) VALUES(?1,?2,?3,?4,?5)",
                &[Int(id),Int(video),Int(block),Text(title),Int(index as i64)])?;
        }
        Ok(id)
    })
}

#[tauri::command]
pub async fn save_course(
    app: tauri::AppHandle,
    graph_id: i64,
    id: Option<i64>,
    name: String,
    items: Vec<Input>,
) -> Result<i64> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let database = app.state::<Database>();
        if database.current_id()? != graph_id {
            return Err("当前图谱已切换".into());
        }
        store(&database.edit()?, id, &name, items)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn remove_course(database: State<Database>, id: i64) -> Result<()> {
    database
        .open()?
        .execute("DELETE FROM courses WHERE id=?1", &[Int(id)])
}

fn study(db: &Db, video_id: Option<i64>, action: &str, day: &str, goal: Option<i64>) -> Result<()> {
    if let Some(n) = goal.filter(|n| (1..=100).contains(n)) {
        return db.execute("UPDATE study_settings SET daily_goal=?1", &[Int(n)]);
    }
    let id = video_id.ok_or("缺少视频")?;
    match action {
        "later"=>db.execute("INSERT INTO video_study(video_id,later) VALUES(?1,1)
            ON CONFLICT(video_id) DO UPDATE SET later=1-later",&[Int(id)]),
        "complete"=>db.execute("INSERT INTO video_study(video_id,completed_day) VALUES(?1,?2)
            ON CONFLICT(video_id) DO UPDATE SET completed_day=coalesce(completed_day,excluded.completed_day),later=0",&[Int(id),Text(day)]),
        "undo"=>db.execute("UPDATE video_study SET completed_day=NULL WHERE video_id=?1",&[Int(id)]),
        _=>Err("无效的学习设置".into())
    }
}
#[tauri::command]
pub fn set_study(
    database: State<Database>,
    video_id: Option<i64>,
    action: String,
    day: String,
    goal: Option<i64>,
) -> Result<()> {
    study(&database.open()?, video_id, &action, &day, goal)
}

#[derive(Serialize)]
pub struct Line {
    root: i64,
    id: i64,
    content: String,
    start: Option<i64>,
    card: bool,
}
fn lines(db: &Db, block: Option<i64>, course: Option<i64>) -> Result<Vec<Line>> {
    db.query("WITH RECURSIVE tree(root,id,page_id) AS (
        SELECT DISTINCT b.id,b.id,b.page_id FROM blocks b JOIN active_pages p ON p.id=b.page_id
        JOIN block_videos v ON v.block_id=b.id
        WHERE b.id=?1 OR EXISTS(SELECT 1 FROM course_lessons l WHERE l.course_id=?2 AND l.video_id=v.video_id AND l.block_id=b.id)
        UNION ALL SELECT t.root,b.id,b.page_id FROM blocks b JOIN tree t ON b.page_id=t.page_id AND b.parent_id=t.id
        WHERE NOT EXISTS(SELECT 1 FROM block_videos v WHERE v.block_id=b.id)
    ) SELECT b.id,b.content,a.start_ms,c.block_id,t.root FROM tree t JOIN blocks b ON b.id=t.id
      LEFT JOIN video_anchors a ON a.block_id=b.id LEFT JOIN cards c ON c.block_id=b.id
      WHERE b.id<>t.root AND (a.block_id IS NOT NULL OR c.block_id IS NOT NULL)
      ORDER BY a.start_ms IS NULL,a.start_ms,b.id",&[block.map_or(Null,Int),course.map_or(Null,Int)],|r|Line{root:r.int(4),id:r.int(0),content:r.text(1).unwrap_or_default(),start:r.optional_int(2),card:r.optional_int(3).is_some()})
}
#[tauri::command]
pub fn lesson_notes(
    database: State<Database>,
    block_id: Option<i64>,
    course_id: Option<i64>,
) -> Result<Vec<Line>> {
    lines(&database.open()?, block_id, course_id)
}

fn add_note(db: &Db, block: i64, content: &str, answer: Option<&str>, day: &str) -> Result<()> {
    db.transaction(|| write_note(db, block, content, answer, day))
}

fn write_note(db: &Db, block: i64, content: &str, answer: Option<&str>, day: &str) -> Result<()> {
    let start = video::parse_anchor(content).ok_or("时间点无效")?.0;
    let page = db
        .query(
            "SELECT b.page_id FROM blocks b JOIN active_pages p ON p.id=b.page_id
          JOIN block_videos v ON v.block_id=b.id WHERE b.id=?1",
            &[Int(block)],
            |r| r.int(0),
        )?
        .pop()
        .ok_or("视频块不存在")?;
    let position = db.query(
        "SELECT min(b.position) FROM blocks b JOIN video_anchors a ON b.id=a.block_id
           WHERE b.parent_id=?1 AND b.page_id=?2 AND a.start_ms>?3",
        &[Int(block), Int(page), Int(start)],
        |r| r.optional_int(0),
    )?[0];
    let note = insert_block(db, page, None, Some(block))?;
    if let Some(pos) = position {
        db.execute("UPDATE blocks SET position=position+1 WHERE parent_id=?1 AND page_id=?2 AND position>=?3 AND id<>?4",
                &[Int(block),Int(page),Int(pos),Int(note.id)])?;
        db.execute(
            "UPDATE blocks SET position=?2 WHERE id=?1",
            &[Int(note.id), Int(pos)],
        )?;
    }
    if let Some(answer) = answer {
        save_block(
            db,
            note.id,
            &format!("{} #card", content.trim()),
            false,
            Some(day),
        )?;
        let child = insert_block(db, page, None, Some(note.id))?;
        save_block(db, child.id, answer, false, Some(day))?;
    } else {
        save_block(db, note.id, content, false, Some(day))?;
    }
    Ok(())
}

#[derive(serde::Deserialize)]
pub struct StudyItem {
    content: String,
    answer: Option<String>,
}

fn insert_items(db: &Db, block: i64, video: i64, items: Vec<StudyItem>, day: &str) -> Result<()> {
    if items.is_empty() || items.len() > 500 {
        return Err("一次可写入 1–500 条笔记或闪卡".into());
    }
    db.transaction(|| {
        if db
            .query(
                "SELECT 1 FROM block_videos WHERE block_id=?1 AND video_id=?2",
                &[Int(block), Int(video)],
                |_| (),
            )?
            .is_empty()
        {
            return Err("视频已更换，请重新打开课时".into());
        }
        for item in items {
            if item.content.len() > 16000
                || item
                    .answer
                    .as_ref()
                    .is_some_and(|s| s.trim().is_empty() || s.len() > 16000)
            {
                return Err("请检查笔记长度和闪卡答案".into());
            }
            write_note(db, block, &item.content, item.answer.as_deref(), day)?;
        }
        Ok(())
    })
}
#[tauri::command]
pub fn insert_study_items(
    database: State<Database>,
    graph_id: i64,
    block_id: i64,
    video_id: i64,
    items: Vec<StudyItem>,
    day: String,
) -> Result<()> {
    if database.current_id()? != graph_id {
        return Err("图谱已切换".into());
    }
    insert_items(&database.edit()?, block_id, video_id, items, &day)
}
#[tauri::command]
pub fn add_lesson_note(
    database: State<Database>,
    block_id: i64,
    content: String,
    answer: Option<String>,
    day: String,
) -> Result<()> {
    add_note(
        &database.edit()?,
        block_id,
        &content,
        answer.as_deref(),
        &day,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Result<Db> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        Ok(db)
    }
    fn part(n: usize) -> Input {
        Input {
            title: format!("P{n}"),
            block_id: None,
            video_id: None,
            path: Some(format!("bilibili:BV1234567890?p={n}")),
        }
    }
    #[test]
    fn disk_reopen_preserves_course_history_and_resume() -> Result<()> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("logseq-course-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&root).map_err(|e| e.to_string())?;
        let result = (|| {
            let database = Database::new(root.clone())?;
            store(&database.edit()?, None, "course", vec![part(1), part(2)])?;
            let source = &library(&database.open()?)?.courses[0].lessons[0];
            add_note(
                &database.edit()?,
                source.block_id,
                "[01:01] test",
                None,
                "2026-12-19",
            )?;
            video::record_sample(
                &database.open()?,
                source.video_id,
                66000,
                Some(100000),
                Some(5000),
            )?;
            video::record_sample(&database.open()?, source.video_id, 68000, None, Some(2000))?;
            let reopened = Database::new(root.clone())?;
            let db = reopened.open()?;
            let videos = library(&db)?.videos;
            assert_eq!(
                (
                    videos[0].notes,
                    videos[0].progress,
                    videos[0].duration,
                    videos[0].watched
                ),
                (1, 68000, 100000, 7000)
            );
            assert_eq!(videos[1].progress, 0);
            assert_eq!(
                db.query("SELECT count(*) FROM page_versions", &[], |r| r.int(0))?,
                [3]
            );
            Ok(())
        })();
        std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
        result
    }
    #[test]
    fn generated_notes_commit_together_and_bind_to_the_right_video() -> Result<()> {
        let db = fixture()?;
        store(&db, None, "demo", vec![part(1), part(2)])?;
        let video = &library(&db)?.videos[0];
        let point = || StudyItem {
            content: "[00:02] summary".into(),
            answer: None,
        };
        let card = || StudyItem {
            content: "[00:05] question".into(),
            answer: Some("answer".into()),
        };
        let insert = |id, items| insert_items(&db, video.block_id, id, items, "2026-12-19");
        assert!(insert(video.id + 1, vec![point()]).is_err());
        assert!(
            insert(
                video.id,
                vec![
                    point(),
                    StudyItem {
                        content: "bad".into(),
                        answer: None
                    }
                ]
            )
            .is_err()
        );
        assert!(lines(&db, Some(video.block_id), None)?.is_empty());
        insert(video.id, vec![card(), point()])?;
        let result = lines(&db, Some(video.block_id), None)?;
        assert_eq!(result[0].start, Some(2000));
        assert!(result[1].card);
        assert_eq!(
            db.query(
                "SELECT content FROM blocks WHERE parent_id=?1",
                &[Int(result[1].id)],
                |r| r.text(0).unwrap()
            )?,
            ["answer"]
        );
        Ok(())
    }
    #[test]
    fn parts_progress_and_study_state() -> Result<()> {
        let db = fixture()?;
        let id = store(&db, None, "course", vec![part(1), part(2)])?;
        let result = library(&db)?;
        let first = &result.courses[0].lessons[0];
        let second = &result.courses[0].lessons[1];
        assert_ne!(first.video_id, second.video_id);
        assert_eq!(result.videos.len(), 2);
        study(&db, Some(first.video_id), "later", "", None)?;
        study(&db, None, "goal", "", Some(3))?;
        db.execute(
            "INSERT INTO video_progress(video_id,position_ms) VALUES(?1,32000)",
            &[Int(first.video_id)],
        )?;
        let updated = library(&db)?;
        assert!(updated.videos[0].later);
        assert_eq!(updated.videos[0].progress, 32000);
        assert_eq!(updated.goal, 3);
        study(&db, Some(first.video_id), "complete", "2026-12-19", None)?;
        let from = |l: &Lesson| Input {
            block_id: Some(l.block_id),
            video_id: Some(l.video_id),
            title: l.title.clone(),
            path: None,
        };
        store(&db, Some(id), "edited", vec![from(second), from(first)])?;
        let result = library(&db)?;
        assert_eq!(result.courses[0].lessons[0].video_id, second.video_id);
        assert_eq!(result.videos[0].done.as_deref(), Some("2026-12-19"));
        assert!(!result.videos[0].later);
        assert_eq!(result.videos[1].progress, 0);
        db.execute("DELETE FROM courses WHERE id=?1", &[Int(id)])?;
        assert_eq!(library(&db)?.videos.len(), 2);
        Ok(())
    }
    #[test]
    fn duplicate_or_invalid_batch_rolls_back() -> Result<()> {
        let db = fixture()?;
        assert!(store(&db, None, "course", vec![part(2), part(2)]).is_err());
        assert!(store(&db, None, "course", vec![part(1), part(10000)]).is_err());
        assert!(library(&db)?.courses.is_empty());
        assert!(
            db.query("SELECT id FROM pages", &[], |r| r.int(0))?
                .is_empty()
        );
        Ok(())
    }
    #[test]
    fn timeline_cards_and_trash() -> Result<()> {
        let db = fixture()?;
        store(&db, None, "course", vec![part(1)])?;
        let v = &library(&db)?.videos[0];
        add_note(
            &db,
            v.block_id,
            "[02:00] question",
            Some("answer"),
            "2026-12-19",
        )?;
        add_note(&db, v.block_id, "[00:25] example", None, "2026-12-19")?;
        let notes = lines(&db, Some(v.block_id), None)?;
        assert_eq!(lines(&db, None, Some(1))?.len(), 2);
        assert_eq!(notes[0].start, Some(25000));
        assert!(notes[1].card);
        assert_eq!(page_blocks(&db, v.page_id)?[1].id, notes[0].id);
        let count = &library(&db)?.videos[0];
        assert_eq!((count.notes, count.cards), (2, 1));
        db.execute(
            "INSERT INTO trashed_pages(page_id) VALUES(?1)",
            &[Int(v.page_id)],
        )?;
        assert!(library(&db)?.videos.is_empty());
        db.batch("DELETE FROM trashed_pages")?;
        assert_eq!(library(&db)?.videos[0].notes, 2);
        Ok(())
    }
}
