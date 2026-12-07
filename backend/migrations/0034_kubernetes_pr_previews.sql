ALTER TABLE branch_previews ADD COLUMN pull_request_number INTEGER;
ALTER TABLE branch_previews ADD COLUMN preview_sha TEXT;

CREATE UNIQUE INDEX branch_previews_pull_request
    ON branch_previews(project_id, pull_request_number)
    WHERE pull_request_number IS NOT NULL;

-- Keep the last signed PR update after ephemeral resources are removed, so a
-- late delivery cannot reopen an older preview after a close.
CREATE TABLE kubernetes_pr_preview_events (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    pull_request_number INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    closed INTEGER NOT NULL CHECK (closed IN (0,1)),
    PRIMARY KEY (project_id,pull_request_number)
);
