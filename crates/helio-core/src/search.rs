//! Full-text search over the FTS5 index.

use crate::error::Result;
use crate::index::Index;
use rusqlite::params;

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub limit: usize,
    /// Restrict to notes carrying this tag (with or without a leading `#`).
    pub tag: Option<String>,
    /// Restrict to notes under this vault-relative folder.
    pub folder: Option<String>,
}

impl SearchQuery {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            limit: 50,
            tag: None,
            folder: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub id: i64,
    pub path: String,
    pub title: String,
    /// Body excerpt with `<mark>`/`</mark>` around matched terms. Shells must
    /// escape the surrounding text before inserting the markup.
    pub snippet: String,
    /// BM25 score; lower is a better match, as SQLite returns it.
    pub score: f64,
}

impl Index {
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let expr = to_match_expr(&query.text);
        if expr.is_empty() {
            return Ok(Vec::new());
        }
        let limit = query.limit.clamp(1, 500) as i64;

        // Phase 1: score and rank *without* snippets. FTS5 must score every
        // match to order them, and computing a snippet per match is O(corpus)
        // for a common word. Ranking 50k rows is cheap; 50k snippets is not.
        // Snippet work is the cost centre: FTS5's snippet() rescans the matched
        // row. A 20 MB note with 50 hits would rescan 1 GB. Rank first (cheap),
        // and only snippet notes small enough for that to be a few microseconds;
        // large notes get their stored preview instead.
        let mut sql = String::from(
            "SELECT n.id, n.path, n.title,
                    CASE WHEN n.size <= 16384
                         THEN snippet(fts, 2, '<mark>', '</mark>', '…', 12)
                         ELSE n.preview END AS snip,
                    bm25(fts, 8.0, 3.0, 1.0) AS score
             FROM fts JOIN notes n ON n.id = fts.rowid
             WHERE fts MATCH ?1",
        );
        // Always bind the tag parameter so the statement shape never changes;
        // NULL means "any tag".
        sql.push_str(
            " AND (?3 IS NULL OR EXISTS (SELECT 1 FROM tags t WHERE t.note = fts.rowid AND t.tag_lc = ?3))",
        );
        sql.push_str(" AND (?4 IS NULL OR n.path_lc LIKE ?4 ESCAPE '\\')");
        sql.push_str(" ORDER BY score LIMIT ?2");

        let mut stmt = self.conn().prepare(&sql)?;
        let mut rows = stmt.query(params![expr, limit, tag_key(query), folder_key(query)])?;
        let mut hits: Vec<SearchHit> = Vec::with_capacity(limit as usize);
        while let Some(row) = rows.next()? {
            hits.push(SearchHit {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                snippet: row.get(3)?,
                score: row.get(4)?,
            });
        }
        Ok(hits)
    }
}

fn tag_key(query: &SearchQuery) -> Option<String> {
    query
        .tag
        .as_deref()
        .map(|t| t.trim().trim_start_matches('#').to_lowercase())
        .filter(|t| !t.is_empty())
}

fn folder_key(query: &SearchQuery) -> Option<String> {
    let folder = query
        .folder
        .as_deref()
        .map(|f| f.trim().trim_matches('/').to_lowercase())
        .filter(|f| !f.is_empty())?;
    let mut escaped = String::with_capacity(folder.len() + 2);
    for c in folder.chars() {
        if matches!(c, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    Some(format!("{escaped}/%"))
}

/// Converts arbitrary user input into a safe FTS5 `MATCH` expression.
///
/// Every term is quoted, so FTS operators, quotes and column filters in user
/// input are searched for literally instead of being executed. A trailing `*`
/// is preserved for prefix search; everything else is treated as a phrase.
pub fn to_match_expr(raw: &str) -> String {
    let terms = split_terms(raw);
    let mut parts = Vec::with_capacity(terms.len());
    for term in terms {
        let prefix = term.ends_with('*');
        let body = if prefix {
            &term[..term.len() - 1]
        } else {
            &term[..]
        };
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        let escaped = body.replace('"', "\"\"");
        if prefix {
            parts.push(format!("\"{escaped}\"*"));
        } else {
            parts.push(format!("\"{escaped}\""));
        }
    }
    parts.join(" AND ")
}

/// Splits on whitespace while keeping `"quoted phrases"` together.
fn split_terms(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for c in raw.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                if !in_quotes && !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                    cur.clear();
                }
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                    cur.clear();
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_terms_are_anded() {
        assert_eq!(to_match_expr("hello world"), "\"hello\" AND \"world\"");
    }

    #[test]
    fn phrases_and_prefixes_survive() {
        assert_eq!(
            to_match_expr("\"foo bar\" baz*"),
            "\"foo bar\" AND \"baz\"*"
        );
    }

    #[test]
    fn operators_are_neutralised() {
        // Unquoted FTS syntax must not reach the engine.
        assert_eq!(
            to_match_expr("a OR b NOT c"),
            "\"a\" AND \"OR\" AND \"b\" AND \"NOT\" AND \"c\""
        );
        assert_eq!(
            to_match_expr("title:secret NEAR(2)"),
            "\"title:secret\" AND \"NEAR(2)\""
        );
    }

    #[test]
    fn quotes_are_escaped() {
        assert_eq!(
            to_match_expr("\"he said \"\"hi\"\"\""),
            "\"he said\" AND \"hi\""
        );
    }

    #[test]
    fn empty_is_empty() {
        assert_eq!(to_match_expr("   "), "");
        assert_eq!(to_match_expr("\"\""), "");
        assert_eq!(to_match_expr("*"), "");
    }

    #[test]
    fn cjk_is_preserved() {
        assert_eq!(to_match_expr("笔记 検索"), "\"笔记\" AND \"検索\"");
    }
}
