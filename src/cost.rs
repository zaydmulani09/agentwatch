const ANTHROPIC_INPUT_COST_PER_1K: f64 = 0.003;
const ANTHROPIC_OUTPUT_COST_PER_1K: f64 = 0.015;

const OPENAI_INPUT_COST_PER_1K: f64 = 0.005;
const OPENAI_OUTPUT_COST_PER_1K: f64 = 0.015;

const GEMINI_INPUT_COST_PER_1K: f64 = 0.00125;
const GEMINI_OUTPUT_COST_PER_1K: f64 = 0.005;

#[derive(Debug, Clone)]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub model: String,
}

pub fn calculate_cost(
    input_tokens: i64,
    output_tokens: i64,
    input_per_1k: f64,
    output_per_1k: f64,
) -> f64 {
    let raw = (input_tokens as f64 / 1000.0) * input_per_1k
        + (output_tokens as f64 / 1000.0) * output_per_1k;
    (raw * 1_000_000.0).round() / 1_000_000.0
}

pub fn calculate_cost_with_config(
    input_tokens: i64,
    output_tokens: i64,
    agent: &str,
    config: &crate::config::Config,
) -> f64 {
    let ov = &config.cost_overrides;
    let (input_per_1k, output_per_1k) = match agent {
        "claude-code" => (
            ov.anthropic_input_per_1k.unwrap_or(ANTHROPIC_INPUT_COST_PER_1K),
            ov.anthropic_output_per_1k.unwrap_or(ANTHROPIC_OUTPUT_COST_PER_1K),
        ),
        "codex" => (
            ov.openai_input_per_1k.unwrap_or(OPENAI_INPUT_COST_PER_1K),
            ov.openai_output_per_1k.unwrap_or(OPENAI_OUTPUT_COST_PER_1K),
        ),
        "gemini-cli" => (
            ov.gemini_input_per_1k.unwrap_or(GEMINI_INPUT_COST_PER_1K),
            ov.gemini_output_per_1k.unwrap_or(GEMINI_OUTPUT_COST_PER_1K),
        ),
        _ => (ANTHROPIC_INPUT_COST_PER_1K, ANTHROPIC_OUTPUT_COST_PER_1K),
    };
    calculate_cost(input_tokens, output_tokens, input_per_1k, output_per_1k)
}

pub fn is_agent_tracked(agent: &str, config: &crate::config::Config) -> bool {
    config.track_agents.contains(&agent.to_string())
}

pub fn parse_anthropic_response(body: &[u8]) -> Option<TokenUsage> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let input_tokens = v["usage"]["input_tokens"].as_i64()?;
    let output_tokens = v["usage"]["output_tokens"].as_i64()?;
    let model = v["model"]
        .as_str()
        .unwrap_or("claude-unknown")
        .to_string();
    Some(TokenUsage {
        input_tokens,
        output_tokens,
        cost_usd: calculate_cost(
            input_tokens,
            output_tokens,
            ANTHROPIC_INPUT_COST_PER_1K,
            ANTHROPIC_OUTPUT_COST_PER_1K,
        ),
        model,
    })
}

pub fn parse_openai_response(body: &[u8]) -> Option<TokenUsage> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let input_tokens = v["usage"]["prompt_tokens"].as_i64()?;
    let output_tokens = v["usage"]["completion_tokens"].as_i64()?;
    let model = v["model"].as_str().unwrap_or("gpt-4o").to_string();
    Some(TokenUsage {
        input_tokens,
        output_tokens,
        cost_usd: calculate_cost(
            input_tokens,
            output_tokens,
            OPENAI_INPUT_COST_PER_1K,
            OPENAI_OUTPUT_COST_PER_1K,
        ),
        model,
    })
}

pub fn parse_gemini_response(body: &[u8]) -> Option<TokenUsage> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let input_tokens = v["usageMetadata"]["promptTokenCount"].as_i64()?;
    let output_tokens = v["usageMetadata"]["candidatesTokenCount"].as_i64()?;
    let model = v["modelVersion"]
        .as_str()
        .unwrap_or("gemini-1.5-pro")
        .to_string();
    Some(TokenUsage {
        input_tokens,
        output_tokens,
        cost_usd: calculate_cost(
            input_tokens,
            output_tokens,
            GEMINI_INPUT_COST_PER_1K,
            GEMINI_OUTPUT_COST_PER_1K,
        ),
        model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_cost() {
        let result = calculate_cost(1000, 500, 0.003, 0.015);
        assert!((result - 0.0105).abs() < 1e-9);
    }

    #[test]
    fn test_parse_anthropic_response() {
        let body = br#"{
            "id": "msg_01Xyfg123",
            "type": "message",
            "role": "assistant",
            "content": [{"type": "text", "text": "Hello!"}],
            "model": "claude-sonnet-4-5-20251001",
            "stop_reason": "end_turn",
            "usage": {
                "input_tokens": 1000,
                "output_tokens": 500
            }
        }"#;
        let usage = parse_anthropic_response(body).expect("should parse");
        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.output_tokens, 500);
        assert_eq!(usage.model, "claude-sonnet-4-5-20251001");
        // 1000/1000 * 0.003 + 500/1000 * 0.015 = 0.003 + 0.0075 = 0.0105
        assert!((usage.cost_usd - 0.0105).abs() < 1e-9);
    }

    #[test]
    fn test_parse_openai_response() {
        let body = br#"{
            "id": "chatcmpl-abc123",
            "object": "chat.completion",
            "model": "gpt-4o",
            "choices": [
                {"index": 0, "message": {"role": "assistant", "content": "Hello!"}, "finish_reason": "stop"}
            ],
            "usage": {
                "prompt_tokens": 800,
                "completion_tokens": 200,
                "total_tokens": 1000
            }
        }"#;
        let usage = parse_openai_response(body).expect("should parse");
        assert_eq!(usage.input_tokens, 800);
        assert_eq!(usage.output_tokens, 200);
        assert_eq!(usage.model, "gpt-4o");
        // 800/1000 * 0.005 + 200/1000 * 0.015 = 0.004 + 0.003 = 0.007
        assert!((usage.cost_usd - 0.007).abs() < 1e-9);
    }

    #[test]
    fn test_parse_gemini_response() {
        let body = br#"{
            "candidates": [
                {"content": {"parts": [{"text": "Hello!"}], "role": "model"}, "finishReason": "STOP"}
            ],
            "usageMetadata": {
                "promptTokenCount": 600,
                "candidatesTokenCount": 300,
                "totalTokenCount": 900
            },
            "modelVersion": "gemini-1.5-pro-001"
        }"#;
        let usage = parse_gemini_response(body).expect("should parse");
        assert_eq!(usage.input_tokens, 600);
        assert_eq!(usage.output_tokens, 300);
        assert_eq!(usage.model, "gemini-1.5-pro-001");
        // 600/1000 * 0.00125 + 300/1000 * 0.005 = 0.00075 + 0.0015 = 0.00225
        assert!((usage.cost_usd - 0.00225).abs() < 1e-9);
    }

    #[test]
    fn test_calculate_cost_with_config_default() {
        let config = crate::config::Config::default();
        let result = calculate_cost_with_config(1000, 500, "claude-code", &config);
        let expected = calculate_cost(1000, 500, ANTHROPIC_INPUT_COST_PER_1K, ANTHROPIC_OUTPUT_COST_PER_1K);
        assert!((result - expected).abs() < 1e-9);
    }

    #[test]
    fn test_calculate_cost_with_config_override() {
        let mut config = crate::config::Config::default();
        config.cost_overrides.anthropic_input_per_1k = Some(0.0001);
        config.cost_overrides.anthropic_output_per_1k = Some(0.0005);
        let result = calculate_cost_with_config(1000, 500, "claude-code", &config);
        let default_result = calculate_cost(1000, 500, ANTHROPIC_INPUT_COST_PER_1K, ANTHROPIC_OUTPUT_COST_PER_1K);
        assert!(result < default_result);
    }

    #[test]
    fn test_parse_invalid_json() {
        let garbage = b"not json at all }{][";
        assert!(parse_anthropic_response(garbage).is_none());
        assert!(parse_openai_response(garbage).is_none());
        assert!(parse_gemini_response(garbage).is_none());
    }
}

