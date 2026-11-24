CREATE TABLE kubernetes_applications (
  id TEXT PRIMARY KEY,
  cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
  application TEXT NOT NULL,
  namespace TEXT NOT NULL,
  manifest_yaml TEXT NOT NULL,
  manifest_hash TEXT NOT NULL,
  components_json TEXT NOT NULL DEFAULT '[]',
  migrations_json TEXT NOT NULL DEFAULT '[]',
  observed_state_json TEXT NOT NULL DEFAULT '{}',
  status TEXT NOT NULL DEFAULT 'queued',
  job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL,
  last_error TEXT,
  applied_by TEXT REFERENCES users(id) ON DELETE SET NULL,
  applied_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(cluster_id, application, namespace)
);

CREATE INDEX kubernetes_applications_cluster_status
  ON kubernetes_applications(cluster_id, status, updated_at);

INSERT INTO kubernetes_applications(
  id, cluster_id, application, namespace, manifest_yaml, manifest_hash,
  components_json, migrations_json, observed_state_json, status, applied_at,
  created_at, updated_at
)
SELECT
  'demo-k8s-orbit', 'demo-cluster-edge', 'orbit', 'orbit-prod',
  '# Simulated application state. Use Plan application to inspect and apply a full manifest.',
  'demo-orbit-7f84',
  '[{"name":"web","role":"stateless","workload":"Deployment","replicas":2,"persistent":false,"public_ports":["http"],"update_behavior":"rolling update"},{"name":"api","role":"stateless","workload":"Deployment","replicas":3,"persistent":false,"public_ports":[],"update_behavior":"rolling update"},{"name":"database","role":"database","workload":"StatefulSet","replicas":1,"persistent":true,"public_ports":[],"update_behavior":"stable identity and PVC"}]',
  '["orbit-schema-4d21ab90"]',
  '{"deployments":2,"statefulsets":1,"services":3,"jobs":1,"ready":true}',
  'ready', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
WHERE EXISTS(SELECT 1 FROM clusters WHERE id='demo-cluster-edge');
