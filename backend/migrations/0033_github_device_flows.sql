CREATE TABLE github_device_flows (
    session_hash TEXT PRIMARY KEY NOT NULL REFERENCES sessions(token_hash) ON DELETE CASCADE,
    id TEXT NOT NULL UNIQUE,
    client_id TEXT NOT NULL,
    nonce BLOB NOT NULL,
    ciphertext BLOB NOT NULL,
    expires_at INTEGER NOT NULL,
    interval INTEGER NOT NULL,
    next_poll INTEGER NOT NULL
);
