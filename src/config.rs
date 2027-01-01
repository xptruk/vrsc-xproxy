// Project Name: vrsc-xproxy
// File: src/config.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Added optional Basic Auth fields (auth_user, auth_pass) to WebConfig with helper auth_credentials() so dashboard and API can be protected when exposed publicly.
// - v1.2.4: Added enable_actual_diff toggle (default true) to ProxyConfig so actual share difficulty computation and UI display can be disabled via config.toml.
// - v1.2.0: Added optional NetworkConfig section (`[network]`) with api_url, diff_api_url, and block_api_url for global VRSC network stats polling.
// - v1.0.0: Initial public release with TOML configuration loader and validation for proxy, web, and upstream pools.

use serde::Deserialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub proxy: ProxyConfig,
    pub web: WebConfig,
    #[serde(default)]
    pub network: NetworkConfig,
    pub pools: Vec<PoolConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProxyConfig {
    pub listen: String,
    #[serde(default = "default_client_timeout")]
    pub client_timeout_secs: u64,
    #[serde(default = "default_mux_prefix_bytes")]
    pub mux_prefix_bytes: usize,
    #[serde(default = "default_history_capacity")]
    pub history_capacity: usize,
    #[serde(default = "default_enable_actual_diff")]
    pub enable_actual_diff: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebConfig {
    pub listen: String,
    #[serde(default)]
    pub auth_user: String,
    #[serde(default)]
    pub auth_pass: String,
}

impl WebConfig {
    /// Returns Some((username, password)) when both Basic Auth fields are non-empty.
    pub fn auth_credentials(&self) -> Option<(String, String)> {
        let user = self.auth_user.trim();
        let pass = self.auth_pass.trim();
        if user.is_empty() || pass.is_empty() {
            None
        } else {
            Some((user.to_string(), pass.to_string()))
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PoolConfig {
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub tls: bool,
    pub wallet: String,
    #[serde(default = "default_worker_name")]
    pub worker_name: String,
    #[serde(default = "default_password")]
    pub password: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NetworkConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub api_url: String,
    #[serde(default)]
    pub diff_api_url: String,
    #[serde(default)]
    pub block_api_url: String,
    #[serde(default = "default_network_refresh_secs")]
    pub refresh_secs: u64,
}

fn default_client_timeout() -> u64 {
    300
}

fn default_mux_prefix_bytes() -> usize {
    1
}

fn default_history_capacity() -> usize {
    120
}

fn default_enable_actual_diff() -> bool {
    true
}

fn default_worker_name() -> String {
    "vrsc_xproxy".to_string()
}

fn default_password() -> String {
    "x".to_string()
}

fn default_network_refresh_secs() -> u64 {
    300
}

impl PoolConfig {
    pub fn endpoint(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    pub fn auth_user(&self) -> String {
        if self.worker_name.trim().is_empty() {
            self.wallet.clone()
        } else {
            format!("{}.{}", self.wallet, self.worker_name)
        }
    }
}

impl AppConfig {
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let raw = fs::read_to_string(path.as_ref())
            .map_err(|e| format!("Failed to read config file: {}", e))?;
        let cfg: AppConfig =
            toml::from_str(&raw).map_err(|e| format!("Invalid TOML config: {}", e))?;

        if cfg.pools.is_empty() {
            return Err("At least one [[pools]] entry is required.".to_string());
        }
        if cfg.proxy.mux_prefix_bytes == 0 || cfg.proxy.mux_prefix_bytes > 2 {
            return Err("proxy.mux_prefix_bytes must be 1 or 2.".to_string());
        }
        Ok(cfg)
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            api_url: String::new(),
            diff_api_url: String::new(),
            block_api_url: String::new(),
            refresh_secs: default_network_refresh_secs(),
        }
    }
}