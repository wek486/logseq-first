use super::*;

#[derive(Serialize, serde::Deserialize)]
struct CardState {
    due_day: String,
    interval: i64,
    ease: i64,
    reps: i64,
    lapses: i64,
    reviewed: Option<String>,
}

pub(super) fn valid_previous(json: &str) -> bool {
    serde_json::from_str::<CardState>(json).is_ok_and(|s|
        (0..=36500).contains(&s.interval) && (130..=1000000).contains(&s.ease)
        && (0..=10000000).contains(&s.reps) && (0..=10000000).contains(&s.lapses))
}

fn schedule(state: &mut CardState, rating: &str) -> Result<()> {
    let q = match rating {
        "again" => 1, "hard" => 3, "good" => 4, "easy" => 5,
        _ => return Err("评分无效".into()),
    };
    if q < 3 {
        state.interval = 1;
        state.reps = 0;
        state.lapses += 1;
    } else {
        state.interval = match state.reps {
            0 => 1, 1 => 6, _ => ((state.interval * state.ease + 50) / 100).min(36500),
        };
        state.reps += 1;
    }
    let penalty = 5 - q;
    state.ease = (state.ease + 10 - penalty * (8 + 2 * penalty)).max(130);
    Ok(())
}

fn has_card(content: &str) -> bool {
    LINKS.captures_iter(content).any(|capture| {
        let token = capture.get(0).unwrap();
        token.as_str().starts_with('#') && is_tag_boundary(content, token.start())
            && capture.get(1).or_else(|| capture.get(2))
                .is_some_and(|tag| tag.as_str().trim().eq_ignore_ascii_case("card"))
    })
}

pub(super) fn sync_card(db: &Db, id: i64, content: &str, day: Option<&str>) -> Result<()> {
    if has_card(content) {
        db.execute("INSERT OR IGNORE INTO cards(block_id,due_day,created_at)
                    VALUES (?1, COALESCE(?2,date('now','localtime')), CAST(strftime('%s','now') AS INTEGER)*1000)",
                   &[Int(id), day.map_or(Null, Text)])?;
    } else {
        db.execute("DELETE FROM cards WHERE block_id=?1", &[Int(id)])?;
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Queue {
    blocks: Vec<Block>,
    remaining: i64,
    reviewed: i64,
}

#[tauri::command]
pub fn review_queue(database: State<Database>, day: String, new_limit: i64, page_id: Option<i64>) -> Result<Queue> {
    let db = database.open()?;
    db.transaction(|| {
        let existing = db.query(
            "SELECT b.id,b.content FROM blocks b LEFT JOIN cards c ON b.id=c.block_id
             WHERE c.block_id IS NULL AND instr(b.content,'#')>0",
            &[], |row| (row.int(0), row.text(1).unwrap_or_default()),
        )?;
        for (id, content) in existing {
            if has_card(&content) { sync_card(&db, id, &content, Some(&day))?; }
        }
        let page = || page_id.map_or(Null, Int);
        let (reviewed, new_count) = db.query(
            "SELECT COALESCE(SUM(CASE WHEN ?2 IS NULL OR b.page_id=?2 THEN 1 ELSE 0 END),0),
                    COALESCE(SUM(r.was_new),0)
             FROM review_log r JOIN blocks b ON b.id=r.block_id JOIN active_pages p ON p.id=b.page_id WHERE r.reviewed_day=?1",
            &[Text(&day), page()], |row| (row.int(0), row.int(1)),
        )?[0];
        let quota = (new_limit.clamp(0, 100) - new_count).max(0);
        let due = db.query("SELECT COUNT(*) FROM cards c JOIN blocks b ON b.id=c.block_id JOIN active_pages p ON p.id=b.page_id
                           WHERE last_reviewed_day IS NOT NULL AND due_day<=?1 AND (?2 IS NULL OR b.page_id=?2)",
                           &[Text(&day), page()], |row| row.int(0))?[0];
        let new = db.query("SELECT COUNT(*) FROM cards c JOIN blocks b ON b.id=c.block_id JOIN active_pages p ON p.id=b.page_id
                           WHERE last_reviewed_day IS NULL AND (?1 IS NULL OR b.page_id=?1)",
                           &[page()], |row| row.int(0))?[0];
        let blocks = db.query(
            "WITH eligible AS (
                 SELECT block_id, 0 AS is_new, due_day, c.created_at FROM cards c JOIN blocks b ON b.id=c.block_id JOIN active_pages p ON p.id=b.page_id
                 WHERE last_reviewed_day IS NOT NULL AND due_day<=?1 AND (?3 IS NULL OR b.page_id=?3)
                 UNION ALL SELECT * FROM (
                     SELECT block_id, 1, due_day, c.created_at FROM cards c JOIN blocks b ON b.id=c.block_id JOIN active_pages p ON p.id=b.page_id
                     WHERE last_reviewed_day IS NULL AND (?3 IS NULL OR b.page_id=?3)
                     ORDER BY c.created_at, block_id LIMIT ?2
                 )
             )
             SELECT b.id,b.page_id,b.parent_id,b.position,b.content,b.marker,b.collapsed
             FROM eligible e JOIN blocks b ON b.id=e.block_id
             ORDER BY e.is_new, CASE WHEN e.is_new=0 THEN e.due_day END, e.created_at, b.id LIMIT 40",
            &[Text(&day), Int(quota), page()], Block::read,
        )?;
        Ok(Queue { blocks, remaining: due + new.min(quota), reviewed })
    })
}

fn write_state(db: &Db, id: i64, state: &CardState) -> Result<()> {
    db.execute("UPDATE cards SET due_day=?2,interval_days=?3,ease=?4,reps=?5,lapses=?6,last_reviewed_day=?7 WHERE block_id=?1",
               &[Int(id),Text(&state.due_day),Int(state.interval),Int(state.ease),Int(state.reps),
                 Int(state.lapses),state.reviewed.as_deref().map_or(Null, Text)])?;
    Ok(())
}

#[tauri::command]
pub fn rate_card(database: State<Database>, id: i64, day: String, now: i64, rating: String) -> Result<()> {
    let db = database.open()?;
    db.transaction(|| {
        let mut state = db.query(
            "SELECT due_day, interval_days, ease, reps, lapses, last_reviewed_day FROM cards WHERE block_id=?1",
            &[Int(id)], |r| CardState {
                due_day:r.text(0).unwrap_or_default(), interval:r.int(1), ease:r.int(2),
                reps:r.int(3), lapses:r.int(4), reviewed:r.text(5),
            },
        )?.pop().ok_or("卡片已移除")?;
        let was_new = state.reviewed.is_none();
        let previous = serde_json::to_string(&state).map_err(|e| e.to_string())?;
        schedule(&mut state, &rating)?;
        state.due_day = db.query("SELECT date(?1, '+' || ?2 || ' days')",
            &[Text(&day), Int(state.interval)], |r| r.text(0))?[0].clone().ok_or("复习日期无效")?;
        state.reviewed = Some(day);
        db.execute("INSERT INTO review_log(block_id,reviewed_at,reviewed_day,rating,was_new,prev_state)
                    VALUES (?1,?2,?3,?4,?5,?6)",
                   &[Int(id),Int(now),Text(state.reviewed.as_deref().unwrap()),Text(&rating),Int(i64::from(was_new)),Text(&previous)])?;
        write_state(&db, id, &state)
    })
}

#[tauri::command]
pub fn undo_card_review(database: State<Database>, day: String, page_id: Option<i64>) -> Result<Option<Block>> {
    let db = database.open()?;
    db.transaction(|| {
        let last = db.query("SELECT r.id,r.block_id,r.prev_state FROM review_log r JOIN cards c ON c.block_id=r.block_id
                             JOIN blocks b ON b.id=r.block_id JOIN active_pages p ON p.id=b.page_id
                             WHERE r.reviewed_day=?1 AND (?2 IS NULL OR b.page_id=?2) ORDER BY r.id DESC LIMIT 1",
                            &[Text(&day), page_id.map_or(Null, Int)], |r| (r.int(0), r.int(1), r.text(2).unwrap_or_default()))?.pop();
        let Some((log, id, json)) = last else { return Ok(None) };
        let state = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        write_state(&db, id, &state)?;
        db.execute("DELETE FROM review_log WHERE id=?1", &[Int(log)])?;
        Ok(Some(get_block(&db, id)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grading_intervals_and_ease() -> Result<()> {
        let mut state = CardState { due_day: String::new(), interval: 0, ease:250, reps:0, lapses:0, reviewed:None };
        for interval in [1,6,15,38] {
            schedule(&mut state, "good")?;
            assert_eq!(state.interval, interval);
        }
        for _ in 0..20 { schedule(&mut state, "again")?; }
        assert_eq!((state.reps,state.interval,state.lapses,state.ease), (0,1,20,130));
        schedule(&mut state, "easy")?;
        assert_eq!(state.ease,140);
        schedule(&mut state, "hard")?;
        assert_eq!(state.ease,130);
        assert!(has_card("问题 #card"));
        assert!(!has_card("[[card]] 或 #cards"));
        Ok(())
    }
}
