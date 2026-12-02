use super::*;

#[derive(Serialize, serde::Deserialize)]
pub struct Timing {
    deadline_at: Option<i64>,
    progress: Option<i64>,
    reminder_minutes: Option<i64>,
}

impl Timing {
    pub(super) fn read(row: &Row<'_>, offset: i32) -> Self {
        Self {
            deadline_at: row.optional_int(offset),
            progress: row.optional_int(offset + 1),
            reminder_minutes: row.optional_int(offset + 2),
        }
    }
}

#[tauri::command]
pub fn set_task_timing(database: State<Database>, id: i64, timing: Timing, deadline_day: Option<String>) -> Result<Block> {
    let db = database.open()?;
    db.transaction(|| save_timing(&db, id, timing, deadline_day.as_deref()))
}

fn save_timing(db: &Db, id: i64, timing: Timing, deadline_day: Option<&str>) -> Result<Block> {
    let block = get_block(db, id)?;
    if block.marker.is_none() {
        return Err("这个块已经不是任务".into());
    }
    if timing.progress.is_some_and(|value| !(0..=100).contains(&value)) {
        return Err("任务进度必须是 0 到 100 的整数".into());
    }
    if timing.reminder_minutes.is_some_and(|value| !(1..=525600).contains(&value)) {
        return Err("提前提醒须为 1 到 525600 分钟".into());
    }
    if timing.deadline_at.is_some() != deadline_day.is_some()
        || (timing.deadline_at.is_none() && timing.reminder_minutes.is_some())
    {
        return Err("请先设置截止日期和时间".into());
    }
    db.execute(
        "INSERT INTO task_timing(block_id,deadline_at,progress,reminder_minutes) VALUES(?1,?2,?3,?4)
         ON CONFLICT(block_id) DO UPDATE SET
           reminder_ack=CASE WHEN deadline_at IS NOT excluded.deadline_at
                                  OR reminder_minutes IS NOT excluded.reminder_minutes THEN 0 ELSE reminder_ack END,
           failure_ack=CASE WHEN deadline_at IS NOT excluded.deadline_at THEN 0 ELSE failure_ack END,
           deadline_at=excluded.deadline_at, progress=excluded.progress, reminder_minutes=excluded.reminder_minutes",
        &[Int(id), timing.deadline_at.map_or(Null, Int), timing.progress.map_or(Null, Int),
          timing.reminder_minutes.map_or(Null, Int)],
    )?;
    db.execute(
        "INSERT INTO task_meta(block_id,deadline_day) VALUES (?1,?2)
         ON CONFLICT(block_id) DO UPDATE SET deadline_day=excluded.deadline_day",
        &[Int(id), deadline_day.map_or(Null, Text)],
    )?;
    if timing.progress == Some(100) && block.marker.as_deref() != Some("DONE") {
        let content = format!("DONE {}", task_body(&block.content));
        return save_block(db, id, &content, block.collapsed, None);
    }
    Ok(block)
}

#[derive(Serialize, serde::Deserialize)]
pub struct TaskAlert {
    id: i64,
    page_id: i64,
    content: String,
    deadline_at: i64,
    reminder_minutes: Option<i64>,
    failed: bool,
}

#[tauri::command]
pub fn next_task_alert(database: State<Database>, now: i64) -> Result<Option<TaskAlert>> {
    pending_alert(&database.open()?, now)
}

fn pending_alert(db: &Db, now: i64) -> Result<Option<TaskAlert>> {
    Ok(db.query(
        "SELECT b.id,b.page_id,b.content,t.deadline_at,t.reminder_minutes,t.deadline_at <= ?1
         FROM task_timing t JOIN blocks b ON b.id=t.block_id JOIN active_pages p ON p.id=b.page_id
         WHERE b.marker IN ('TODO','DOING') AND t.deadline_at IS NOT NULL AND
               ((t.deadline_at <= ?1 AND t.failure_ack=0) OR
                (t.deadline_at > ?1 AND t.reminder_ack=0
                 AND t.deadline_at - t.reminder_minutes * 60000 <= ?1))
         ORDER BY (t.deadline_at <= ?1) DESC,t.deadline_at,b.id LIMIT 1",
        &[Int(now)], |row| TaskAlert {
            id: row.int(0), page_id: row.int(1), content: row.text(2).unwrap_or_default(),
            deadline_at: row.int(3), reminder_minutes: row.optional_int(4), failed: row.int(5) != 0,
        },
    )?.pop())
}

#[tauri::command]
pub fn ack_task_alert(database: State<Database>, alert: TaskAlert) -> Result<()> {
    acknowledge(&database.open()?, &alert)
}

fn acknowledge(db: &Db, alert: &TaskAlert) -> Result<()> {
    db.execute(
        "UPDATE task_timing SET
           failure_ack=CASE WHEN ?4=1 THEN 1 ELSE failure_ack END,
           reminder_ack=CASE WHEN ?4=0 AND reminder_minutes IS ?3 THEN 1 ELSE reminder_ack END
         WHERE block_id=?1 AND deadline_at=?2",
        &[Int(alert.id), Int(alert.deadline_at), alert.reminder_minutes.map_or(Null, Int), Int(i64::from(alert.failed))],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_and_failure_are_independent_and_reset_when_rescheduled() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        let page = find_or_create_page(&db, "Tasks")?;
        let id = insert_block(&db, page.id, None, None)?.id;
        save_block(&db, id, "TODO Test reminder", false, None)?;
        let save = |deadline_at, progress| db.transaction(|| save_timing(
            &db, id, Timing { deadline_at: Some(deadline_at), progress, reminder_minutes: Some(1) }, Some("2026-11-30"),
        ));
        save(120_000, Some(40))?;
        assert!(pending_alert(&db, 59_999)?.is_none());
        let reminder = pending_alert(&db, 60_000)?.unwrap();
        assert!(!reminder.failed);
        acknowledge(&db, &reminder)?;
        assert!(pending_alert(&db, 90_000)?.is_none());
        let failure = pending_alert(&db, 120_000)?.unwrap();
        assert!(failure.failed);
        acknowledge(&db, &failure)?;
        assert!(pending_alert(&db, 120_001)?.is_none());
        save(180_000, Some(75))?;
        assert!(!pending_alert(&db, 120_000)?.unwrap().failed);
        assert_eq!(save(180_000, Some(100))?.marker.as_deref(), Some("DONE"));
        assert!(pending_alert(&db, 180_000)?.is_none());
        Ok(())
    }
}
