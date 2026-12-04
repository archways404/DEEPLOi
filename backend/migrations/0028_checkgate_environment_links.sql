ALTER TABLE integrations ADD COLUMN checkgate_environment_id TEXT;
ALTER TABLE environments ADD COLUMN checkgate_integration_id TEXT REFERENCES integrations(id) ON DELETE RESTRICT;
CREATE INDEX environments_checkgate_integration ON environments(checkgate_integration_id)
WHERE checkgate_integration_id IS NOT NULL;

CREATE VIEW environment_checkgate_links AS
SELECT e.id AS environment_id,
       json_object(
           'integration_id', i.id,
           'name', i.name,
           'environment_id', i.checkgate_environment_id,
           'dashboard_url', i.base_url || '/flags',
           'status', i.status
       ) AS summary_json
FROM environments e
JOIN integrations i ON i.id=e.checkgate_integration_id
WHERE i.kind='checkgate' AND i.checkgate_environment_id IS NOT NULL;
