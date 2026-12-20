//! Command-line interface: index | search | model | stats

use clap::{Arg, Command};
use crate::config::{db_path, model_dir};
use crate::db::Store;
use crate::embed::{Embedder, SharedEmbedder, download_model};
use crate::i18n::{format_location, format_via, set_lang, t};
use crate::indexer::{index_paths, normalize};
use crate::search::search;
use std::io::Write;
use std::path::PathBuf;

/// The shared model, loaded only if something actually needs an embedding.
fn load_embedder() -> Option<SharedEmbedder> {
    let shared = SharedEmbedder::global();
    shared.model_files_present().then_some(shared)
}

/// Run the CLI with `args` (including the program name). Returns the process exit code.
pub fn main(args: Vec<String>) -> i32 {
    // Pick the language before clap builds its localized help; stop scanning once a subcommand
    // or `--` begins so a search query like `--lang` cannot alter the language.
    let mut skip_next = false;
    for (i, a) in args.iter().enumerate().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if a == "--" {
            break;
        }
        if a == "--lang" {
            if let Some(v) = args.get(i + 1).filter(|v| matches!(v.as_str(), "en" | "tr")) {
                set_lang(v);
            }
            skip_next = true;
        } else if let Some(v) = a.strip_prefix("--lang=").filter(|v| matches!(*v, "en" | "tr")) {
            set_lang(v);
        } else if !a.starts_with('-') {
            break;
        }
    }
    let cmd = Command::new("seekr")
        .about(t("cli.description", &[]))
        .version(crate::VERSION)
        .subcommand_required(true)
        .arg(Arg::new("lang").long("lang").value_parser(["en", "tr"]).help(t("cli.help.lang", &[])))
        .subcommand(
            Command::new("index")
                .about(t("cli.help.index", &[]))
                .arg(Arg::new("paths").required(true).num_args(1..).value_parser(clap::value_parser!(PathBuf))),
        )
        .subcommand(
            Command::new("search")
                .about(t("cli.help.search", &[]))
                .arg(Arg::new("query").required(true))
                .arg(Arg::new("n").short('n').default_value("10").value_parser(clap::value_parser!(usize)).help(t("cli.help.limit", &[]))),
        )
        .subcommand(Command::new("model").about(t("cli.help.model", &[])))
        .subcommand(Command::new("stats").about(t("cli.help.stats", &[])));
    let m = cmd.get_matches_from(args);

    let code = match m.subcommand() {
        Some(("model", _)) => {
            let mut last = String::new();
            let r = download_model(&model_dir(), &mut |name, done, total| {
                let line = format!("\r{name}: {} / {} MB", done >> 20, total >> 20);
                if line != last {
                    print!("{line}");
                    let _ = std::io::stdout().flush();
                    last = line;
                }
            });
            match r {
                Ok(()) => {
                    println!("\n{}", t("cli.model_ready", &[]));
                    0
                }
                Err(e) => {
                    eprintln!("\n{}", t("ui.error", &[("err", &e.to_string())]));
                    1
                }
            }
        }
        Some((cmd @ ("index" | "search" | "stats"), sub)) => run(cmd, sub),
        _ => 2,
    };
    code
}

fn run(cmd: &str, sub: &clap::ArgMatches) -> i32 {
    let mut store = match Store::open(db_path()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut emb = load_embedder();
    if emb.is_none() && matches!(cmd, "index" | "search") {
        eprintln!("{}", t("cli.no_model", &[]));
    }
    match cmd {
        "index" => {
            let roots: Vec<PathBuf> = sub.get_many::<PathBuf>("paths").unwrap().map(|p| normalize(p)).collect();
            let r = index_paths(
                &mut store,
                emb.as_mut().map(|e| e as &mut dyn Embedder),
                &roots,
                &mut |f, indexing| {
                    if indexing {
                        println!("→ {f}");
                    }
                },
                true,
                None,
            );
            println!(
                "{}",
                t(
                    "cli.index_report",
                    &[
                        ("added", &r.added.to_string()),
                        ("updated", &r.updated.to_string()),
                        ("removed", &r.removed.to_string()),
                        ("skipped", &r.skipped.to_string()),
                        ("errors", &r.errors.len().to_string()),
                    ]
                )
            );
            for (p, e) in &r.errors {
                eprintln!("  ! {p}: {e}");
            }
        }
        "search" => {
            let q: &String = sub.get_one("query").unwrap();
            let n = *sub.get_one::<usize>("n").unwrap();
            match search(&mut store, emb.as_mut().map(|e| e as &mut dyn Embedder), q, n) {
                Ok(hits) if hits.is_empty() => println!("{}", t("cli.no_results", &[])),
                Ok(hits) => {
                    for (i, h) in hits.iter().enumerate() {
                        let loc = if h.location.is_empty() { String::new() } else { format!(" [{}]", format_location(&h.location)) };
                        println!("{}. {}{}  ({})\n   {}", i + 1, h.path, loc, format_via(&h.via), h.snippet);
                    }
                }
                Err(e) => {
                    eprintln!("{}", t("ui.error", &[("err", &e.to_string())]));
                    return 1;
                }
            }
        }
        _ => match store.stats() {
            Ok(s) => println!(
                "{}",
                t("cli.stats", &[("files", &s.files.to_string()), ("chunks", &s.chunks.to_string()), ("vectors", &s.vectors.to_string())])
            ),
            Err(e) => {
                eprintln!("{}", t("ui.error", &[("err", &e.to_string())]));
                return 1;
            }
        },
    }
    0
}
