use anyhow::{Context, Result};
use rusqlite::{params, Connection};

pub struct Session {
    pub id: String,
    pub agent: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub total_input_tokens: i64,
    pub total_output_tokens: i64,
    pub total_cost_usd: f64,
}

pub struct Request {
    pub id: String,
    pub session_id: String,
    pub agent: String,
    pub model: String,
    pub timestamp: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
}

#[allow(dead_code)]
pub struct DailyTotal {
    pub date: String,
    pub agent: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
}

pub(crate) fn run_migrations(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY,
            agent TEXT NOT NULL,
            started_at INTEGER NOT NULL,
            ended_at INTEGER,
            total_input_tokens INTEGER NOT NULL DEFAULT 0,
            total_output_tokens INTEGER NOT NULL DEFAULT 0,
            total_cost_usd REAL NOT NULL DEFAULT 0.0
        );
        CREATE TABLE IF NOT EXISTS requests (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            agent TEXT NOT NULL,
            model TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            input_tokens INTEGER NOT NULL DEFAULT 0,
            output_tokens INTEGER NOT NULL DEFAULT 0,
            cost_usd REAL NOT NULL DEFAULT 0.0,
            FOREIGN KEY (session_id) REFERENCES sessions(id)
        );
        CREATE TABLE IF NOT EXISTS daily_totals (
            date TEXT PRIMARY KEY,
            agent TEXT NOT NULL DEFAULT 'all',
            input_tokens INTEGER NOT NULL DEFAULT 0,
            output_tokens INTEGER NOT NULL DEFAULT 0,
            cost_usd REAL NOT NULL DEFAULT 0.0
        );",
    )
    .context("failed to run migrations")
}

pub fn init_db() -> Result<Connection> {
    let home = dirs::home_dir().context("could not resolve home directory")?;
    let dir = home.join(".agentwatch");
    std::fs::create_dir_all(&dir).context("failed to create ~/.agentwatch")?;
    let path = dir.join("agentwatch.db");
    let conn = Connection::open(&path)
        .with_context(|| format!("failed to open database at {}", path.display()))?;
    run_migrations(&conn)?;
    Ok(conn)
}

pub fn insert_session(conn: &Connection, session: &Session) -> Result<()> {
    conn.execute(
        "INSERT INTO sessions (id, agent, started_at, ended_at, total_input_tokens, total_output_tokens, total_cost_usd)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            session.id,
            session.agent,
            session.started_at,
            session.ended_at,
            session.total_input_tokens,
            session.total_output_tokens,
            session.total_cost_usd,
        ],
    )
    .context("failed to insert session")?;
    Ok(())
}

pub fn update_session_totals(
    conn: &Connection,
    session_id: &str,
    input: i64,
    output: i64,
    cost: f64,
) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET total_input_tokens = total_input_tokens + ?1,
                             total_output_tokens = total_output_tokens + ?2,
                             total_cost_usd = total_cost_usd + ?3
         WHERE id = ?4",
        params![input, output, cost, session_id],
    )
    .context("failed to update session totals")?;
    Ok(())
}

pub fn insert_request(conn: &Connection, req: &Request) -> Result<()> {
    conn.execute(
        "INSERT INTO requests (id, session_id, agent, model, timestamp, input_tokens, output_tokens, cost_usd)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            req.id,
            req.session_id,
            req.agent,
            req.model,
            req.timestamp,
            req.input_tokens,
            req.output_tokens,
            req.cost_usd,
        ],
    )
    .context("failed to insert request")?;
    Ok(())
}

pub fn upsert_daily_total(
    conn: &Connection,
    date: &str,
    agent: &str,
    input: i64,
    output: i64,
    cost: f64,
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO daily_totals (date, agent, input_tokens, output_tokens, cost_usd)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![date, agent, input, output, cost],
    )
    .context("failed to upsert daily total")?;
    Ok(())
}

#[allow(dead_code)]
pub fn get_requests_for_session(conn: &Connection, session_id: &str) -> Result<Vec<Request>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, agent, model, timestamp, input_tokens, output_tokens, cost_usd
         FROM requests WHERE session_id = ?1 ORDER BY timestamp ASC",
    )?;
    let rows = stmt.query_map(params![session_id], |row| {
        Ok(Request {
            id: row.get(0)?,
            session_id: row.get(1)?,
            agent: row.get(2)?,
            model: row.get(3)?,
            timestamp: row.get(4)?,
            input_tokens: row.get(5)?,
            output_tokens: row.get(6)?,
            cost_usd: row.get(7)?,
        })
    })?;
    rows.map(|r| r.context("failed to read request row"))
        .collect()
}

pub fn get_daily_totals(conn: &Connection, days: u32) -> Result<Vec<DailyTotal>> {
    let mut stmt = conn.prepare(
        "SELECT date, agent, input_tokens, output_tokens, cost_usd
         FROM daily_totals
         ORDER BY date DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![days], |row| {
        Ok(DailyTotal {
            date: row.get(0)?,
            agent: row.get(1)?,
            input_tokens: row.get(2)?,
            output_tokens: row.get(3)?,
            cost_usd: row.get(4)?,
        })
    })?;
    rows.map(|r| r.context("failed to read daily_total row"))
        .collect()
}

#[allow(dead_code)]
pub fn get_session_by_id(conn: &Connection, session_id: &str) -> Result<Option<Session>> {
    let mut stmt = conn.prepare(
        "SELECT id, agent, started_at, ended_at, total_input_tokens, total_output_tokens, total_cost_usd
         FROM sessions WHERE id = ?1",
    )?;
    let mut rows = stmt.query_map(params![session_id], |row| {
        Ok(Session {
            id: row.get(0)?,
            agent: row.get(1)?,
            started_at: row.get(2)?,
            ended_at: row.get(3)?,
            total_input_tokens: row.get(4)?,
            total_output_tokens: row.get(5)?,
            total_cost_usd: row.get(6)?,
        })
    })?;
    rows.next()
        .transpose()
        .context("failed to read session row")
}

pub fn get_recent_sessions(conn: &Connection, limit: u32) -> Result<Vec<Session>> {
    let mut stmt = conn.prepare(
        "SELECT id, agent, started_at, ended_at, total_input_tokens, total_output_tokens, total_cost_usd
         FROM sessions ORDER BY started_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(Session {
            id: row.get(0)?,
            agent: row.get(1)?,
            started_at: row.get(2)?,
            ended_at: row.get(3)?,
            total_input_tokens: row.get(4)?,
            total_output_tokens: row.get(5)?,
            total_cost_usd: row.get(6)?,
        })
    })?;
    rows.map(|r| r.context("failed to read session row")).collect()
}

pub fn clear_all(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM requests;
         DELETE FROM daily_totals;
         DELETE FROM sessions;",
    )
    .context("failed to clear all tables")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory db");
        run_migrations(&conn).expect("migrations");
        conn
    }

    #[test]
    fn test_insert_and_get_session() {
        let conn = test_db();
        let session = Session {
            id: "sess-1".into(),
            agent: "claude-code".into(),
            started_at: 1_700_000_000,
            ended_at: None,
            total_input_tokens: 100,
            total_output_tokens: 200,
            total_cost_usd: 0.005,
        };
        insert_session(&conn, &session).unwrap();
        let got = get_session_by_id(&conn, "sess-1").unwrap().unwrap();
        assert_eq!(got.id, "sess-1");
        assert_eq!(got.agent, "claude-code");
        assert_eq!(got.total_input_tokens, 100);
        assert_eq!(got.total_output_tokens, 200);
        assert!((got.total_cost_usd - 0.005).abs() < 1e-9);
        assert!(got.ended_at.is_none());
    }

    #[test]
    fn test_insert_request() {
        let conn = test_db();
        let session = Session {
            id: "sess-2".into(),
            agent: "claude-code".into(),
            started_at: 1_700_000_000,
            ended_at: None,
            total_input_tokens: 0,
            total_output_tokens: 0,
            total_cost_usd: 0.0,
        };
        insert_session(&conn, &session).unwrap();
        let req = Request {
            id: "req-1".into(),
            session_id: "sess-2".into(),
            agent: "claude-code".into(),
            model: "claude-sonnet-4-5".into(),
            timestamp: 1_700_000_001,
            input_tokens: 50,
            output_tokens: 80,
            cost_usd: 0.002,
        };
        insert_request(&conn, &req).unwrap();
        let reqs = get_requests_for_session(&conn, "sess-2").unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].id, "req-1");
        assert_eq!(reqs[0].input_tokens, 50);
    }

    #[test]
    fn test_upsert_daily_total() {
        let conn = test_db();
        upsert_daily_total(&conn, "2024-01-15", "claude-code", 100, 200, 0.01).unwrap();
        upsert_daily_total(&conn, "2024-01-15", "claude-code", 999, 888, 9.99).unwrap();
        let totals = get_daily_totals(&conn, 10).unwrap();
        assert_eq!(totals.len(), 1);
        assert_eq!(totals[0].input_tokens, 999);
        assert_eq!(totals[0].output_tokens, 888);
        assert!((totals[0].cost_usd - 9.99).abs() < 1e-9);
    }

    #[test]
    fn test_get_recent_sessions() {
        let conn = test_db();
        for i in 0..3u32 {
            insert_session(
                &conn,
                &Session {
                    id: format!("sess-r{}", i),
                    agent: "claude-code".into(),
                    started_at: 1_700_000_000 + i as i64,
                    ended_at: None,
                    total_input_tokens: 0,
                    total_output_tokens: 0,
                    total_cost_usd: 0.0,
                },
            )
            .unwrap();
        }
        let sessions = get_recent_sessions(&conn, 2).unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(sessions[0].started_at > sessions[1].started_at);
    }

    #[test]
    fn test_clear_all() {
        let conn = test_db();
        let session = Session {
            id: "sess-3".into(),
            agent: "claude-code".into(),
            started_at: 1_700_000_000,
            ended_at: None,
            total_input_tokens: 0,
            total_output_tokens: 0,
            total_cost_usd: 0.0,
        };
        insert_session(&conn, &session).unwrap();
        upsert_daily_total(&conn, "2024-01-16", "claude-code", 1, 2, 0.001).unwrap();
        clear_all(&conn).unwrap();
        assert!(get_session_by_id(&conn, "sess-3").unwrap().is_none());
        let totals = get_daily_totals(&conn, 10).unwrap();
        assert!(totals.is_empty());
    }
}


