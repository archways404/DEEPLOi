CREATE TABLE project_memberships (
  group_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK (role IN ('viewer', 'operator')),
  PRIMARY KEY (group_id, user_id)
);

CREATE INDEX project_memberships_user ON project_memberships(user_id, group_id);

CREATE TABLE project_invitations (
  id TEXT PRIMARY KEY,
  group_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
  username TEXT NOT NULL COLLATE NOCASE,
  role TEXT NOT NULL CHECK (role IN ('viewer', 'operator')),
  token_hash TEXT NOT NULL UNIQUE,
  expires_at TEXT NOT NULL,
  UNIQUE (group_id, username)
);
