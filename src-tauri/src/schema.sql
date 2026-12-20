PRAGMA foreign_keys = ON;

-- A restored graph receives a new identity and establishes a new common base.
CREATE TABLE IF NOT EXISTS sync_meta (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    uid TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_base (
    peer TEXT NOT NULL,
    title_lower TEXT NOT NULL,
    digest TEXT NOT NULL,
    PRIMARY KEY(peer, title_lower)
);
CREATE TABLE IF NOT EXISTS sync_keys (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    uid TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    title_lower TEXT NOT NULL UNIQUE,
    is_journal INTEGER NOT NULL DEFAULT 0 CHECK (is_journal IN (0, 1)),
    journal_day TEXT UNIQUE,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK ((is_journal = 1 AND journal_day IS NOT NULL)
        OR (is_journal = 0 AND journal_day IS NULL))
);

CREATE TABLE IF NOT EXISTS blocks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    parent_id INTEGER REFERENCES blocks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    content TEXT NOT NULL DEFAULT '',
    marker TEXT CHECK (marker IN ('TODO', 'DOING', 'DONE')),
    collapsed INTEGER NOT NULL DEFAULT 0 CHECK (collapsed IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS links (
    source_block_id INTEGER NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    target_page_id INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    PRIMARY KEY (source_block_id, target_page_id)
);

CREATE INDEX IF NOT EXISTS idx_blocks_tree ON blocks(page_id, parent_id, position);
CREATE INDEX IF NOT EXISTS idx_links_target ON links(target_page_id);
CREATE INDEX IF NOT EXISTS idx_pages_journal ON pages(journal_day) WHERE is_journal = 1;

CREATE TABLE IF NOT EXISTS page_decor (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS block_decor (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    data TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS trashed_pages (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    trashed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE VIEW IF NOT EXISTS active_pages AS
    SELECT p.* FROM pages p WHERE NOT EXISTS (SELECT 1 FROM trashed_pages t WHERE t.page_id = p.id);
CREATE TABLE IF NOT EXISTS favorite_pages (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS task_meta (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    completed_at INTEGER,
    scheduled_day TEXT,
    deadline_day TEXT
);

CREATE TABLE IF NOT EXISTS task_timing (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    deadline_at INTEGER,
    progress INTEGER CHECK (progress BETWEEN 0 AND 100),
    reminder_minutes INTEGER CHECK (reminder_minutes BETWEEN 1 AND 525600),
    reminder_ack INTEGER NOT NULL DEFAULT 0,
    failure_ack INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_task_timing_deadline ON task_timing(deadline_at) WHERE deadline_at IS NOT NULL;

CREATE TRIGGER IF NOT EXISTS task_progress_on_reopen AFTER UPDATE OF marker ON blocks
WHEN OLD.marker = 'DONE' AND NEW.marker IS NOT 'DONE'
BEGIN
    UPDATE task_timing SET progress = NULL WHERE block_id = NEW.id AND progress = 100;
END;

CREATE TRIGGER IF NOT EXISTS blocks_task_completion AFTER UPDATE OF marker ON blocks
WHEN OLD.marker IS NOT NEW.marker
BEGIN
    INSERT INTO task_meta(block_id, completed_at)
    VALUES (NEW.id, CASE WHEN NEW.marker = 'DONE' THEN CAST(strftime('%s','now') AS INTEGER) * 1000 END)
    ON CONFLICT(block_id) DO UPDATE SET completed_at = excluded.completed_at;
END;

CREATE TABLE IF NOT EXISTS cards (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    due_day TEXT NOT NULL,
    interval_days INTEGER NOT NULL DEFAULT 0,
    ease INTEGER NOT NULL DEFAULT 250,
    reps INTEGER NOT NULL DEFAULT 0,
    lapses INTEGER NOT NULL DEFAULT 0,
    last_reviewed_day TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cards_due ON cards(due_day);

CREATE TABLE IF NOT EXISTS review_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    block_id INTEGER NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    reviewed_at INTEGER NOT NULL,
    reviewed_day TEXT NOT NULL,
    rating TEXT NOT NULL CHECK (rating IN ('again','hard','good','easy')),
    was_new INTEGER NOT NULL,
    prev_state TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_review_log_day ON review_log(reviewed_day);

CREATE TRIGGER IF NOT EXISTS blocks_update_page_after_insert AFTER INSERT ON blocks
BEGIN
    UPDATE pages SET updated_at = CURRENT_TIMESTAMP WHERE id = NEW.page_id;
END;

CREATE TRIGGER IF NOT EXISTS blocks_update_page_after_update AFTER UPDATE ON blocks
BEGIN
    UPDATE pages SET updated_at = CURRENT_TIMESTAMP WHERE id IN (OLD.page_id, NEW.page_id);
END;

CREATE TRIGGER IF NOT EXISTS blocks_update_page_after_delete AFTER DELETE ON blocks
BEGIN
    UPDATE pages SET updated_at = CURRENT_TIMESTAMP WHERE id = OLD.page_id;
END;

CREATE TABLE IF NOT EXISTS recent_pages (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    last_opened_at INTEGER NOT NULL,
    open_count INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS idx_recent_last_opened ON recent_pages(last_opened_at DESC);

CREATE TABLE IF NOT EXISTS comment_threads (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS comment_thread_blocks (
    thread_id INTEGER NOT NULL REFERENCES comment_threads(id) ON DELETE CASCADE,
    block_id INTEGER NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    PRIMARY KEY (thread_id, block_id)
);

CREATE TABLE IF NOT EXISTS comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES comment_threads(id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (length(trim(body)) > 0),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_comment_threads_page ON comment_threads(page_id);
CREATE INDEX IF NOT EXISTS idx_comment_thread_blocks_block ON comment_thread_blocks(block_id);
CREATE INDEX IF NOT EXISTS idx_comments_thread ON comments(thread_id, id);

CREATE TABLE IF NOT EXISTS assets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    rel_path TEXT NOT NULL UNIQUE,
    mime TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- 视频知识时间轴。资源和锚点都从 Block 文本派生（和 links 一样），Block 删除时级联清理；时间统一用毫秒。
CREATE TABLE IF NOT EXISTS video_resources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    platform TEXT NOT NULL CHECK (platform IN ('bilibili', 'youtube', 'local')),
    external_id TEXT NOT NULL,
    part INTEGER NOT NULL DEFAULT 1 CHECK (part >= 1),
    title TEXT,
    duration_ms INTEGER CHECK (duration_ms IS NULL OR duration_ms > 0),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (platform, external_id, part)
);

CREATE TABLE IF NOT EXISTS block_videos (
    block_id INTEGER NOT NULL REFERENCES blocks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    video_id INTEGER NOT NULL REFERENCES video_resources(id) ON DELETE CASCADE,
    PRIMARY KEY (block_id, position)
);

CREATE TABLE IF NOT EXISTS video_anchors (
    block_id INTEGER PRIMARY KEY REFERENCES blocks(id) ON DELETE CASCADE,
    start_ms INTEGER NOT NULL CHECK (start_ms >= 0),
    end_ms INTEGER CHECK (end_ms IS NULL OR end_ms > start_ms)
);

CREATE TABLE IF NOT EXISTS video_progress (
    video_id INTEGER PRIMARY KEY REFERENCES video_resources(id) ON DELETE CASCADE,
    position_ms INTEGER NOT NULL CHECK (position_ms >= 0),
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS video_index_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    version INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_block_videos_video ON block_videos(video_id);

CREATE TABLE IF NOT EXISTS courses (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS course_lessons (
    course_id INTEGER NOT NULL REFERENCES courses(id) ON DELETE CASCADE,
    video_id INTEGER NOT NULL REFERENCES video_resources(id) ON DELETE CASCADE,
    block_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY(course_id,video_id)
);
CREATE TABLE IF NOT EXISTS video_study (
    video_id INTEGER PRIMARY KEY REFERENCES video_resources(id) ON DELETE CASCADE,
    watched_ms INTEGER NOT NULL DEFAULT 0,
    later INTEGER NOT NULL DEFAULT 0,
    completed_day TEXT
);
CREATE TABLE IF NOT EXISTS study_settings (
    id INTEGER PRIMARY KEY CHECK(id=1),
    daily_goal INTEGER NOT NULL DEFAULT 1
);
INSERT OR IGNORE INTO study_settings(id) VALUES(1);

-- 学习记录最后修改的时间（毫秒），跨设备同步时按记录比较，较新的一方胜出。
-- key：pos:<视频> 播放位置，mark:<视频> 稍后看与完成，course:<小写课程名> 课程（gone=1 表示已删除），goal 每日目标。
-- <视频> 是 平台:编号:分P，两端一致。没有记录的旧数据按 0 处理。
CREATE TABLE IF NOT EXISTS study_stamps (
    key TEXT PRIMARY KEY,
    at INTEGER NOT NULL,
    gone INTEGER NOT NULL DEFAULT 0
);
CREATE TRIGGER IF NOT EXISTS study_stamp_position AFTER INSERT ON video_progress BEGIN
    INSERT INTO study_stamps(key,at) SELECT 'pos:'||platform||':'||external_id||':'||part,
        CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) FROM video_resources WHERE id=NEW.video_id
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_position_update AFTER UPDATE OF position_ms ON video_progress
WHEN NEW.position_ms IS NOT OLD.position_ms BEGIN
    INSERT INTO study_stamps(key,at) SELECT 'pos:'||platform||':'||external_id||':'||part,
        CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) FROM video_resources WHERE id=NEW.video_id
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
-- 只累计观看时长的插入不算标记修改，否则会用「未完成」盖掉另一端的完成记录。
CREATE TRIGGER IF NOT EXISTS study_stamp_mark AFTER INSERT ON video_study
WHEN NEW.later<>0 OR NEW.completed_day IS NOT NULL BEGIN
    INSERT INTO study_stamps(key,at) SELECT 'mark:'||platform||':'||external_id||':'||part,
        CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) FROM video_resources WHERE id=NEW.video_id
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_mark_update AFTER UPDATE OF later,completed_day ON video_study
WHEN NEW.later IS NOT OLD.later OR NEW.completed_day IS NOT OLD.completed_day BEGIN
    INSERT INTO study_stamps(key,at) SELECT 'mark:'||platform||':'||external_id||':'||part,
        CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) FROM video_resources WHERE id=NEW.video_id
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_course AFTER INSERT ON courses BEGIN
    INSERT INTO study_stamps(key,at) VALUES('course:'||lower(NEW.name),CAST((julianday('now')-2440587.5)*86400000 AS INTEGER))
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_course_rename AFTER UPDATE OF name ON courses
WHEN lower(NEW.name)<>lower(OLD.name) BEGIN
    INSERT INTO study_stamps(key,at,gone) VALUES('course:'||lower(OLD.name),CAST((julianday('now')-2440587.5)*86400000 AS INTEGER),1)
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=1;
    INSERT INTO study_stamps(key,at) VALUES('course:'||lower(NEW.name),CAST((julianday('now')-2440587.5)*86400000 AS INTEGER))
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_course_delete AFTER DELETE ON courses BEGIN
    INSERT INTO study_stamps(key,at,gone) VALUES('course:'||lower(OLD.name),CAST((julianday('now')-2440587.5)*86400000 AS INTEGER),1)
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=1;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_lesson AFTER INSERT ON course_lessons BEGIN
    INSERT INTO study_stamps(key,at) SELECT 'course:'||lower(name),CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
        FROM courses WHERE id=NEW.course_id
    ON CONFLICT(key) DO UPDATE SET at=excluded.at,gone=0;
END;
CREATE TRIGGER IF NOT EXISTS study_stamp_goal AFTER UPDATE OF daily_goal ON study_settings
WHEN NEW.daily_goal IS NOT OLD.daily_goal BEGIN
    INSERT INTO study_stamps(key,at) VALUES('goal',CAST((julianday('now')-2440587.5)*86400000 AS INTEGER))
    ON CONFLICT(key) DO UPDATE SET at=excluded.at;
END;
CREATE TABLE IF NOT EXISTS video_subtitles (
    video_id INTEGER PRIMARY KEY REFERENCES video_resources(id) ON DELETE CASCADE,
    file_name TEXT NOT NULL,
    cues TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS page_versions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    saved_at INTEGER NOT NULL DEFAULT (CAST(strftime('%s','now') AS INTEGER)),
    before_restore INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_versions_page ON page_versions(page_id,id);
CREATE TABLE IF NOT EXISTS version_blocks (
    version_id INTEGER NOT NULL REFERENCES page_versions(id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    parent_id INTEGER,
    position INTEGER NOT NULL,
    content TEXT NOT NULL,
    collapsed INTEGER NOT NULL,
    PRIMARY KEY(version_id,id)
);
CREATE TABLE IF NOT EXISTS backup_preferences (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    hours INTEGER NOT NULL DEFAULT 24,
    keep_count INTEGER NOT NULL DEFAULT 14,
    failure TEXT
);
INSERT OR IGNORE INTO backup_preferences(singleton) VALUES(1);
