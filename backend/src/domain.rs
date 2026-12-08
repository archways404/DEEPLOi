use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceStrategy {
    Image {
        image: String,
        runtime_port: u16,
    },
    Dockerfile {
        context: String,
        dockerfile: String,
        target: Option<String>,
        #[serde(default)]
        build_args: Vec<String>,
        runtime_port: u16,
    },
    Compose {
        file: String,
        #[serde(default)]
        profiles: Vec<String>,
        build_services: Vec<String>,
        routed_services: Vec<RoutedService>,
    },
    Command {
        builder_image: String,
        runtime_image: String,
        workdir: String,
        build_command: String,
        start_command: String,
        artifact_paths: Vec<String>,
        runtime_port: u16,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutedService {
    pub service: String,
    pub port: u16,
}

#[derive(Debug, Error)]
pub enum ValidationError {
    #[error("{0} is required")]
    Required(&'static str),
    #[error("{0} must be a repository-relative path")]
    UnsafePath(&'static str),
    #[error("runtime port must be between 1 and 65535")]
    InvalidPort,
    #[error("command mode commands may not be empty")]
    EmptyCommand,
    #[error("at least one Compose service must be selected")]
    NoServices,
    #[error("container image references contain unsupported characters")]
    InvalidImage,
    #[error(
        "Compose service names may contain only letters, numbers, dots, underscores, and hyphens"
    )]
    InvalidServiceName,
}

impl SourceStrategy {
    pub fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Image {
                image,
                runtime_port,
            } => {
                validate_pinned_image(image)?;
                valid_port(*runtime_port)
            }
            Self::Dockerfile {
                context,
                dockerfile,
                runtime_port,
                ..
            } => {
                safe_relative(context, "context")?;
                safe_relative(dockerfile, "dockerfile")?;
                valid_port(*runtime_port)
            }
            Self::Compose {
                file,
                build_services,
                routed_services,
                ..
            } => {
                safe_relative(file, "compose file")?;
                if build_services.is_empty() || routed_services.is_empty() {
                    return Err(ValidationError::NoServices);
                }
                let service_name =
                    Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]*$").expect("service-name regex");
                if build_services
                    .iter()
                    .any(|name| !service_name.is_match(name))
                    || routed_services
                        .iter()
                        .any(|service| !service_name.is_match(&service.service))
                {
                    return Err(ValidationError::InvalidServiceName);
                }
                for service in routed_services {
                    valid_port(service.port)?;
                }
                Ok(())
            }
            Self::Command {
                builder_image,
                runtime_image,
                workdir,
                build_command,
                start_command,
                artifact_paths,
                runtime_port,
            } => {
                if builder_image.trim().is_empty() {
                    return Err(ValidationError::Required("builder image"));
                }
                if runtime_image.trim().is_empty() {
                    return Err(ValidationError::Required("runtime image"));
                }
                let image_reference = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._/:@+-]{0,254}$")
                    .expect("image-reference regex");
                if !image_reference.is_match(builder_image)
                    || !image_reference.is_match(runtime_image)
                {
                    return Err(ValidationError::InvalidImage);
                }
                safe_relative(workdir.trim_start_matches('/'), "workdir")?;
                for path in artifact_paths {
                    safe_relative(path, "artifact path")?;
                }
                if build_command.trim().is_empty() || start_command.trim().is_empty() {
                    return Err(ValidationError::EmptyCommand);
                }
                valid_port(*runtime_port)
            }
        }
    }

    pub fn render_command_dockerfile(&self) -> Option<String> {
        let Self::Command {
            builder_image,
            runtime_image,
            workdir,
            build_command,
            start_command,
            artifact_paths,
            runtime_port,
        } = self
        else {
            return None;
        };
        let copies = artifact_paths
            .iter()
            .map(|p| {
                format!("COPY --from=builder /workspace/{workdir}/{p} /workspace/{workdir}/{p}")
            })
            .collect::<Vec<_>>()
            .join("\n");
        Some(format!(
            "# syntax=docker/dockerfile:1.7\n# Generated by DEEPLOi. Inspect before building.\nFROM {builder_image} AS builder\nWORKDIR /workspace/{workdir}\nCOPY . /workspace/{workdir}\nRUN [\"/bin/sh\", \"-lc\", {build:?}]\n\nFROM {runtime_image}\nWORKDIR /workspace/{workdir}\n{copies}\nEXPOSE {runtime_port}\nCMD [\"/bin/sh\", \"-lc\", {start:?}]\n",
            build = build_command,
            start = start_command,
        ))
    }
}

pub fn validate_pinned_image(image: &str) -> Result<(), ValidationError> {
    let image = image.trim();
    let Some((name, digest)) = image.rsplit_once("@sha256:") else {
        return Err(ValidationError::InvalidImage);
    };
    let name_pattern = Regex::new(
        r"^[A-Za-z0-9](?:[A-Za-z0-9._-]*(?::[0-9]+)?/)*[A-Za-z0-9][A-Za-z0-9._-]*(?::[A-Za-z0-9_][A-Za-z0-9._-]{0,127})?$",
    )
    .expect("pinned-image-name regex");
    if !name_pattern.is_match(name)
        || digest.len() != 64
        || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(ValidationError::InvalidImage);
    }
    Ok(())
}

pub fn image_digest(image: &str) -> Option<&str> {
    validate_pinned_image(image)
        .ok()
        .and_then(|_| image.rsplit_once("@sha256:").map(|(_, digest)| digest))
}

pub fn release_runtime_key(release_id: &str) -> String {
    release_id
        .bytes()
        .filter(|byte| byte.is_ascii_hexdigit())
        .map(char::from)
        .collect()
}

fn safe_relative(value: &str, name: &'static str) -> Result<(), ValidationError> {
    if value.is_empty() {
        return Err(ValidationError::Required(name));
    }
    let normalized = value.replace('\\', "/");
    if normalized.starts_with('/')
        || normalized.split('/').any(|part| part == "..")
        || normalized.contains('\0')
        || !normalized
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'))
    {
        return Err(ValidationError::UnsafePath(name));
    }
    Ok(())
}

fn valid_port(port: u16) -> Result<(), ValidationError> {
    if port == 0 {
        Err(ValidationError::InvalidPort)
    } else {
        Ok(())
    }
}

pub fn validate_slug(value: &str) -> bool {
    Regex::new(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$")
        .expect("slug regex")
        .is_match(value)
}

pub fn normalize_domain(value: &str) -> Option<String> {
    let domain = value.trim().trim_end_matches('.').to_ascii_lowercase();
    let valid = Regex::new(r"^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$")
        .expect("domain regex")
        .is_match(&domain);
    valid.then_some(domain)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStatus {
    Queued,
    Fetching,
    Validating,
    Building,
    Built,
    Staging,
    Verifying,
    Ready,
    Promoting,
    Active,
    Retired,
    Failed,
    Canceled,
    RolledBack,
    Superseded,
}

impl ReleaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Fetching => "fetching",
            Self::Validating => "validating",
            Self::Building => "building",
            Self::Built => "built",
            Self::Staging => "staging",
            Self::Verifying => "verifying",
            Self::Ready => "ready",
            Self::Promoting => "promoting",
            Self::Active => "active",
            Self::Retired => "retired",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
            Self::RolledBack => "rolled_back",
            Self::Superseded => "superseded",
        }
    }

    pub fn can_transition_to(self, next: Self) -> bool {
        use ReleaseStatus::*;
        if matches!(next, Failed | Canceled) {
            return !matches!(self, Retired | Failed | Canceled | RolledBack | Superseded);
        }
        matches!(
            (self, next),
            (Queued, Fetching)
                | (Fetching, Validating)
                | (Validating, Building)
                | (Building, Built)
                | (Built, Staging)
                | (Staging, Verifying)
                | (Verifying, Ready)
                | (Ready, Promoting)
                | (Promoting, Active)
                | (Active, Retired)
                | (Active, RolledBack)
                | (Ready, Superseded)
                | (Queued, Superseded)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_state_machine_rejects_skips() {
        assert!(ReleaseStatus::Queued.can_transition_to(ReleaseStatus::Fetching));
        assert!(!ReleaseStatus::Queued.can_transition_to(ReleaseStatus::Active));
        assert!(ReleaseStatus::Verifying.can_transition_to(ReleaseStatus::Failed));
        assert!(!ReleaseStatus::Retired.can_transition_to(ReleaseStatus::Failed));
    }

    #[test]
    fn domains_are_normalized() {
        assert_eq!(
            normalize_domain(" App.Example.COM. ").unwrap(),
            "app.example.com"
        );
        assert!(normalize_domain("localhost").is_none());
    }

    #[test]
    fn command_mode_is_rendered_as_a_container_build() {
        let strategy = SourceStrategy::Command {
            builder_image: "node:24-alpine".into(),
            runtime_image: "node:24-alpine".into(),
            workdir: "app".into(),
            build_command: "npm ci && npm run build".into(),
            start_command: "node server.js".into(),
            artifact_paths: vec!["dist".into(), "server.js".into()],
            runtime_port: 3000,
        };
        strategy.validate().unwrap();
        let dockerfile = strategy.render_command_dockerfile().unwrap();
        assert!(dockerfile.contains("FROM node:24-alpine AS builder"));
        assert!(dockerfile.contains("EXPOSE 3000"));
    }

    #[test]
    fn generated_container_definition_rejects_instruction_injection() {
        let strategy = SourceStrategy::Command {
            builder_image: "node:24-alpine\nRUN id".into(),
            runtime_image: "node:24-alpine".into(),
            workdir: "app".into(),
            build_command: "npm run build".into(),
            start_command: "npm start".into(),
            artifact_paths: vec!["dist".into()],
            runtime_port: 3000,
        };
        assert!(matches!(
            strategy.validate(),
            Err(ValidationError::InvalidImage)
        ));
    }

    #[test]
    fn compose_service_names_cannot_inject_override_yaml() {
        let strategy = SourceStrategy::Compose {
            file: "compose.yaml".into(),
            profiles: vec![],
            build_services: vec!["app\nmalicious: true".into()],
            routed_services: vec![RoutedService {
                service: "app".into(),
                port: 8080,
            }],
        };
        assert!(matches!(
            strategy.validate(),
            Err(ValidationError::InvalidServiceName)
        ));
    }

    #[test]
    fn image_strategy_requires_an_immutable_sha256_digest() {
        let digest = "a".repeat(64);
        let strategy = SourceStrategy::Image {
            image: format!("ghcr.io/acme/api@sha256:{digest}"),
            runtime_port: 8080,
        };
        strategy.validate().unwrap();
        assert_eq!(
            image_digest(match &strategy {
                SourceStrategy::Image { image, .. } => image,
                _ => unreachable!(),
            }),
            Some(digest.as_str())
        );

        let mutable = SourceStrategy::Image {
            image: "ghcr.io/acme/api:latest".into(),
            runtime_port: 8080,
        };
        assert!(matches!(
            mutable.validate(),
            Err(ValidationError::InvalidImage)
        ));

        let private_registry = SourceStrategy::Image {
            image: format!("localhost:5001/acme/api:0.5.0@sha256:{digest}"),
            runtime_port: 8080,
        };
        private_registry.validate().unwrap();
    }

    #[test]
    fn release_runtime_keys_do_not_reuse_uuid_v7_timestamp_prefixes() {
        let first = "01a20ba7-0393-7329-9114-018633fe5273";
        let second = "01a20ba7-5f49-7038-9093-abc2d097f61e";
        assert_eq!(&first[..8], &second[..8]);
        assert_ne!(release_runtime_key(first), release_runtime_key(second));
        assert_eq!(release_runtime_key(first).len(), 32);
    }
}
