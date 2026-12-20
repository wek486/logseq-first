use super::*;
use serde::Deserialize;

#[derive(Deserialize, Serialize, Debug, PartialEq)]
pub struct Cue {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
pub struct Track {
    file: String,
    cues: Vec<Cue>,
}

fn save(db: &Db, id: i64, track: Track) -> Result<()> {
    if track.file.is_empty()
        || track.file.len() > 1024
        || track.cues.is_empty()
        || track.cues.len() > 50000
        || track
            .cues
            .iter()
            .any(|c| c.end <= c.start || c.end > 3_600_000_000 || c.text.trim().is_empty())
        || track.cues.windows(2).any(|w| w[0].start > w[1].start)
    {
        return Err("字幕内容或时间格式无效".into());
    }
    let json = serde_json::to_string(&track.cues).map_err(|e| e.to_string())?;
    if json.len() > 16_000_000 {
        return Err("字幕内容过大".into());
    }
    db.execute(
        "INSERT INTO video_subtitles(video_id,file_name,cues) VALUES(?1,?2,?3)
        ON CONFLICT(video_id) DO UPDATE SET file_name=excluded.file_name,cues=excluded.cues",
        &[Int(id), Text(&track.file), Text(&json)],
    )
}

fn read(db: &Db, id: i64) -> Result<Option<Track>> {
    db.query(
        "SELECT file_name,cues FROM video_subtitles WHERE video_id=?1",
        &[Int(id)],
        |r| (r.text(0).unwrap_or_default(), r.text(1).unwrap_or_default()),
    )?
    .pop()
    .map(|(file, json)| {
        Ok(Track {
            file,
            cues: serde_json::from_str(&json).map_err(|e| e.to_string())?,
        })
    })
    .transpose()
}

#[tauri::command]
pub fn save_subtitles(
    database: State<Database>,
    graph_id: i64,
    video_id: i64,
    track: Track,
) -> Result<()> {
    save(
        &Db::open(&backup::checked_path(&database, graph_id)?)?,
        video_id,
        track,
    )
}
#[tauri::command]
pub fn read_subtitles(
    database: State<Database>,
    graph_id: i64,
    video_id: i64,
) -> Result<Option<Track>> {
    read(
        &Db::open(&backup::checked_path(&database, graph_id)?)?,
        video_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_isolated_by_part_and_bad_import_keeps_previous() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        db.batch("INSERT INTO video_resources(platform,external_id,part) VALUES('bilibili','BV1234567890',1),('bilibili','BV1234567890',2)")?;
        let track = |end| Track {
            file: "demo.vtt".into(),
            cues: vec![Cue {
                start: 123,
                end,
                text: "你好".into(),
            }],
        };
        save(&db, 1, track(456))?;
        assert!(save(&db, 1, track(100)).is_err());
        assert_eq!(read(&db, 1)?, Some(track(456)));
        assert_eq!(read(&db, 2)?, None);
        Ok(())
    }
}
