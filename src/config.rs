pub use config::Config;
pub use once_cell::sync::OnceCell;
use std::error::Error;
use std::net::{IpAddr, Ipv4Addr};

static GLOBAL_CONFIG: OnceCell<Config> = OnceCell::new();

pub fn init_global_config() -> Result<(), Box<dyn Error>> {
    let config = Config::builder()
        .add_source(config::File::with_name("config.toml"))
        .build()?;
    GLOBAL_CONFIG
        .set(config)
        .map_err(|_| "Config already set")?;
    Ok(())
}

/// Non-fatal accessor for optional keys: None before init instead of exit.
pub fn try_global_config() -> Option<&'static Config> {
    GLOBAL_CONFIG.get()
}

pub fn get_global_config() -> &'static Config {
    GLOBAL_CONFIG.get().unwrap_or_else(|| {
        eprintln!("FATAL: Config not initialized - call init_global_config() first");
        std::process::exit(1);
    })
}

/// Load config for standalone binaries/utilities
pub fn load_config() -> Result<Config, Box<dyn Error>> {
    Config::builder()
        .add_source(config::File::with_name("config.toml"))
        .build()
        .map_err(|e| Box::new(e) as Box<dyn Error>)
}

/// Conventional PIVX data directory for the current platform, used as the
/// fallback when `paths.pivx_data_dir` is not set in config. A real deployment
/// should set it explicitly; this just mirrors PIVX Core's own default:
///   - Linux / other: `$HOME/.pivx`   (e.g. `/home/rustyblox/.pivx`, `/root/.pivx`)
///   - macOS:         `$HOME/Library/Application Support/PIVX`
///
/// Keyed off `$HOME` so it follows whichever user the process runs as. This
/// replaced hardcoded macOS-only paths that broke height resolution on Linux /
/// in containers (the copy failed -> silent repair fallback -> inflated balances).
pub fn default_pivx_data_dir() -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    if cfg!(target_os = "macos") {
        format!("{home}/Library/Application Support/PIVX")
    } else {
        format!("{home}/.pivx")
    }
}

/// Resolve the RocksDB path for the tools: the `DB_PATH` env var if set (a
/// documented per-invocation override), otherwise `paths.db_path` from config.toml.
/// The main binary reads `paths.db_path` directly and is unaffected by this.
pub fn get_db_path(config: &Config) -> Result<String, Box<dyn Error>> {
    if let Ok(p) = std::env::var("DB_PATH") {
        if !p.trim().is_empty() {
            return Ok(p);
        }
    }
    config
        .get_string("paths.db_path")
        .map_err(|e| format!("Missing paths.db_path in config: {e}").into())
}

/// Listen address from `server.host`. Missing or unparseable values stay on
/// loopback: they used to bind 0.0.0.0, putting /metrics and the un-rate-limited
/// API on the network after a typo. All interfaces needs an explicit "0.0.0.0".
pub fn bind_ip(host: Option<&str>) -> IpAddr {
    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    match host.map(str::trim) {
        None | Some("localhost") => LOOPBACK,
        Some(h) => h.parse().unwrap_or_else(|_| {
            tracing::error!(
                host = h,
                "bind address is not an IP address; listening on 127.0.0.1"
            );
            LOOPBACK
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::bind_ip;

    #[test]
    fn bind_ip_never_widens_a_bad_host() {
        for h in [
            None,
            Some("localhost"),
            Some(""),
            Some("300.0.0.1"),
            Some("example.com"),
        ] {
            assert_eq!(bind_ip(h).to_string(), "127.0.0.1", "{h:?}");
        }
        for h in ["0.0.0.0", "127.0.0.1", "10.0.0.5", "::1", "::"] {
            assert_eq!(bind_ip(Some(h)).to_string(), h);
        }
    }
}
