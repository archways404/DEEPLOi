use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};

pub type ScopedVariables = BTreeMap<String, ScopedVariable>;

#[derive(Debug, thiserror::Error)]
#[error(
    "The Kubernetes environment inherits more than 256 variables or 64 KiB of configuration. Remove or shorten scoped variables and review again."
)]
pub(crate) struct ScopeLimitExceeded;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Binding {
    Plain { value: String },
    Secret { secret: String, key: String },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ScopedVariable {
    pub binding: Binding,
    pub origin: String,
}

pub(crate) async fn resolve(
    connection: &mut SqliteConnection,
    environment_id: Option<&str>,
    branch: Option<&str>,
) -> Result<ScopedVariables> {
    let Some(environment_id) = environment_id else {
        return Ok(BTreeMap::new());
    };
    let rows = sqlx::query(
        "WITH target AS (
            SELECT e.project_id,p.group_id,
                   CASE WHEN substr(COALESCE(?2,e.branch_pattern),1,11)='refs/heads/'
                        THEN substr(COALESCE(?2,e.branch_pattern),12)
                        ELSE COALESCE(?2,e.branch_pattern) END branch
            FROM environments e JOIN projects p ON p.id=e.project_id
            WHERE e.id=?1 AND e.runtime_engine='kubernetes' AND p.status!='pending_deletion'
            AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id AND b.pull_request_number IS NOT NULL)
        ), ranked AS (
            SELECT l.runtime_name,l.binding_json,
                   CASE WHEN l.project_id IS NULL THEN 'group' ELSE 'project' END ||
                   CASE WHEN l.branch='' THEN '_default' ELSE '_branch' END origin,
                   ROW_NUMBER() OVER (PARTITION BY l.runtime_name
                     ORDER BY (l.branch!='') DESC,(l.project_id IS NOT NULL) DESC) rank
            FROM target t JOIN kubernetes_variable_links l
              ON (l.project_id=t.project_id OR l.group_id=t.group_id)
             AND (l.branch='' OR l.branch=t.branch)
        )
        SELECT runtime_name,binding_json,origin FROM ranked WHERE rank=1 LIMIT 257",
    )
    .bind(environment_id)
    .bind(branch)
    .fetch_all(connection)
    .await?;
    let mut variables = BTreeMap::new();
    let mut bytes = 0;
    for row in rows {
        let binding_json: &str = row.get("binding_json");
        bytes += binding_json.len();
        variables.insert(
            row.get("runtime_name"),
            ScopedVariable {
                binding: serde_json::from_str(binding_json)?,
                origin: row.get("origin"),
            },
        );
    }
    if variables.len() > 256 || bytes > 64 * 1024 {
        return Err(ScopeLimitExceeded.into());
    }
    Ok(variables)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{Connection, SqliteConnection};

    #[tokio::test]
    async fn branch_defaults_follow_precedence_and_stay_within_the_environment() {
        let mut connection = SqliteConnection::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!().run(&mut connection).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO project_groups(id,name,created_at,updated_at) VALUES
                ('group','Group','now','now'),('other','Other','now','now');
            INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES
                ('source','source','Source','group','now','now'),('other','other','Other','other','now','now');
            INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,created_at,updated_at) VALUES
                ('kube','source','Kubernetes','kube','refs/heads/dev','kubernetes','now','now'),
                ('docker','source','Docker','docker','dev','docker','now','now'),
                ('other','other','Other','other','dev','kubernetes','now','now');
            INSERT INTO kubernetes_variable_links(project_id,group_id,branch,runtime_name,binding_json) VALUES
                (NULL,'group','','LOG_LEVEL','{"kind":"plain","value":"group"}'),
                ('source',NULL,'','LOG_LEVEL','{"kind":"plain","value":"source"}'),
                (NULL,'group','dev','LOG_LEVEL','{"kind":"plain","value":"group-dev"}'),
                ('source',NULL,'dev','LOG_LEVEL','{"kind":"plain","value":"source-dev"}');"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        let resolved = resolve(&mut connection, Some("kube"), None).await.unwrap();
        assert_eq!(resolved["LOG_LEVEL"].origin, "project_branch");
        assert!(
            matches!(&resolved["LOG_LEVEL"].binding, Binding::Plain { value } if value == "source-dev")
        );
        let main = resolve(&mut connection, Some("kube"), Some("refs/heads/main"))
            .await
            .unwrap();
        assert_eq!(main["LOG_LEVEL"].origin, "project_default");
        for id in ["docker", "other"] {
            assert!(
                resolve(&mut connection, Some(id), None)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }
}
