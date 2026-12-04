CREATE TABLE deployment_variable_links (
    project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
    group_id TEXT REFERENCES project_groups(id) ON DELETE CASCADE,
    branch TEXT NOT NULL DEFAULT '',
    runtime_name TEXT NOT NULL,
    secret_id TEXT NOT NULL REFERENCES secrets(id) ON DELETE RESTRICT,
    use_at_build INTEGER NOT NULL DEFAULT 0,
    CHECK ((project_id IS NULL) != (group_id IS NULL)),
    UNIQUE (project_id, branch, runtime_name),
    UNIQUE (group_id, branch, runtime_name)
);
