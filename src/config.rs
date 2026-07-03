use anyhow::Result;

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Config {
    pub port: u16,
    pub track_agents: Vec<String>,
    pub cost_overrides: CostOverrides,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct CostOverrides {
    pub anthropic_input_per_1k: Option<f64>,
    pub anthropic_output_per_1k: Option<f64>,
    pub openai_input_per_1k: Option<f64>,
    pub openai_output_per_1k: Option<f64>,
    pub gemini_input_per_1k: Option<f64>,
    pub gemini_output_per_1k: Option<f64>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            port: 7878,
            track_agents: vec![
                "claude-code".to_string(),
                "codex".to_string(),
                "gemini-cli".to_string(),
            ],
            cost_overrides: CostOverrides::default(),
        }
    }
}

impl Default for CostOverrides {
    fn default() -> Self {
        CostOverrides {
            anthropic_input_per_1k: None,
            anthropic_output_per_1k: None,
            openai_input_per_1k: None,
            openai_output_per_1k: None,
            gemini_input_per_1k: None,
            gemini_output_per_1k: None,
        }
    }
}

pub fn config_path() -> std::path::PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(".agentwatch")
        .join("config.toml")
}

pub fn save_config(config: &Config) -> Result<()> {
    let path = config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let toml_str = toml::to_string_pretty(config)?;
    std::fs::write(&path, toml_str)?;
    Ok(())
}

pub fn load_config() -> Config {
    let path = config_path();
    if !path.exists() {
        let default = Config::default();
        let _ = save_config(&default);
        return default;
    }
    match std::fs::read_to_string(&path) {
        Err(e) => {
            tracing::warn!("failed to read config file: {}", e);
            Config::default()
        }
        Ok(contents) => match toml::from_str(&contents) {
            Ok(cfg) => cfg,
            Err(e) => {
                tracing::warn!("malformed config file, using defaults: {}", e);
                Config::default()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let cfg = Config::default();
        assert_eq!(cfg.port, 7878);
        assert_eq!(cfg.track_agents.len(), 3);
        assert!(cfg.track_agents.contains(&"claude-code".to_string()));
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let mut config = Config::default();
        config.port = 9999;

        let path = std::env::temp_dir()
            .join(format!("agentwatch_cfg_test_{}.toml", std::process::id()));

        let toml_str = toml::to_string_pretty(&config).unwrap();
        std::fs::write(&path, &toml_str).unwrap();

        let loaded: Config = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.port, 9999);
        assert_eq!(loaded.track_agents.len(), 3);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_is_agent_tracked() {
        let config = Config::default();
        assert!(crate::cost::is_agent_tracked("claude-code", &config));
        assert!(crate::cost::is_agent_tracked("codex", &config));
        assert!(!crate::cost::is_agent_tracked("unknown-agent", &config));
    }
}
