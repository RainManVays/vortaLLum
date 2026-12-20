-- "VSTD". Refuse a history DB even if its schema version happens to match.
PRAGMA application_id = 0x56535444;
PRAGMA user_version = 1;

CREATE TABLE comparisons (
    id TEXT PRIMARY KEY NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    prompt TEXT NOT NULL,
    files TEXT NOT NULL,
    selected_run_id TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

-- Keep a single copy of the input across all attempts. Each attempt owns
-- its own profile, so changing B preserves the prior result and settings.
CREATE TABLE comparison_runs (
    id TEXT PRIMARY KEY NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    comparison_id TEXT NOT NULL REFERENCES comparisons(id) ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    variant TEXT NOT NULL CHECK(variant IN ('A','B')),
    request_id TEXT NOT NULL,
    snapshot_hash TEXT NOT NULL,
    profile TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued' CHECK(status IN (
        'queued','running','completed','cancelled','failed','interrupted'
    )),
    result TEXT NOT NULL DEFAULT '{}',
    UNIQUE(comparison_id, generation, variant),
    UNIQUE(request_id, variant)
);

CREATE UNIQUE INDEX one_running_attempt ON comparison_runs(status) WHERE status = 'running';

CREATE TABLE comparison_profiles (
    name TEXT PRIMARY KEY NOT NULL,
    profile TEXT NOT NULL
);
