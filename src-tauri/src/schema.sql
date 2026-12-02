PRAGMA foreign_keys = ON;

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
