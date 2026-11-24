CREATE TABLE managed_cluster_installations (
  cluster_id TEXT PRIMARY KEY REFERENCES clusters(id) ON DELETE RESTRICT,
  helper_instance_id TEXT NOT NULL UNIQUE,
  lifecycle_status TEXT NOT NULL CHECK(lifecycle_status IN ('installing','healthy','degraded','upgrading','restoring','repairing','uninstalling','failed')),
  k3s_version TEXT NOT NULL,
  k3s_sha256 TEXT NOT NULL CHECK(length(k3s_sha256) = 64),
  configuration_json TEXT NOT NULL DEFAULT '{}',
  current_operation_json TEXT NOT NULL DEFAULT '{}',
  last_backup_id TEXT,
  last_backup_at TEXT,
  upgrade_version TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX managed_cluster_installations_status
  ON managed_cluster_installations(lifecycle_status, updated_at);

CREATE TRIGGER clusters_cannot_insert_managed_without_installation
BEFORE INSERT ON clusters
WHEN NEW.ownership_class = 'managed'
BEGIN
  SELECT RAISE(ABORT, 'managed cluster must be adopted through the helper lifecycle');
END;

CREATE TRIGGER clusters_managed_requires_installation
BEFORE UPDATE OF ownership_class ON clusters
WHEN NEW.ownership_class = 'managed'
  AND NOT EXISTS (
    SELECT 1 FROM managed_cluster_installations m WHERE m.cluster_id = NEW.id
  )
BEGIN
  SELECT RAISE(ABORT, 'managed cluster requires a helper-owned lifecycle record');
END;

CREATE TRIGGER managed_cluster_cannot_disconnect
BEFORE DELETE ON clusters
WHEN OLD.ownership_class = 'managed'
BEGIN
  SELECT RAISE(ABORT, 'managed cluster requires the reviewed uninstall lifecycle');
END;

CREATE TRIGGER managed_cluster_installation_cannot_orphan_owner
BEFORE DELETE ON managed_cluster_installations
WHEN EXISTS (
  SELECT 1 FROM clusters c
  WHERE c.id = OLD.cluster_id AND c.ownership_class = 'managed'
)
BEGIN
  SELECT RAISE(ABORT, 'managed cluster lifecycle evidence cannot be removed while owned');
END;
