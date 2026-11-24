CREATE TABLE docker_destinations (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  context_name TEXT NOT NULL UNIQUE,
  advertised_address TEXT NOT NULL,
  bind_address TEXT NOT NULL DEFAULT '0.0.0.0',
  status TEXT NOT NULL DEFAULT 'not_tested',
  docker_version TEXT,
  last_checked_at TEXT,
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

ALTER TABLE environments ADD COLUMN docker_destination_id TEXT REFERENCES docker_destinations(id) ON DELETE RESTRICT;
ALTER TABLE releases ADD COLUMN docker_destination_id TEXT REFERENCES docker_destinations(id) ON DELETE RESTRICT;

CREATE INDEX docker_destinations_status ON docker_destinations(status, updated_at);
