ALTER TABLE kubernetes_applications
ADD COLUMN desired_state_json TEXT NOT NULL DEFAULT '{}';

ALTER TABLE kubernetes_applications
ADD COLUMN drift_state_json TEXT NOT NULL DEFAULT '{}';

UPDATE kubernetes_applications
SET desired_state_json = '{"field_manager":"deplj","force_conflicts":false,"manifest_hash":"demo-orbit-7f84","resources":[{"api_version":"apps/v1","kind":"Deployment","namespace":"orbit-prod","name":"orbit-web","desired_hash":"6b25b8057f8433d5c075fc7d598293f5d257fb808ef3f6045f3a7da037093269"},{"api_version":"apps/v1","kind":"Deployment","namespace":"orbit-prod","name":"orbit-api","desired_hash":"8045a91985d176694e20dd35d3c8f60cd7dcb78f2e47dba385898bda4d5924f6"},{"api_version":"autoscaling/v2","kind":"HorizontalPodAutoscaler","namespace":"orbit-prod","name":"orbit-web","desired_hash":"0d1875b9ce5d325ec67d1fc76eacdc9235cf2424f1a7af7c8f5096983a2be6d1"},{"api_version":"apps/v1","kind":"StatefulSet","namespace":"orbit-prod","name":"orbit-database","desired_hash":"adca42f6c7553c3750cb8e7c250aa0f1d4e1dcd394b2fd2b4a42a870f99718c7"}]}',
    observed_state_json = '{"deployments":2,"statefulsets":1,"services":3,"jobs":1,"ready":true,"autoscalers":[{"identity":"orbit-prod/HorizontalPodAutoscaler/orbit-web","kind":"HorizontalPodAutoscaler","name":"orbit-web","namespace":"orbit-prod","desired_hash":"0d1875b9ce5d325ec67d1fc76eacdc9235cf2424f1a7af7c8f5096983a2be6d1","present":true,"managed_by_deplj":true,"generation":2,"current_replicas":3,"desired_replicas":3}]}',
    drift_state_json = '{"status":"clear","field_manager":"deplj","force_conflicts":false,"missing":[],"ownership_conflicts":[]}'
WHERE id = 'demo-k8s-orbit';
