//! Deterministic generation of benchmark vaults and adversarial notes.
//!
//! The shape of the data matters more than the volume. Real vaults have a
//! long tail of tiny notes, a small number of hubs that absorb most links, a
//! handful of enormous notes, and a lot of Markdown syntax that is not prose.
//! Adversarial notes reproduce the structures that have crashed Obsidian.

use crate::rng::Rng;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub const MANIFEST_DIR: &str = ".helio-bench";
pub const MANIFEST_FILE: &str = "manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub seed: u64,
    pub notes: usize,
    pub files: usize,
    pub bytes: u64,
    pub links: u64,
    pub blocks: u64,
    pub words: u64,
    pub adversarial: Vec<AdversarialNote>,
    pub queries: Vec<QuerySpec>,
    pub generated_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdversarialNote {
    pub path: String,
    pub bytes: u64,
    pub blocks: u64,
    pub shape: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuerySpec {
    pub q: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct GenOptions {
    pub out: PathBuf,
    pub notes: usize,
    pub seed: u64,
    pub adversarial: bool,
    pub force: bool,
}

pub fn generate(options: &GenOptions) -> Result<Manifest, Box<dyn std::error::Error>> {
    let started = Instant::now();
    let out = &options.out;

    if out.exists() {
        let empty = fs::read_dir(out)?.next().is_none();
        if !empty {
            if !options.force {
                return Err(format!(
                    "{} already exists and is not empty; pass --force to regenerate",
                    out.display()
                )
                .into());
            }
            fs::remove_dir_all(out)?;
        }
    }
    fs::create_dir_all(out)?;

    let n = options.notes.max(1);
    let mut master = Rng::new(options.seed);

    // Titles, folders and the hub set are decided sequentially so that the
    // parallel writer cannot change the vault's contents.
    // 32 adjectives x 128 nouns is only 4,096 pairs, so a 50k vault needs a
    // disambiguating suffix. Titles stay stable for a given seed either way.
    let mut titles: Vec<String> = Vec::with_capacity(n);
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(n);
    for i in 0..n {
        let base = format!("{} {}", master.pick(ADJECTIVES), master.pick(NOUNS));
        let mut t = base.clone();
        let mut suffix = 2u32;
        while !used.insert(t.to_lowercase()) {
            t = format!("{base} {suffix}");
            suffix += 1;
        }
        let _ = i;
        titles.push(t);
    }

    let folder_count = (n / 120).clamp(1, 400);
    let top = [
        "Projects",
        "Areas",
        "Journal",
        "Notes",
        "Archive",
        "Reference",
    ];
    let mut folders: Vec<String> = Vec::with_capacity(folder_count);
    for i in 0..folder_count {
        let top = top[i % top.len()];
        let sub = master.pick(AREAS);
        folders.push(format!("{top}/{sub}"));
    }
    let mut dirs: std::collections::BTreeSet<String> = folders.iter().cloned().collect();
    dirs.insert("Inbox".to_string());

    let hub_count = (n / 100).clamp(1, 300);
    let hubs: Vec<String> = titles.iter().take(hub_count).cloned().collect();

    for dir in &dirs {
        fs::create_dir_all(out.join(dir))?;
    }
    let adversarial_dir = out.join("_adversarial");
    if options.adversarial {
        fs::create_dir_all(&adversarial_dir)?;
    }

    let paths: Vec<(String, usize, u64)> = (0..n)
        .map(|i| {
            let mut rng = Rng::new(options.seed ^ (i as u64).wrapping_mul(0x2545_F491_4F6C_DD1D));
            let dir = if rng.chance(8) {
                "Inbox".to_string()
            } else {
                folders[rng.below(folders.len())].clone()
            };
            let rel = format!("{dir}/{}.md", titles[i]);
            (rel, i, rng.next_u64())
        })
        .collect();

    let bytes = AtomicU64::new(0);
    let links = AtomicU64::new(0);
    let blocks = AtomicU64::new(0);
    let words = AtomicU64::new(0);

    paths
        .par_iter()
        .try_for_each(|(rel, i, local_seed)| -> Result<(), String> {
            let mut rng = Rng::new(*local_seed);
            let note = build_note(&mut rng, *i, &titles[*i], &hubs, &titles);
            let path = out.join(rel);
            let mut body = note.body;
            if rng.chance(2) {
                body = body.replace('\n', "\r\n");
            }
            fs::write(&path, body.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
            bytes.fetch_add(body.len() as u64, Ordering::Relaxed);
            links.fetch_add(note.links, Ordering::Relaxed);
            blocks.fetch_add(note.blocks, Ordering::Relaxed);
            words.fetch_add(note.words, Ordering::Relaxed);
            Ok(())
        })?;

    let mut adversarial = Vec::new();
    if options.adversarial {
        adversarial = build_adversarial(&adversarial_dir)?;
        for a in &adversarial {
            bytes.fetch_add(a.bytes, Ordering::Relaxed);
        }
    }

    let queries = build_queries(&titles);
    let mut files = n + adversarial.len();

    // A few deliberately non-note files, to prove attachments and config do
    // not slow down discovery.
    let attachments = adversarial_dir.join("attachments");
    fs::create_dir_all(&attachments)?;
    for i in 0..200 {
        fs::write(
            attachments.join(format!("image-{i}.png")),
            b"\x89PNG\r\n\x1a\n",
        )?;
        files += 1;
    }
    fs::create_dir_all(out.join(".obsidian"))?;
    fs::write(
        out.join(".obsidian/workspace.json"),
        b"{\"layout\":\"generated\"}",
    )?;
    files += 1;

    let manifest = Manifest {
        version: 1,
        seed: options.seed,
        notes: n,
        files,
        bytes: bytes.load(Ordering::Relaxed),
        links: links.load(Ordering::Relaxed),
        blocks: blocks.load(Ordering::Relaxed),
        words: words.load(Ordering::Relaxed),
        adversarial,
        queries,
        generated_ms: started.elapsed().as_secs_f64() * 1000.0,
    };
    write_manifest(out, &manifest)?;
    Ok(manifest)
}

pub fn manifest_path(vault: &Path) -> PathBuf {
    vault.join(MANIFEST_DIR).join(MANIFEST_FILE)
}

pub fn read_manifest(vault: &Path) -> Result<Manifest, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(manifest_path(vault))?;
    Ok(serde_json::from_str(&text)?)
}

fn write_manifest(vault: &Path, manifest: &Manifest) -> Result<(), Box<dyn std::error::Error>> {
    let dir = vault.join(MANIFEST_DIR);
    fs::create_dir_all(&dir)?;
    let mut f = fs::File::create(dir.join(MANIFEST_FILE))?;
    f.write_all(serde_json::to_string_pretty(manifest)?.as_bytes())?;
    Ok(())
}

struct Note {
    body: String,
    links: u64,
    blocks: u64,
    words: u64,
}

fn build_note(
    rng: &mut Rng,
    index: usize,
    title: &str,
    hubs: &[String],
    all_titles: &[String],
) -> Note {
    // Median note ~1.5 KB, a long tail to ~20 KB, matching a real personal
    // vault rather than a corpus of essays.
    let size_class = rng.below(100);
    let paragraphs = if size_class < 60 {
        rng.range(2, 6)
    } else if size_class < 90 {
        rng.range(6, 14)
    } else if size_class < 98 {
        rng.range(14, 32)
    } else {
        rng.range(50, 110)
    };

    let mut out = String::with_capacity(paragraphs * 400 + 256);
    let mut links = 0u64;
    let mut blocks = 0u64;
    let mut words = 0u64;

    if rng.chance(30) {
        out.push_str("---\n");
        out.push_str(&format!("title: {title}\n"));
        if rng.chance(40) {
            let aliases: Vec<&str> = (0..rng.range(1, 3)).map(|_| rng.pick(ADJECTIVES)).collect();
            out.push_str(&format!("aliases: [{}]\n", aliases.join(", ")));
        }
        let tags: Vec<&str> = (0..rng.range(1, 4)).map(|_| rng.pick(TAGS)).collect();
        out.push_str(&format!("tags: [{}]\n", tags.join(", ")));
        out.push_str("created: 2026-11-23\n---\n\n");
    }

    if rng.chance(80) {
        out.push_str(&format!("# {title}\n\n"));
        blocks += 1;
    }

    for p in 0..paragraphs {
        if p > 0 && p % rng.range(5, 12) == 0 {
            out.push_str(&format!(
                "{} {}\n\n",
                "#".repeat(rng.range(2, 5)),
                title_words(rng)
            ));
            blocks += 1;
        }

        let roll = rng.below(100);
        if roll < 10 {
            // List.
            let items = rng.range(3, 9);
            for _ in 0..items {
                out.push_str("- ");
                let words = rng.range(3, 9);
                out.push_str(&sentence(rng, words));
                if rng.chance(20) {
                    out.push_str(" [[");
                    out.push_str(&link_target(rng, hubs, all_titles));
                    out.push_str("]]");
                    links += 1;
                }
                out.push('\n');
                blocks += 1;
            }
            out.push('\n');
        } else if roll < 14 {
            // Fenced code.
            out.push_str("```rust\n");
            for _ in 0..rng.range(2, 5) {
                out.push_str("let ");
                out.push_str(rng.pick(NOUNS));
                out.push_str(" = compute();\n");
            }
            out.push_str("```\n\n");
            blocks += 1;
        } else if roll < 17 {
            // Table.
            out.push_str("| Key | Value |\n|---|---|\n");
            for _ in 0..rng.range(2, 6) {
                out.push_str(&format!(
                    "| {} | {} |\n",
                    rng.pick(NOUNS),
                    rng.range(1, 999)
                ));
                blocks += 1;
            }
            out.push('\n');
        } else if roll < 20 {
            out.push_str("> ");
            let n = rng.range(6, 14);
            out.push_str(&sentence(rng, n));
            out.push_str("\n\n");
            blocks += 1;
        } else if roll < 24 {
            // Embed.
            out.push_str("![[");
            out.push_str(rng.pick(IMAGES));
            out.push_str("]]\n\n");
            links += 1;
            blocks += 1;
        } else {
            let sentences = rng.range(2, 5);
            for s in 0..sentences {
                let n = rng.range(5, 16);
                let text = sentence(rng, n);
                words += text.split_whitespace().count() as u64;
                out.push_str(&text);
                if rng.chance(35) && s == 0 {
                    out.push_str(&format!(" [[{}]]", link_target(rng, hubs, all_titles)));
                    links += 1;
                }
                if rng.chance(4) {
                    out.push_str(&format!(
                        " [[{}|alias]]",
                        link_target(rng, hubs, all_titles)
                    ));
                    links += 1;
                }
                out.push(' ');
            }
            out.push_str("\n\n");
            blocks += 1;
        }

        // Inline tags.
        if rng.chance(15) {
            out.push_str(&format!("#{} #{} ", rng.pick(TAGS), rng.pick(TAGS)));
        }
    }

    // Planted rare terms and phrases make the query set predictable.
    if index % 331 == 0 {
        out.push_str(&format!(
            "\nThe {} appeared again.\n",
            RARITIES[index / 331 % RARITIES.len()]
        ));
    }
    if index % 997 == 0 {
        let phrase = PHRASES[(index / 997) % PHRASES.len()];
        out.push_str(&format!("\n{phrase}\n"));
    }

    words += out.split_whitespace().count() as u64;
    Note {
        body: out,
        links,
        blocks,
        words,
    }
}

fn title_words(rng: &mut Rng) -> String {
    format!("{} {}", rng.pick(ADJECTIVES), rng.pick(NOUNS))
}

fn sentence(rng: &mut Rng, n: usize) -> String {
    let mut s = String::with_capacity(n * 8);
    for i in 0..n {
        if i > 0 {
            s.push(' ');
        }
        let word = if rng.chance(38) {
            rng.pick(CONNECTORS).to_string()
        } else if rng.chance(70) {
            rng.pick(NOUNS).to_string()
        } else if rng.chance(55) {
            rng.pick(ADJECTIVES).to_string()
        } else {
            rng.pick(VERBS).to_string()
        };
        if i == 0 {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                s.extend(first.to_uppercase());
                s.push_str(chars.as_str());
            }
        } else {
            s.push_str(&word);
        }
    }
    s.push('.');
    s
}

fn link_target(rng: &mut Rng, hubs: &[String], all: &[String]) -> String {
    if rng.chance(8) {
        // Ghost links are normal in a real vault.
        format!("Missing {}", rng.pick(NOUNS))
    } else if rng.chance(70) {
        rng.pick(hubs)
    } else {
        rng.pick(all)
    }
}

fn build_queries(titles: &[String]) -> Vec<QuerySpec> {
    let mut queries = Vec::new();
    for word in ["note", "project", "journal", "archive"] {
        queries.push(QuerySpec {
            q: word.to_string(),
            kind: "common".into(),
        });
    }
    for word in RARITIES.iter().take(4) {
        queries.push(QuerySpec {
            q: word.to_string(),
            kind: "rare".into(),
        });
    }
    for phrase in PHRASES.iter().take(4) {
        let bigram: Vec<&str> = phrase.split_whitespace().take(2).collect();
        queries.push(QuerySpec {
            q: format!("\"{}\"", bigram.join(" ")),
            kind: "phrase".into(),
        });
    }
    for prefix in ["arch", "quar", "harb", "tida"] {
        queries.push(QuerySpec {
            q: format!("{prefix}*"),
            kind: "prefix".into(),
        });
    }
    // A title that certainly exists, to measure title-boosted lookup.
    if let Some(t) = titles.first() {
        queries.push(QuerySpec {
            q: t.clone(),
            kind: "title".into(),
        });
    }
    queries
}

fn build_adversarial(dir: &Path) -> Result<Vec<AdversarialNote>, Box<dyn std::error::Error>> {
    let mut out = Vec::new();
    let mut push =
        |name: &str, shape: &str, body: String| -> Result<(), Box<dyn std::error::Error>> {
            let rel = format!("_adversarial/{name}");
            fs::write(dir.join(name), body.as_bytes())?;
            out.push(AdversarialNote {
                path: rel,
                bytes: body.len() as u64,
                blocks: body.matches("\n\n").count() as u64 + 1,
                shape: shape.to_string(),
            });
            Ok(())
        };

    // 100k list items: the shape that produces 100k blocks from one file.
    let mut big_blocks = String::with_capacity(4 * 1024 * 1024);
    let mut rng = Rng::new(11);
    for i in 0..100_000 {
        big_blocks.push_str(&format!(
            "- item {i} {} {}\n",
            rng.pick(NOUNS),
            rng.pick(VERBS)
        ));
    }
    push("100k-blocks.md", "100k-block list", big_blocks)?;

    // 20 MiB note: mixed prose, lists and links.
    let mut big = String::with_capacity(21 * 1024 * 1024);
    let mut rng = Rng::new(12);
    while big.len() < 20 * 1024 * 1024 {
        let words = rng.range(8, 24);
        big.push_str(&sentence(&mut rng, words));
        big.push('\n');
        if big.len() % 5 == 0 {
            big.push_str("- bullet with [[");
            big.push_str(rng.pick(NOUNS));
            big.push_str("]]\n");
        }
        big.push('\n');
    }
    push("20mb-note.md", "20 MiB mixed", big)?;

    // 5,000 links in one note.
    let mut links = String::with_capacity(200 * 1024);
    for i in 0..5_000 {
        links.push_str(&format!(
            "- link {} [[{} {}]] and ![[image-{}.png]]\n",
            i,
            rng.pick(ADJECTIVES),
            rng.pick(NOUNS),
            i % 200
        ));
    }
    push("5k-links.md", "5k links", links)?;

    // The Obsidian crash shape: tens of thousands of list items *and* links.
    let mut structural = String::with_capacity(4 * 1024 * 1024);
    for _ in 0..50_000 {
        let text = sentence(&mut rng, 6);
        structural.push_str(&format!("- {} [[{}]]\n", text, rng.pick(NOUNS)));
    }
    push(
        "structural-50k-items.md",
        "50k items + 5k links",
        structural,
    )?;

    // Unicode, CRLF, empty, single huge line, deep folders.
    push(
        "unicode.md",
        "unicode",
        "# Ünïcode ノート\n\nÇa va? 日本語のテキスト。 Ελληνικά. Emoji 🙂 and #tag-ü.\n\n[[Füße]]\n".into(),
    )?;
    push(
        "crlf.md",
        "CRLF",
        "# CRLF\r\n\r\nline one\r\nline two with [[Link]]\r\n".into(),
    )?;
    push("empty.md", "empty", String::new())?;

    let mut huge_line = String::with_capacity(5 * 1024 * 1024);
    while huge_line.len() < 5 * 1024 * 1024 {
        huge_line.push_str("word ");
    }
    push("one-5mb-line.md", "single 5 MiB line", huge_line)?;

    let deep: String = (0..20).map(|i| format!("level{i}/")).collect();
    let deep_dir = dir.join(format!("{deep}leaf"));
    fs::create_dir_all(&deep_dir)?;
    fs::write(deep_dir.join("leaf.md"), "# Deep\n\nFound me.\n")?;
    out.push(AdversarialNote {
        path: format!("_adversarial/{deep}leaf/leaf.md"),
        bytes: 20,
        blocks: 2,
        shape: "20-deep folders".into(),
    });

    Ok(out)
}

const CONNECTORS: &[&str] = &[
    "the", "a", "and", "with", "for", "from", "this", "that", "into", "over", "under", "after",
    "before", "when", "where", "because", "while", "without", "about", "against", "between",
    "through", "during", "until", "above",
];

const ADJECTIVES: &[&str] = &[
    "quiet", "northern", "tidal", "amber", "hollow", "copper", "silent", "distant", "nimble",
    "tired", "bright", "hidden", "frozen", "patient", "restless", "salt", "young", "iron",
    "velvet", "rapid", "gentle", "crooked", "paper", "wild", "lunar", "solar", "urban", "coastal",
    "alpine", "dusty", "clean", "narrow",
];

const NOUNS: &[&str] = &[
    "harbor",
    "ledger",
    "garden",
    "signal",
    "valley",
    "engine",
    "archive",
    "circuit",
    "meadow",
    "lantern",
    "compass",
    "kettle",
    "windowsill",
    "river",
    "orchard",
    "anchor",
    "notebook",
    "granite",
    "library",
    "bridge",
    "tunnel",
    "island",
    "forest",
    "machine",
    "market",
    "station",
    "tower",
    "cabin",
    "field",
    "path",
    "shore",
    "quarry",
    "harvest",
    "beacon",
    "atlas",
    "cipher",
    "fragment",
    "session",
    "pattern",
    "threshold",
    "thresholds",
    "meeting",
    "decision",
    "review",
    "retro",
    "roadmap",
    "budget",
    "schedule",
    "draft",
    "summary",
    "question",
    "answer",
    "theory",
    "practice",
    "system",
    "process",
    "context",
    "detail",
    "sketch",
    "brief",
    "essay",
    "letter",
    "entry",
    "log",
    "index",
    "glossary",
    "table",
    "list",
    "map",
    "chart",
    "diagram",
    "figure",
    "note",
    "notes",
    "project",
    "projects",
    "journal",
    "archive",
    "meeting",
    "code",
    "build",
    "release",
    "version",
    "branch",
    "commit",
    "patch",
    "issue",
    "symptom",
    "fix",
    "cause",
    "effect",
    "signal",
    "noise",
    "margin",
    "baseline",
];

const VERBS: &[&str] = &[
    "records", "tracks", "opens", "closes", "measures", "compares", "collects", "divides",
    "returns", "follows", "reports", "repeats", "arrives", "waits", "falls", "rises", "carries",
    "finds", "keeps", "changes", "moves", "holds", "builds", "breaks", "sorts", "merges", "splits",
    "reads", "writes", "checks", "sends", "receives",
];

const TAGS: &[&str] = &[
    "project",
    "project/alpha",
    "project/beta",
    "area/health",
    "area/finance",
    "meeting",
    "meeting/notes",
    "research",
    "reading",
    "idea",
    "todo",
    "someday",
    "reference",
    "journal",
    "weekly",
    "monthly",
    "inbox",
    "archive",
    "draft",
    "published",
    "private",
    "shared",
    "question",
    "decision",
    "recipe",
    "travel",
    "code/rust",
    "code/ts",
    "code/python",
    "design",
    "ops",
    "security",
    "home",
    "garden",
    "music",
    "film",
    "book",
    "paper",
    "talk",
    "conference",
];

const AREAS: &[&str] = &[
    "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta", "Iota", "Kappa",
    "Lambda", "Mu", "Nu", "Xi", "Omicron", "Pi",
];

const IMAGES: &[&str] = &[
    "image-1.png",
    "image-2.png",
    "image-3.png",
    "diagram.png",
    "photo-2026.jpg",
];

const RARITIES: &[&str] = &[
    "quartzite",
    "marmot",
    "seltzer",
    "hibiscus",
    "obelisk",
    "pergola",
    "wanderlust",
    "cormorant",
    "tinderbox",
    "gossamer",
];

const PHRASES: &[&str] = &[
    "The quartzite ledger records every decision.",
    "A harbor manifest lists each arriving crate.",
    "The tidal gauge disagrees with the almanac.",
    "Our pergola frame needs another coat.",
    "The marmot sledge is missing a bolt.",
    "A cormorant settled on the beacon rail.",
    "The obelisk shadow marks the solstice.",
    "Seltzer and hibiscus for the long table.",
];
