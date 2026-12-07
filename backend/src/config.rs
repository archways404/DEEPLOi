use std::{
    env,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

use anyhow::{Context, Result, bail};
use secrecy::SecretString;

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub database_url: String,
    pub data_dir: PathBuf,
    pub public_url: String,
    pub host_address: String,
    pub docker_bind_address: String,
    pub port_start: u16,
    pub port_end: u16,
    pub master_key_file: PathBuf,
    pub frontend_dist: PathBuf,
    pub setup_token: SecretString,
    pub demo_mode: bool,
    pub public_demo: bool,
    pub full_setup: bool,
    pub bundled_runtimes: bool,
    pub local_k3s: bool,
    pub(crate) github_oauth: Option<crate::api::github_oauth::Settings>,
    pub(crate) notification_target: Option<crate::notifications::Target>,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let public_demo = bool_var("DEPLJ_PUBLIC_DEMO", false)?;
        let demo_mode = public_demo || bool_var("DEPLJ_DEMO_MODE", false)?;
        let local_k3s = !demo_mode && bool_var("DEPLJ_LOCAL_K3S", false)?;
        let full_setup = !demo_mode && bool_var("DEPLJ_FULL_SETUP", false)?;
        let bundled_runtimes = !demo_mode && bool_var("DEPLJ_BUNDLED_RUNTIMES", false)?;
        anyhow::ensure!(
            !local_k3s || !(bundled_runtimes || full_setup),
            "DEPLJ_LOCAL_K3S requires the standard Docker stack."
        );
        let data_dir = PathBuf::from(var("DEPLJ_DATA_DIR", "./data"));
        let bind = var("DEPLJ_BIND", "0.0.0.0:8080")
            .parse()
            .context("DEPLJ_BIND must be an IP:port pair")?;
        let public_url = var("DEPLJ_PUBLIC_URL", "http://localhost:8080");
        let host_address = var("DEPLJ_HOST_ADDRESS", "127.0.0.1");
        host_address
            .parse::<Ipv4Addr>()
            .context("DEPLJ_HOST_ADDRESS must be an IPv4 address")?;
        let docker_bind_address =
            env::var("DEPLJ_DOCKER_BIND_ADDRESS").unwrap_or_else(|_| host_address.clone());
        docker_bind_address
            .parse::<Ipv4Addr>()
            .context("DEPLJ_DOCKER_BIND_ADDRESS must be an IPv4 address")?;
        let (port_start, port_end) = parse_port_range(&var("DEPLJ_PORT_RANGE", "22000-22999"))?;
        let frontend_dist = PathBuf::from(var("DEPLJ_FRONTEND_DIST", "frontend/dist"));
        let setup_token = if demo_mode {
            "demo-mode-session-only-token".to_owned()
        } else {
            load_setup_token()?
        };
        Ok(Self {
            bind,
            database_url: env::var("DEPLJ_DATABASE_URL").unwrap_or_else(|_| {
                format!("sqlite://{}?mode=rwc", data_dir.join("deplj.db").display())
            }),
            data_dir,
            public_url,
            host_address,
            docker_bind_address,
            port_start,
            port_end,
            master_key_file: PathBuf::from(var(
                "DEPLJ_MASTER_KEY_FILE",
                "/run/secrets/deplj_master_key",
            )),
            frontend_dist,
            setup_token: SecretString::from(setup_token),
            demo_mode,
            public_demo,
            full_setup,
            notification_target: if demo_mode {
                None
            } else {
                crate::notifications::Target::from_env()
            },
            bundled_runtimes,
            local_k3s,
            github_oauth: if demo_mode {
                None
            } else {
                crate::api::github_oauth::Settings::from_env()?
            },
        })
    }
}

fn bool_var(key: &str, default: bool) -> Result<bool> {
    match env::var(key) {
        Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(true),
            "0" | "false" | "no" | "off" => Ok(false),
            _ => bail!("{key} must be true or false"),
        },
        Err(_) => Ok(default),
    }
}

fn load_setup_token() -> Result<String> {
    let value = if let Ok(value) = env::var("DEPLJ_SETUP_TOKEN") {
        value
    } else {
        let path = PathBuf::from(var(
            "DEPLJ_SETUP_TOKEN_FILE",
            "/run/secrets/deplj_setup_token",
        ));
        std::fs::read_to_string(&path).with_context(|| {
            format!(
                "set DEPLJ_SETUP_TOKEN or mount the first-run token at {}",
                path.display()
            )
        })?
    };
    let value = value.trim().to_owned();
    if !(24..=256).contains(&value.len()) {
        bail!("the first-run setup token must be 24 to 256 characters");
    }
    Ok(value)
}

fn var(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_owned())
}

fn parse_port_range(value: &str) -> Result<(u16, u16)> {
    let (start, end) = value
        .split_once('-')
        .context("DEPLJ_PORT_RANGE must use start-end")?;
    let start: u16 = start.parse().context("invalid port range start")?;
    let end: u16 = end.parse().context("invalid port range end")?;
    if start < 1024 || end <= start {
        bail!("managed port range must start above 1023 and contain at least two ports");
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::{load_setup_token, parse_port_range};

    #[test]
    fn validates_port_ranges() {
        assert_eq!(parse_port_range("22000-22999").unwrap(), (22000, 22999));
        assert!(parse_port_range("80-90").is_err());
        assert!(parse_port_range("23000-22000").is_err());
    }

    #[test]
    fn setup_token_has_a_minimum_entropy_budget() {
        unsafe { std::env::set_var("DEPLJ_SETUP_TOKEN", "short") };
        assert!(load_setup_token().is_err());
        unsafe { std::env::set_var("DEPLJ_SETUP_TOKEN", "a-test-only-setup-token-with-32-chars") };
        assert!(load_setup_token().is_ok());
        unsafe { std::env::remove_var("DEPLJ_SETUP_TOKEN") };
    }
}
