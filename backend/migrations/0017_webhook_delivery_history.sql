ALTER TABLE webhook_deliveries ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL;
ALTER TABLE webhook_deliveries ADD COLUMN commit_sha TEXT;
ALTER TABLE webhook_deliveries ADD COLUMN release_id TEXT REFERENCES releases(id) ON DELETE SET NULL;

CREATE INDEX idx_webhook_deliveries_project_recent
  ON webhook_deliveries(project_id, received_at DESC, id DESC)
  WHERE provider = 'github' AND project_id IS NOT NULL;
