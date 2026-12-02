//! Small developer tool: build an index for a vault and print what is in it.
//!
//! ```text
//! cargo run -p helio-core --example inspect -- ~/Notes
//! cargo run -p helio-core --example inspect -- ~/Notes "some query"
//! ```

use helio_core::search::SearchQuery;
use helio_core::{Index, IndexOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let root = args.next().unwrap_or_else(|| ".".to_string());
    let query = args.next();

    let started = std::time::Instant::now();
    let mut index = Index::open(&root, IndexOptions::default())?;
    let stats = index.sync(|p| {
        if p.total > 0 && p.done % 1000 == 0 {
            eprintln!("{:?}: {}/{}", p.stage, p.done, p.total);
        }
    })?;
    let elapsed = started.elapsed();

    let idx = index.stats()?;
    println!("vault        {}", index.vault().root().display());
    println!("notes        {}", idx.notes);
    println!(
        "parsed       {} ({} unchanged, {} deleted, {} renamed)",
        stats.notes_parsed, stats.notes_unchanged, stats.notes_deleted, stats.notes_renamed
    );
    println!(
        "links        {} ({} unresolved ghosts)",
        idx.links, idx.unresolved_links
    );
    println!(
        "blocks       {} across {} headings",
        idx.blocks, idx.headings
    );
    println!("tags         {}", idx.tags);
    println!(
        "index size   {:.1} MB",
        idx.db_bytes as f64 / (1024.0 * 1024.0)
    );
    println!("elapsed      {:.1} ms", elapsed.as_secs_f64() * 1000.0);

    if let Some(q) = query {
        println!("\nsearch {q:?}");
        let hits = index.search(&SearchQuery {
            text: q,
            limit: 20,
            tag: None,
            folder: None,
        })?;
        for hit in &hits {
            println!("  {:>8.3}  {}", hit.score, hit.path);
            println!("            {}", hit.snippet);
        }
        println!("{} hits", hits.len());
    } else {
        let ghosts = index.ghosts(10)?;
        if !ghosts.is_empty() {
            println!("\nghost links (create the note to resolve):");
            for (target, count) in ghosts {
                println!("  {count:>5}  [[{target}]]");
            }
        }
    }
    Ok(())
}
