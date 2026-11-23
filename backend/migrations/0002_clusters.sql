CREATE TABLE clusters (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  provider TEXT NOT NULL,
  server_url TEXT,
  context_name TEXT,
  default_namespace TEXT NOT NULL DEFAULT 'default',
  kubeconfig_secret_id TEXT REFERENCES secrets(id) ON DELETE SET NULL,
  status TEXT NOT NULL DEFAULT 'not_tested',
  kubernetes_version TEXT,
  node_count INTEGER,
  last_checked_at TEXT,
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX clusters_status ON clusters(status, updated_at);
