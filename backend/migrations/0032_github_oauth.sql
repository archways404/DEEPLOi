ALTER TABLE integrations ADD COLUMN github_oauth_user_id INTEGER;
CREATE UNIQUE INDEX integrations_github_oauth_user ON integrations(github_oauth_user_id)
    WHERE github_oauth_user_id IS NOT NULL;

CREATE TABLE github_oauth_flows (
    state_hash TEXT PRIMARY KEY NOT NULL,
    browser_hash TEXT NOT NULL,
    session_hash TEXT NOT NULL REFERENCES sessions(token_hash) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
