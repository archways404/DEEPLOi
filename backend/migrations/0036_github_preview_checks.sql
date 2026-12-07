CREATE TABLE github_preview_checks (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    sha TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    integration_id TEXT NOT NULL,
    clone_url TEXT NOT NULL,
    check_id INTEGER,
    published_state TEXT,
    retry_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (project_id, sha)
);
