PRAGMA foreign_keys = ON;

CREATE TABLE users (
  id TEXT PRIMARY KEY,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  password_hash TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT 'owner',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE sessions (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token_hash TEXT NOT NULL UNIQUE,
  csrf_token TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL
);

CREATE UNIQUE INDEX one_owner_account ON users((1)) WHERE role = 'owner';

CREATE TABLE login_attempts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  username_normalized TEXT NOT NULL,
  success INTEGER NOT NULL DEFAULT 0,
  attempted_at TEXT NOT NULL
);

CREATE INDEX login_attempts_window ON login_attempts(username_normalized, attempted_at);

CREATE TABLE roles (
  name TEXT PRIMARY KEY,
  description TEXT NOT NULL
);

CREATE TABLE role_capabilities (
  role_name TEXT NOT NULL REFERENCES roles(name) ON DELETE CASCADE,
  capability TEXT NOT NULL,
  PRIMARY KEY (role_name, capability)
);

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE integrations (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  base_url TEXT,
  config_json TEXT NOT NULL DEFAULT '{}',
  status TEXT NOT NULL DEFAULT 'not_configured',
  last_checked_at TEXT,
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(kind, name)
);

CREATE TABLE integration_capabilities (
  integration_id TEXT NOT NULL REFERENCES integrations(id) ON DELETE CASCADE,
  capability TEXT NOT NULL,
  supported INTEGER NOT NULL,
  detail TEXT,
  observed_at TEXT NOT NULL,
  PRIMARY KEY (integration_id, capability)
);

CREATE TABLE secrets (
  id TEXT PRIMARY KEY,
  scope_type TEXT NOT NULL,
  scope_id TEXT,
  name TEXT NOT NULL,
  nonce BLOB NOT NULL,
  ciphertext BLOB NOT NULL,
  key_version INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  last_used_at TEXT,
  UNIQUE(scope_type, scope_id, name)
);

CREATE TABLE integration_secrets (
  integration_id TEXT NOT NULL REFERENCES integrations(id) ON DELETE CASCADE,
  purpose TEXT NOT NULL,
  secret_id TEXT NOT NULL REFERENCES secrets(id) ON DELETE RESTRICT,
  PRIMARY KEY (integration_id, purpose)
);

CREATE TABLE repositories (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL DEFAULT 'github',
  provider_repository_id TEXT,
  owner TEXT NOT NULL,
  name TEXT NOT NULL,
  clone_url TEXT NOT NULL,
  default_branch TEXT NOT NULL,
  private INTEGER NOT NULL DEFAULT 0,
  integration_id TEXT REFERENCES integrations(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(provider, owner, name)
);

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  repository_id TEXT REFERENCES repositories(id) ON DELETE RESTRICT,
  description TEXT NOT NULL DEFAULT '',
  source_strategy_json TEXT,
  source_strategy_version INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'draft',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE project_config_versions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  config_json TEXT NOT NULL,
  created_by TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  created_at TEXT NOT NULL,
  UNIQUE(project_id, version)
);

CREATE TABLE environments (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  slug TEXT NOT NULL,
  branch_pattern TEXT NOT NULL,
  trigger_mode TEXT NOT NULL DEFAULT 'push',
  auto_deploy INTEGER NOT NULL DEFAULT 0,
  approval_required INTEGER NOT NULL DEFAULT 1,
  preview_policy TEXT NOT NULL DEFAULT 'candidate',
  health_path TEXT NOT NULL DEFAULT '/health',
  readiness_timeout_seconds INTEGER NOT NULL DEFAULT 120,
  retention_count INTEGER NOT NULL DEFAULT 5,
  resource_limits_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(project_id, slug)
);

CREATE TABLE environment_secret_links (
  environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
  secret_id TEXT NOT NULL REFERENCES secrets(id) ON DELETE RESTRICT,
  runtime_name TEXT NOT NULL,
  use_at_build INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (environment_id, runtime_name)
);

CREATE TABLE releases (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
  commit_sha TEXT NOT NULL,
  ref_name TEXT NOT NULL,
  actor TEXT NOT NULL,
  trigger_kind TEXT NOT NULL,
  status TEXT NOT NULL,
  source_config_version INTEGER NOT NULL,
  config_snapshot_json TEXT NOT NULL,
  secret_names_json TEXT NOT NULL DEFAULT '[]',
  error_category TEXT,
  error_message TEXT,
  started_at TEXT,
  finished_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(environment_id, commit_sha, source_config_version)
);

CREATE TABLE release_images (
  id TEXT PRIMARY KEY,
  release_id TEXT NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
  service_name TEXT NOT NULL,
  image_tag TEXT NOT NULL,
  image_digest TEXT,
  created_at TEXT NOT NULL,
  UNIQUE(release_id, service_name)
);

CREATE TABLE release_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  release_id TEXT NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
  from_status TEXT,
  to_status TEXT NOT NULL,
  message TEXT NOT NULL,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE TABLE deployments (
  id TEXT PRIMARY KEY,
  release_id TEXT NOT NULL REFERENCES releases(id) ON DELETE RESTRICT,
  environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
  engine TEXT NOT NULL,
  runtime_name TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 0,
  candidate INTEGER NOT NULL DEFAULT 1,
  observed_state_json TEXT NOT NULL DEFAULT '{}',
  started_at TEXT,
  stopped_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX one_active_deployment_per_environment
ON deployments(environment_id) WHERE active = 1;

CREATE TABLE deployment_services (
  id TEXT PRIMARY KEY,
  deployment_id TEXT NOT NULL REFERENCES deployments(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  container_id TEXT,
  internal_port INTEGER NOT NULL,
  host_address TEXT NOT NULL,
  host_port INTEGER NOT NULL,
  health_status TEXT NOT NULL DEFAULT 'unknown',
  UNIQUE(deployment_id, name)
);

CREATE TABLE health_checks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  deployment_id TEXT NOT NULL REFERENCES deployments(id) ON DELETE CASCADE,
  check_type TEXT NOT NULL,
  target TEXT NOT NULL,
  status TEXT NOT NULL,
  status_code INTEGER,
  latency_ms INTEGER,
  detail TEXT,
  checked_at TEXT NOT NULL
);

CREATE TABLE routes (
  id TEXT PRIMARY KEY,
  environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
  deployment_service_id TEXT REFERENCES deployment_services(id) ON DELETE SET NULL,
  domain TEXT NOT NULL COLLATE NOCASE,
  path TEXT NOT NULL DEFAULT '/',
  tls_mode TEXT NOT NULL DEFAULT 'existing',
  certificate_ref TEXT,
  dns_mode TEXT NOT NULL DEFAULT 'none',
  dns_value TEXT,
  protection_mode TEXT NOT NULL DEFAULT 'public',
  allowed_groups_json TEXT NOT NULL DEFAULT '[]',
  desired_state_json TEXT NOT NULL DEFAULT '{}',
  observed_state_json TEXT NOT NULL DEFAULT '{}',
  external_resource_id TEXT,
  status TEXT NOT NULL DEFAULT 'pending',
  content_hash TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(domain, path)
);

CREATE TABLE external_resources (
  id TEXT PRIMARY KEY,
  integration_id TEXT NOT NULL REFERENCES integrations(id) ON DELETE RESTRICT,
  resource_type TEXT NOT NULL,
  external_id TEXT NOT NULL,
  owner_marker TEXT NOT NULL,
  content_hash TEXT,
  observed_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(integration_id, resource_type, external_id)
);

CREATE TABLE port_leases (
  id TEXT PRIMARY KEY,
  deployment_id TEXT REFERENCES deployments(id) ON DELETE SET NULL,
  host TEXT NOT NULL,
  protocol TEXT NOT NULL DEFAULT 'tcp',
  port INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'leased',
  leased_at TEXT NOT NULL,
  released_at TEXT,
  UNIQUE(host, protocol, port)
);

CREATE TABLE jobs (
  id TEXT PRIMARY KEY,
  job_type TEXT NOT NULL,
  payload_version INTEGER NOT NULL DEFAULT 1,
  payload_json TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'queued',
  idempotency_key TEXT NOT NULL UNIQUE,
  priority INTEGER NOT NULL DEFAULT 100,
  lease_owner TEXT,
  lease_expires_at TEXT,
  heartbeat_at TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  max_attempts INTEGER NOT NULL DEFAULT 5,
  next_retry_at TEXT,
  cancellation_requested INTEGER NOT NULL DEFAULT 0,
  parent_job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL,
  error_category TEXT,
  error_message TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  finished_at TEXT
);

CREATE INDEX jobs_runnable ON jobs(status, next_retry_at, priority, created_at);

CREATE TABLE job_attempts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
  attempt INTEGER NOT NULL,
  worker_id TEXT NOT NULL,
  started_at TEXT NOT NULL,
  finished_at TEXT,
  outcome TEXT,
  error TEXT
);

CREATE TABLE job_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
  level TEXT NOT NULL,
  event_type TEXT NOT NULL,
  message TEXT NOT NULL,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE TABLE webhook_deliveries (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  delivery_id TEXT NOT NULL,
  event_type TEXT NOT NULL,
  repository_id TEXT,
  ref_name TEXT,
  sender TEXT,
  result TEXT NOT NULL,
  received_at TEXT NOT NULL,
  UNIQUE(provider, delivery_id)
);

CREATE TABLE audit_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  actor_type TEXT NOT NULL,
  actor_id TEXT,
  action TEXT NOT NULL,
  target_type TEXT NOT NULL,
  target_id TEXT,
  outcome TEXT NOT NULL,
  request_id TEXT,
  detail_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

INSERT INTO roles(name, description) VALUES
  ('owner', 'Full control of the DEPLj installation'),
  ('administrator', 'Manages projects, deployments, routes, and integrations'),
  ('developer', 'Builds and deploys assigned projects'),
  ('viewer', 'Read-only operational access');

INSERT INTO role_capabilities(role_name, capability) VALUES
  ('owner', '*'),
  ('administrator', 'projects:write'),
  ('administrator', 'deployments:write'),
  ('administrator', 'integrations:write'),
  ('developer', 'projects:read'),
  ('developer', 'deployments:write'),
  ('viewer', 'projects:read'),
  ('viewer', 'deployments:read');
