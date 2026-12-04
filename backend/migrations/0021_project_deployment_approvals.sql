ALTER TABLE project_memberships RENAME TO project_memberships_old;
DROP INDEX project_memberships_user;
CREATE TABLE project_memberships (
  group_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK (role IN ('viewer', 'operator', 'admin')),
  PRIMARY KEY (group_id, user_id)
);
INSERT INTO project_memberships SELECT * FROM project_memberships_old;
DROP TABLE project_memberships_old;
CREATE INDEX project_memberships_user ON project_memberships(user_id, group_id);

ALTER TABLE project_invitations RENAME TO project_invitations_old;
CREATE TABLE project_invitations (
  id TEXT PRIMARY KEY,
  group_id TEXT NOT NULL REFERENCES project_groups(id) ON DELETE CASCADE,
  username TEXT NOT NULL COLLATE NOCASE,
  role TEXT NOT NULL CHECK (role IN ('viewer', 'operator', 'admin')),
  token_hash TEXT NOT NULL UNIQUE,
  expires_at TEXT NOT NULL,
  UNIQUE (group_id, username)
);
INSERT INTO project_invitations SELECT * FROM project_invitations_old;
DROP TABLE project_invitations_old;

ALTER TABLE environments ADD COLUMN required_reviewers INTEGER NOT NULL DEFAULT 0 CHECK (required_reviewers BETWEEN 0 AND 3);
ALTER TABLE environments ADD COLUMN approval_revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE releases ADD COLUMN requested_by TEXT REFERENCES users(id) ON DELETE SET NULL;

UPDATE releases SET requested_by=(
  SELECT a.actor_id FROM audit_events a JOIN users u ON u.id=a.actor_id
  WHERE a.target_id=releases.id AND a.actor_type='user' AND a.action='release.create'
  ORDER BY a.id LIMIT 1
) WHERE EXISTS(SELECT 1 FROM audit_events a WHERE a.target_id=releases.id AND a.action='release.create');

CREATE TABLE release_approvals (
  release_id TEXT NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
  reviewer_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  policy_revision INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (release_id, reviewer_id, policy_revision)
);

CREATE TRIGGER deployment_approvals_reset_on_group_move
AFTER UPDATE OF group_id ON projects
WHEN OLD.group_id IS NOT NEW.group_id
BEGIN
  UPDATE environments SET approval_revision=approval_revision+1 WHERE project_id=NEW.id;
END;

CREATE TRIGGER deployment_approvals_reset_on_placement_change
AFTER UPDATE OF runtime_engine, docker_destination_id ON environments
WHEN OLD.runtime_engine IS NOT NEW.runtime_engine OR OLD.docker_destination_id IS NOT NEW.docker_destination_id
BEGIN
  UPDATE environments SET approval_revision=approval_revision+1 WHERE id=NEW.id;
END;

CREATE TRIGGER deployment_approvals_revoke_on_role_change
AFTER UPDATE OF role ON project_memberships
WHEN OLD.role='admin' AND NEW.role!='admin'
BEGIN
  DELETE FROM release_approvals WHERE reviewer_id=OLD.user_id AND release_id IN
    (SELECT r.id FROM releases r JOIN projects p ON p.id=r.project_id WHERE p.group_id=OLD.group_id);
END;

CREATE TRIGGER deployment_approvals_revoke_on_removal
AFTER DELETE ON project_memberships
WHEN OLD.role='admin'
BEGIN
  DELETE FROM release_approvals WHERE reviewer_id=OLD.user_id AND release_id IN
    (SELECT r.id FROM releases r JOIN projects p ON p.id=r.project_id WHERE p.group_id=OLD.group_id);
END;

CREATE VIEW release_approval_status AS
SELECT r.id release_id, e.required_reviewers, e.approval_revision,
       r.requested_by, p.group_id, r.status, e.id environment_id,
       (SELECT COUNT(*) FROM release_approvals a JOIN users u ON u.id=a.reviewer_id
        WHERE a.release_id=r.id AND a.policy_revision=e.approval_revision
          AND r.requested_by IS NOT a.reviewer_id
          AND (u.role='owner' OR EXISTS (
            SELECT 1 FROM project_memberships m WHERE m.user_id=u.id AND m.group_id=p.group_id AND m.role='admin'
          ))) approval_count
FROM releases r JOIN projects p ON p.id=r.project_id
JOIN environments e ON e.id=r.environment_id AND e.project_id=p.id;
