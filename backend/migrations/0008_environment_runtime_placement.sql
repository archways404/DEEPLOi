ALTER TABLE environments ADD COLUMN runtime_engine TEXT NOT NULL DEFAULT 'docker';
ALTER TABLE environments ADD COLUMN cluster_id TEXT REFERENCES clusters(id) ON DELETE RESTRICT;
ALTER TABLE environments ADD COLUMN kubernetes_namespace TEXT;

ALTER TABLE kubernetes_applications ADD COLUMN environment_id TEXT REFERENCES environments(id) ON DELETE SET NULL;

CREATE INDEX environments_runtime_placement
  ON environments(runtime_engine, cluster_id, updated_at);

CREATE INDEX kubernetes_applications_environment
  ON kubernetes_applications(environment_id, updated_at);

CREATE UNIQUE INDEX kubernetes_applications_environment_unique
  ON kubernetes_applications(environment_id)
  WHERE environment_id IS NOT NULL;

UPDATE environments
SET runtime_engine = 'kubernetes',
    cluster_id = 'demo-cluster-edge',
    kubernetes_namespace = 'orbit-prod',
    docker_destination_id = NULL
WHERE id = 'demo-env-api-prod'
  AND EXISTS(SELECT 1 FROM clusters WHERE id='demo-cluster-edge');

UPDATE kubernetes_applications
SET environment_id = 'demo-env-api-prod'
WHERE id = 'demo-k8s-orbit'
  AND EXISTS(SELECT 1 FROM environments WHERE id='demo-env-api-prod');
