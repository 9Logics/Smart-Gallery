pub mod schema;
pub mod models;
pub mod queries;
pub mod dates;

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;
use anyhow::Result;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use regex::Regex;
use rusqlite::functions::FunctionFlags;
use rusqlite::Connection;

pub type DbPool = Pool<SqliteConnectionManager>;

fn word_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b\w+\b").unwrap())
}

/// Ratcliff/Obershelp sequence similarity ratio matching Python's `difflib.SequenceMatcher.ratio()`.
fn sequence_matcher_ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }

    fn longest_match(a: &[char], b: &[char]) -> (usize, usize, usize) {
        let mut best_i = 0;
        let mut best_j = 0;
        let mut best_len = 0;
        let mut dp = vec![0usize; b.len() + 1];

        for i in 0..a.len() {
            for j in (0..b.len()).rev() {
                if a[i] == b[j] {
                    dp[j + 1] = dp[j] + 1;
                    if dp[j + 1] > best_len {
                        best_len = dp[j + 1];
                        best_i = i + 1 - best_len;
                        best_j = j + 1 - best_len;
                    }
                } else {
                    dp[j + 1] = 0;
                }
            }
        }
        (best_i, best_j, best_len)
    }

    fn matching_blocks_len(a: &[char], b: &[char]) -> usize {
        if a.is_empty() || b.is_empty() {
            return 0;
        }
        let (i, j, k) = longest_match(a, b);
        if k == 0 {
            return 0;
        }
        k + matching_blocks_len(&a[..i], &b[..j]) + matching_blocks_len(&a[i + k..], &b[j + k..])
    }

    let matches = matching_blocks_len(a, b);
    (2.0 * matches as f64) / (total as f64)
}

pub fn fuzzy_match_str(query: &str, target: &str) -> bool {
    if query.is_empty() || target.is_empty() {
        return false;
    }
    let q = query.to_lowercase();
    let t = target.to_lowercase();

    if t.contains(&q) {
        return true;
    }

    // Subsequence check (query without spaces inside target)
    let mut t_iter = t.chars();
    let is_subseq = q
        .chars()
        .filter(|c| *c != ' ')
        .all(|qc| t_iter.any(|tc| tc == qc));
    if is_subseq {
        return true;
    }

    let q_chars: Vec<char> = q.chars().collect();
    let t_chars: Vec<char> = t.chars().collect();
    sequence_matcher_ratio(&q_chars, &t_chars) > 0.65
}

pub fn tag_match_str(query: &str, target: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() || target.is_empty() {
        return false;
    }
    let t = target.to_lowercase();
    let re = word_regex();

    if t.starts_with('[') {
        if let Ok(tags) = serde_json::from_str::<Vec<String>>(&t) {
            for tag in tags {
                if q == tag {
                    return true;
                }
                for m in re.find_iter(&tag) {
                    if m.as_str() == q {
                        return true;
                    }
                }
            }
            return false;
        }
    }

    let words: HashSet<&str> = re.find_iter(&t).map(|m| m.as_str()).collect();
    words.contains(q.as_str())
}

pub fn register_sqlite_functions(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("
        PRAGMA busy_timeout = 30000;
        PRAGMA foreign_keys = ON;
        PRAGMA synchronous = NORMAL;
    ")?;

    conn.create_scalar_function(
        "fuzzy_match",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let q = ctx.get::<Option<String>>(0)?;
            let t = ctx.get::<Option<String>>(1)?;
            match (q, t) {
                (Some(qv), Some(tv)) => Ok(if fuzzy_match_str(&qv, &tv) { 1i64 } else { 0i64 }),
                _ => Ok(0i64),
            }
        },
    )?;

    conn.create_scalar_function(
        "tag_match",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let q = ctx.get::<Option<String>>(0)?;
            let t = ctx.get::<Option<String>>(1)?;
            match (q, t) {
                (Some(qv), Some(tv)) => Ok(if tag_match_str(&qv, &tv) { 1i64 } else { 0i64 }),
                _ => Ok(0i64),
            }
        },
    )?;

    Ok(())
}

pub fn create_pool(db_path: &Path) -> Result<DbPool> {
    let manager = SqliteConnectionManager::file(db_path)
        .with_init(|conn| register_sqlite_functions(conn));
    let pool = Pool::builder()
        .max_size(16)
        .build(manager)?;

    let conn = pool.get()?;
    schema::init_db(&conn)?;

    Ok(pool)
}
