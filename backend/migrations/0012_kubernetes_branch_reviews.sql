CREATE TABLE kubernetes_branch_reviews (
    id TEXT PRIMARY KEY,
    environment_id TEXT NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    branch TEXT NOT NULL,
    cluster_id TEXT NOT NULL,
    namespace TEXT NOT NULL,
    application TEXT NOT NULL,
    clone_url TEXT NOT NULL,
    integration_id TEXT,
    requested_sha TEXT,
    resolved_sha TEXT,
    manifest_yaml TEXT,
    job_id TEXT NOT NULL REFERENCES jobs(id),
    created_at TEXT NOT NULL,
    CHECK ((manifest_yaml IS NULL) = (resolved_sha IS NULL))
);
CREATE UNIQUE INDEX kubernetes_branch_reviews_push
    ON kubernetes_branch_reviews(environment_id, branch, cluster_id, namespace, application, clone_url, requested_sha);
CREATE INDEX kubernetes_branch_reviews_environment
    ON kubernetes_branch_reviews(environment_id, created_at DESC);

ALTER TABLE kubernetes_applications ADD COLUMN branch_review_id TEXT REFERENCES kubernetes_branch_reviews(id) ON DELETE SET NULL;
