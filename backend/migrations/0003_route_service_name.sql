ALTER TABLE routes ADD COLUMN service_name TEXT;

UPDATE routes
SET service_name = (
  SELECT deployment_services.name
  FROM deployment_services
  WHERE deployment_services.id = routes.deployment_service_id
)
WHERE deployment_service_id IS NOT NULL;

