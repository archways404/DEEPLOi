ALTER TABLE environments ADD COLUMN freeze_reason TEXT;
ALTER TABLE environments ADD COLUMN freeze_until INTEGER;

CREATE VIEW frozen_deployment_jobs AS
SELECT j.id
FROM jobs j
JOIN environments e ON e.id=CASE j.job_type
    WHEN 'release.promote' THEN (SELECT environment_id FROM releases WHERE id=json_extract(j.payload_json,'$.release_id'))
    WHEN 'release.rollback' THEN (SELECT environment_id FROM releases WHERE id=json_extract(j.payload_json,'$.release_id'))
    WHEN 'cluster.application.apply' THEN (SELECT environment_id FROM kubernetes_applications
        WHERE id=json_extract(j.payload_json,'$.application_id') AND job_id=j.id)
END OR (j.job_type='cluster.application.apply' AND e.runtime_engine='kubernetes' AND EXISTS (
    SELECT 1 FROM kubernetes_applications a
    WHERE a.id=json_extract(j.payload_json,'$.application_id') AND a.job_id=j.id
        AND a.cluster_id=e.cluster_id AND a.namespace=e.kubernetes_namespace
))
WHERE j.job_type IN ('release.promote','release.rollback','cluster.application.apply')
    AND e.freeze_reason IS NOT NULL AND (e.freeze_until IS NULL OR e.freeze_until>unixepoch());
