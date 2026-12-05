CREATE TABLE managed_cluster_credential_rotations (
  cluster_id TEXT PRIMARY KEY REFERENCES managed_cluster_installations(cluster_id) ON DELETE CASCADE,
  generation TEXT NOT NULL,
  previous_generation TEXT,
  previous_fingerprint TEXT NOT NULL,
  plan_id TEXT NOT NULL,
  phase TEXT NOT NULL CHECK(phase IN ('preparing','switched','completed'))
);
