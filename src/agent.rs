use axum::http::HeaderMap;
use ratatui::style::Color;

#[derive(Debug, Clone, PartialEq)]
pub enum Agent {
    ClaudeCode,
    Codex,
    GeminiCli,
    Unknown(String),
}

impl Agent {
    pub fn as_str(&self) -> &str {
        match self {
            Agent::ClaudeCode => "claude-code",
            Agent::Codex => "codex",
            Agent::GeminiCli => "gemini-cli",
            Agent::Unknown(_) => "unknown",
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::GeminiCli => "Gemini CLI",
            Agent::Unknown(_) => "Unknown",
        }
    }

    pub fn color(&self) -> Color {
        match self {
            Agent::ClaudeCode => Color::Cyan,
            Agent::Codex => Color::Green,
            Agent::GeminiCli => Color::Yellow,
            Agent::Unknown(_) => Color::White,
        }
    }
}

pub fn detect_agent(route: &str, headers: &HeaderMap, body: &[u8]) -> Agent {
    // 1. Gemini by route
    if route.starts_with("/v1beta/") || route.contains("generateContent") {
        return Agent::GeminiCli;
    }
    // 2. Codex by route
    if route == "/v1/chat/completions" {
        return Agent::Codex;
    }
    // 3. Claude route — check headers then body
    if route == "/v1/messages" {
        // 4. User-Agent header
        if let Some(ua) = headers.get("user-agent") {
            if let Ok(ua_str) = ua.to_str() {
                let lower = ua_str.to_lowercase();
                if lower.contains("claude-code")
                    || lower.contains("anthropic-code")
                    || lower.contains("claude")
                {
                    return Agent::ClaudeCode;
                }
            }
        }
        // 5. x-agent or x-client-name header
        for header_name in &["x-agent", "x-client-name"] {
            if let Some(val) = headers.get(*header_name) {
                if let Ok(val_str) = val.to_str() {
                    return agent_from_str(val_str);
                }
            }
        }
        // 6. Body contains "anthropic_version"
        let needle = b"anthropic_version";
        if body.windows(needle.len()).any(|w| w == needle) {
            return Agent::ClaudeCode;
        }
        // 7. Fallback — unidentified client on the Anthropic endpoint
        return Agent::Unknown("anthropic".to_string());
    }
    Agent::Unknown(String::new())
}

pub fn agent_from_str(s: &str) -> Agent {
    match s {
        "claude-code" => Agent::ClaudeCode,
        "codex" => Agent::Codex,
        "gemini-cli" => Agent::GeminiCli,
        other => Agent::Unknown(other.to_string()),
    }
}

pub fn all_agents() -> Vec<Agent> {
    vec![Agent::ClaudeCode, Agent::Codex, Agent::GeminiCli]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_headers() -> HeaderMap {
        HeaderMap::new()
    }

    #[test]
    fn test_detect_gemini_by_route() {
        let agent = detect_agent(
            "/v1beta/models/gemini-pro/generateContent",
            &empty_headers(),
            b"",
        );
        assert_eq!(agent, Agent::GeminiCli);
    }

    #[test]
    fn test_detect_codex_by_route() {
        let agent = detect_agent("/v1/chat/completions", &empty_headers(), b"");
        assert_eq!(agent, Agent::Codex);
    }

    #[test]
    fn test_detect_claude_by_header() {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", "claude-code/1.0".parse().unwrap());
        let agent = detect_agent("/v1/messages", &headers, b"");
        assert_eq!(agent, Agent::ClaudeCode);
    }

    #[test]
    fn test_detect_claude_by_body() {
        let body = br#"{"model":"claude-3","anthropic_version":"2023-06-01","messages":[]}"#;
        let agent = detect_agent("/v1/messages", &empty_headers(), body);
        assert_eq!(agent, Agent::ClaudeCode);
    }

    #[test]
    fn test_detect_unknown_fallback() {
        let agent = detect_agent("/v1/messages", &empty_headers(), b"");
        assert!(matches!(agent, Agent::Unknown(_)));
    }

    #[test]
    fn test_agent_as_str() {
        assert_eq!(Agent::ClaudeCode.as_str(), "claude-code");
        assert_eq!(Agent::Codex.as_str(), "codex");
        assert_eq!(Agent::GeminiCli.as_str(), "gemini-cli");
        assert_eq!(Agent::Unknown("foo".to_string()).as_str(), "unknown");
    }

    #[test]
    fn test_agent_from_str_roundtrip() {
        for agent in all_agents() {
            assert_eq!(agent_from_str(agent.as_str()), agent);
        }
    }
}

