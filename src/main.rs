mod proxy;
mod db;
mod tui;
mod config;
mod agent;
mod cost;
mod report;

use clap::{Parser, Subcommand};
use chrono::{Local, TimeZone, Utc};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "agentwatch", version = "0.1.0")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the proxy and open the live dashboard
    Start,
    /// Print a spend report
    Report {
        /// Number of days to include (1–90)
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u32).range(1..=90))]
        days: u32,
        /// Output as JSON instead of a table
        #[arg(long)]
        json: bool,
    },
    /// Delete all agentwatch data
    Reset {
        /// Skip the confirmation prompt
        #[arg(long)]
        force: bool,
    },
    /// List recent sessions
    Sessions,
    /// Print the current config
    Config,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = config::load_config();
    let cli = Cli::parse();

    match cli.command {
        Commands::Start => {
            let conn = db::init_db()?;
            let (state, rx) = proxy::new_state(conn, cfg.clone());
            let port = cfg.port;

            let session_id = Uuid::new_v4().to_string();
            *state.session_id.lock().unwrap() = session_id.clone();

            {
                let session = db::Session {
                    id: session_id.clone(),
                    agent: "all".to_string(),
                    started_at: Utc::now().timestamp(),
                    ended_at: None,
                    total_input_tokens: 0,
                    total_output_tokens: 0,
                    total_cost_usd: 0.0,
                };
                let conn = state.db_conn.lock().unwrap();
                db::insert_session(&conn, &session)?;
            }

            let state_clone = state.clone();
            tokio::spawn(async move {
                if let Err(e) = proxy::start_proxy(state_clone, port).await {
                    eprintln!("proxy error: {e}");
                }
            });

            let tui_conn = db::init_db()?;
            tui::run_tui(rx, tui_conn, port).await?;
            println!("\nagentwatch: session ended.");
        }

        Commands::Report { days, json } => {
            let conn = db::init_db()?;
            let totals = db::get_daily_totals(&conn, days)?;

            if json {
                println!("{}", report::format_report_json(&totals)?);
            } else {
                println!("agentwatch — spend report");
                println!("─────────────────────────────────────────────────────────────────");
                println!("period: last {} day{}\n", days, if days == 1 { "" } else { "s" });
                print!("{}", report::format_report_rows(&totals));
            }
        }

        Commands::Reset { force } => {
            if !force {
                print!("  this will delete all agentwatch data. type 'yes' to confirm: ");
                use std::io::Write;
                std::io::stdout().flush()?;
                let mut input = String::new();
                std::io::stdin().read_line(&mut input)?;
                if input.trim() != "yes" {
                    println!("agentwatch: reset cancelled.");
                    return Ok(());
                }
            }
            let conn = db::init_db()?;
            db::clear_all(&conn)?;
            println!("agentwatch: all data cleared.");
        }

        Commands::Sessions => {
            let conn = db::init_db()?;
            let sessions = db::get_recent_sessions(&conn, 10)?;

            println!("agentwatch — recent sessions");
            println!("─────────────────────────────────────────────────────────────────");
            if sessions.is_empty() {
                println!("no sessions found — run 'agentwatch start' first");
                return Ok(());
            }
            println!("recent sessions (last {})\n", sessions.len());
            println!(
                "{:<36}   {:<12}   {:<17}   {:>12}",
                "ID", "AGENT", "STARTED", "COST"
            );
            println!("─────────────────────────────────────────────────────────────────");
            for s in &sessions {
                let started = Local
                    .timestamp_opt(s.started_at, 0)
                    .single()
                    .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "—".to_string());
                let id_short = if s.id.len() > 36 {
                    format!("{}...", &s.id[..33])
                } else {
                    s.id.clone()
                };
                println!(
                    "{:<36}   {:<12}   {:<17}   {:>12}",
                    id_short,
                    agent_display(&s.agent),
                    started,
                    format!("${:.6}", s.total_cost_usd),
                );
            }
            println!("─────────────────────────────────────────────────────────────────");
        }

        Commands::Config => {
            let path = config::config_path();
            println!("agentwatch — config ({})\n", path.display());
            println!("─────────────────────────────────────────────────────────────────");
            println!("{}", toml::to_string_pretty(&cfg)?);
            println!("─────────────────────────────────────────────────────────────────");
        }
    }
    Ok(())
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




