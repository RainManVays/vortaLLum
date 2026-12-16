CREATE TABLE chats (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    settings TEXT NOT NULL DEFAULT '{}',
    draft TEXT NOT NULL DEFAULT ''
);
CREATE TABLE runs (
    id TEXT PRIMARY KEY NOT NULL,
    chat_id TEXT NOT NULL REFERENCES chats(id),
    request_hash TEXT NOT NULL,
    settings TEXT NOT NULL,
    workspace TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    partial TEXT NOT NULL DEFAULT '',
    usage TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    finished_at INTEGER
);
CREATE UNIQUE INDEX one_active_turn ON runs(status) WHERE status = 'active';
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id),
    body TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX messages_run ON messages(run_id,seq);
CREATE INDEX runs_chat ON runs(chat_id);
CREATE TABLE tool_calls (
    run_id TEXT NOT NULL REFERENCES runs(id),
    call_id TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    decision TEXT,
    diff TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    message_seq INTEGER UNIQUE REFERENCES messages(seq),
    PRIMARY KEY (run_id,call_id)
);
CREATE VIRTUAL TABLE messages_fts USING fts5(chat_id UNINDEXED, content, tokenize='unicode61');
CREATE TRIGGER index_message AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid,chat_id,content)
    SELECT new.seq,chat_id,json_extract(new.body,'$.content') FROM runs WHERE id=new.run_id;
END;
PRAGMA user_version=1;
