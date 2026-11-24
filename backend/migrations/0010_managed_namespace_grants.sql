CREATE TABLE managed_cluster_namespace_grants (
  cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE RESTRICT,
  namespace TEXT NOT NULL,
  plan_id TEXT NOT NULL CHECK(length(plan_id) = 64),
  manifest_sha256 TEXT NOT NULL CHECK(length(manifest_sha256) = 64),
  status TEXT NOT NULL CHECK(status IN ('applied','failed','revoked')),
  checks_json TEXT NOT NULL DEFAULT '[]',
  last_error TEXT,
  applied_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY(cluster_id, namespace)
);

CREATE INDEX managed_cluster_namespace_grants_status
  ON managed_cluster_namespace_grants(cluster_id, status, updated_at);

CREATE UNIQUE INDEX environments_kubernetes_namespace_unique
  ON environments(cluster_id, kubernetes_namespace)
  WHERE runtime_engine = 'kubernetes' AND cluster_id IS NOT NULL AND kubernetes_namespace IS NOT NULL;
