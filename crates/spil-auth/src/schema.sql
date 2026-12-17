CREATE TABLE IF NOT EXISTS auth_admin (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    verifier BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS auth_attempts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL
);

-- Session-guard timestamps are UTC microseconds. Only token digests reach SQLite.
CREATE TABLE IF NOT EXISTS auth_sessions (
    id BLOB PRIMARY KEY NOT NULL,
    subject TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    authenticated_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    step_up_required INTEGER NOT NULL,
    baseline TEXT NOT NULL,
    origin TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_subject ON auth_sessions(subject);
CREATE TABLE IF NOT EXISTS auth_tokens (
    seq INTEGER PRIMARY KEY,
    session_id BLOB NOT NULL REFERENCES auth_sessions(id) ON DELETE CASCADE,
    hash BLOB UNIQUE NOT NULL,
    access_hash BLOB UNIQUE,
    issued_at INTEGER NOT NULL,
    first_used_at INTEGER,
    last_used_at INTEGER,
    superseded_at INTEGER
);
CREATE UNIQUE INDEX IF NOT EXISTS auth_current ON auth_tokens(session_id)
    WHERE superseded_at IS NULL;
CREATE INDEX IF NOT EXISTS auth_history ON auth_tokens(session_id, superseded_at);

CREATE TABLE IF NOT EXISTS auth_events (
    at INTEGER NOT NULL,
    session_id BLOB NOT NULL,
    kind TEXT NOT NULL,
    enforced INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS auth_claims (
    scope TEXT NOT NULL,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (scope, kind)
);
