CREATE TABLE kubernetes_variable_links (
    project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
    group_id TEXT REFERENCES project_groups(id) ON DELETE CASCADE,
    branch TEXT NOT NULL DEFAULT '',
    runtime_name TEXT NOT NULL,
    binding_json TEXT NOT NULL,
    CHECK ((project_id IS NULL) != (group_id IS NULL)),
    UNIQUE (project_id, branch, runtime_name),
    UNIQUE (group_id, branch, runtime_name)
);

ALTER TABLE kubernetes_branch_reviews ADD COLUMN scoped_variables_json TEXT NOT NULL DEFAULT '{}';
