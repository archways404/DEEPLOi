ALTER TABLE clusters ADD COLUMN ownership_class TEXT NOT NULL DEFAULT 'external';
ALTER TABLE clusters ADD COLUMN distribution TEXT NOT NULL DEFAULT 'generic';
ALTER TABLE clusters ADD COLUMN auth_mode TEXT;
ALTER TABLE clusters ADD COLUMN connection_capabilities_json TEXT NOT NULL DEFAULT '{}';

UPDATE clusters
SET distribution = CASE
      WHEN provider = 'k3s' THEN 'k3s'
      WHEN provider = 'kubernetes' THEN 'generic'
      ELSE provider
    END,
    provider = 'kubernetes',
    ownership_class = 'external';
