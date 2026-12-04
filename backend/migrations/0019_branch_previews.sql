CREATE TABLE branch_preview_settings (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    template_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    branch_prefix TEXT NOT NULL,
    ttl_hours INTEGER NOT NULL CHECK (ttl_hours BETWEEN 1 AND 168)
);

CREATE TABLE branch_previews (
    environment_id TEXT PRIMARY KEY REFERENCES environments(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    branch TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    cleanup_job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL,
    UNIQUE(project_id, branch)
);

CREATE INDEX branch_previews_due ON branch_previews(expires_at)
    WHERE cleanup_job_id IS NULL;

CREATE TRIGGER branch_preview_no_route_insert
BEFORE INSERT ON routes
WHEN EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=NEW.environment_id)
BEGIN
    SELECT RAISE(ABORT, 'Branch previews cannot have managed routes');
END;

CREATE TRIGGER branch_preview_no_route_update
BEFORE UPDATE OF environment_id ON routes
WHEN EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=NEW.environment_id)
BEGIN
    SELECT RAISE(ABORT, 'Branch previews cannot have managed routes');
END;
