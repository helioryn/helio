//! The link graph, for the graph view.
//!
//! Two shapes are supported: the neighbourhood around one note (the useful
//! default) and the whole compendium capped by degree (an overview that stays
//! drawable at 50,000 notes).

use crate::error::Result;
use crate::index::Index;
use rusqlite::params;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct GraphNode {
    /// Negative ids are ghost nodes: a link target with no note behind it.
    pub id: i64,
    pub label: String,
    pub path: Option<String>,
    pub degree: u32,
    pub missing: bool,
}

#[derive(Debug, Clone)]
pub struct GraphEdge {
    pub source: i64,
    pub target: i64,
}

#[derive(Debug, Clone)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub focus: Option<i64>,
    pub truncated: bool,
}

impl Index {
    /// A neighbourhood (`focus_path` set, breadth-first up to `depth` hops) or
    /// the whole compendium (no focus), keeping the `limit` best-connected
    /// notes. Unresolved links from the focus appear as ghost nodes.
    pub fn graph(&self, focus_path: Option<&str>, depth: usize, limit: usize) -> Result<Graph> {
        let limit = limit.clamp(1, 500);
        let focus = match focus_path {
            Some(path) => self.note_by_path(path)?.map(|row| row.id),
            None => None,
        };

        let mut truncated = false;
        let ids: Vec<i64> = match focus {
            Some(start) => {
                let depth = depth.clamp(1, 3);
                let mut seen: HashSet<i64> = HashSet::new();
                seen.insert(start);
                let mut frontier = vec![start];
                'levels: for _ in 0..depth {
                    let mut next = Vec::new();
                    for id in &frontier {
                        for neighbour in self.neighbours(*id)? {
                            if seen.insert(neighbour) {
                                next.push(neighbour);
                                if seen.len() >= limit {
                                    truncated = true;
                                    break 'levels;
                                }
                            }
                        }
                    }
                    if next.is_empty() {
                        break;
                    }
                    frontier = next;
                }
                seen.into_iter().collect()
            }
            None => self.most_connected(limit)?,
        };

        if ids.is_empty() {
            return Ok(Graph {
                nodes: Vec::new(),
                edges: Vec::new(),
                focus,
                truncated,
            });
        }

        self.conn().execute_batch(
            "DROP TABLE IF EXISTS temp.graph_ids;
             CREATE TEMP TABLE graph_ids(id INTEGER PRIMARY KEY);",
        )?;
        {
            let mut insert = self
                .conn()
                .prepare("INSERT OR IGNORE INTO temp.graph_ids(id) VALUES (?1)")?;
            for id in &ids {
                insert.execute(params![id])?;
            }
        }

        let mut nodes: Vec<GraphNode> = {
            let mut stmt = self.conn().prepare(
                "SELECT n.id, n.path, n.title
                 FROM notes n JOIN temp.graph_ids g ON g.id = n.id
                 ORDER BY n.title_lc",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(GraphNode {
                    id: row.get(0)?,
                    label: row.get(2)?,
                    path: Some(row.get(1)?),
                    degree: 0,
                    missing: false,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let mut edges: Vec<GraphEdge> = {
            let mut stmt = self.conn().prepare(
                "SELECT DISTINCT l.note, l.dst
                 FROM links l
                 JOIN temp.graph_ids a ON a.id = l.note
                 JOIN temp.graph_ids b ON b.id = l.dst",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(GraphEdge {
                    source: row.get(0)?,
                    target: row.get(1)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        let _ = self
            .conn()
            .execute_batch("DROP TABLE IF EXISTS temp.graph_ids;");

        // Ghost links from the focus: `[[Something]]` with no note behind it.
        if let Some(focus_id) = focus {
            let mut ghost_id = -1i64;
            let mut stmt = self.conn().prepare(
                "SELECT target FROM links
                 WHERE note = ?1 AND dst IS NULL
                 GROUP BY target_lc ORDER BY target_lc LIMIT 30",
            )?;
            let rows = stmt.query_map(params![focus_id], |row| row.get::<_, String>(0))?;
            for row in rows {
                let label = row?;
                edges.push(GraphEdge {
                    source: focus_id,
                    target: ghost_id,
                });
                nodes.push(GraphNode {
                    id: ghost_id,
                    label,
                    path: None,
                    degree: 1,
                    missing: true,
                });
                ghost_id -= 1;
            }
        }

        let mut degrees: HashMap<i64, u32> = HashMap::new();
        for edge in &edges {
            *degrees.entry(edge.source).or_default() += 1;
            *degrees.entry(edge.target).or_default() += 1;
        }
        for node in &mut nodes {
            node.degree = degrees.get(&node.id).copied().unwrap_or(0);
        }

        Ok(Graph {
            nodes,
            edges,
            focus,
            truncated,
        })
    }

    fn neighbours(&self, id: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn().prepare(
            "SELECT dst FROM links WHERE note = ?1 AND dst IS NOT NULL
             UNION
             SELECT note FROM links WHERE dst = ?1",
        )?;
        let rows = stmt.query_map(params![id], |row| row.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn most_connected(&self, limit: usize) -> Result<Vec<i64>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, COUNT(*) AS degree FROM (
                 SELECT note AS id FROM links
                 UNION ALL
                 SELECT dst AS id FROM links WHERE dst IS NOT NULL
             )
             GROUP BY id ORDER BY degree DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}
