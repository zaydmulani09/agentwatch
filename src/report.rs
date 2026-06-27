use crate::db::DailyTotal;
use anyhow::Result;

const SEP: &str = "─────────────────────────────────────────────────────────────────";

fn fmt_tokens(n: i64) -> String {
    let s = n.abs().to_string();
    let len = s.len();
    let mut result = String::with_capacity(len + len / 3);
    for (i, c) in s.bytes().enumerate() {
        result.push(c as char);
        let remaining = len - i - 1;
        if remaining > 0 && remaining % 3 == 0 {
            result.push(',');
        }
    }
    if n < 0 { format!("-{}", result) } else { result }
}

fn fmt_cost(usd: f64) -> String {
    format!("${:.6}", usd)
}

fn agent_display(s: &str) -> &str {
    match s {
        "claude-code" => "Claude Code",
        "codex" => "Codex",
        "gemini-cli" => "Gemini CLI",
        "all" => "All agents",
        other => other,
    }
}

pub fn format_report_rows(totals: &[DailyTotal]) -> String {
    if totals.is_empty() {
        return "no data — run some queries through the proxy first\n".to_string();
    }

    let mut out = String::new();
    out.push_str(&format!(
        "{:<12}   {:<13}   {:>11}   {:>11}   {:>12}\n",
        "DATE", "AGENT", "INPUT TOK", "OUTPUT TOK", "COST"
    ));
    out.push_str(SEP);
    out.push('\n');

    let mut total_input = 0i64;
    let mut total_output = 0i64;
    let mut total_cost = 0.0f64;

    for row in totals {
        out.push_str(&format!(
            "{:<12}   {:<13}   {:>11}   {:>11}   {:>12}\n",
            row.date,
            agent_display(&row.agent),
            fmt_tokens(row.input_tokens),
            fmt_tokens(row.output_tokens),
            fmt_cost(row.cost_usd),
        ));
        total_input += row.input_tokens;
        total_output += row.output_tokens;
        total_cost += row.cost_usd;
    }

    out.push_str(SEP);
    out.push('\n');
    out.push_str(&format!(
        "{:<28}   {:>11}   {:>11}   {:>12}\n",
        "TOTAL",
        fmt_tokens(total_input),
        fmt_tokens(total_output),
        fmt_cost(total_cost),
    ));
    out.push_str(SEP);
    out.push('\n');

    out
}

pub fn format_report_json(totals: &[DailyTotal]) -> Result<String> {
    let arr: Vec<serde_json::Value> = totals
        .iter()
        .map(|d| {
            serde_json::json!({
                "date": d.date,
                "agent": d.agent,
                "input_tokens": d.input_tokens,
                "output_tokens": d.output_tokens,
                "cost_usd": d.cost_usd,
            })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&arr)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daily(date: &str, agent: &str, input: i64, output: i64, cost: f64) -> DailyTotal {
        DailyTotal {
            date: date.into(),
            agent: agent.into(),
            input_tokens: input,
            output_tokens: output,
            cost_usd: cost,
        }
    }

    #[test]
    fn test_format_report_rows_empty() {
        let out = format_report_rows(&[]);
        assert!(out.contains("no data"));
    }

    #[test]
    fn test_format_report_rows_one_row() {
        let totals = vec![daily("2026-07-11", "claude-code", 1_234, 567, 0.0123)];
        let out = format_report_rows(&totals);
        assert!(out.contains("2026-07-11"));
        assert!(out.contains("$0.012300"));
        assert!(out.contains("1,234"));
        assert!(out.contains("Claude Code"));
    }

    #[test]
    fn test_format_report_json() {
        let totals = vec![daily("2026-07-11", "claude-code", 1_234, 567, 0.0123)];
        let json = format_report_json(&totals).unwrap();
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0]["date"], "2026-07-11");
        assert_eq!(parsed[0]["agent"], "claude-code");
        assert_eq!(parsed[0]["input_tokens"], 1_234);
    }
}
