use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use claimcheck::check::{Project, Stats};
use claimcheck::config::Config;
use claimcheck::finding::{self, Finding, Rule, Severity};
use claimcheck::init::{InitOptions, init_project};
use claimcheck::normalize::is_cjk;
use claimcheck::registry::{Depth, Registry};
use claimcheck::{Error, collect_inputs, run};

#[derive(Parser)]
#[command(
    version,
    about = "Check that research documents are supported by the sources they cite"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check Markdown files or directories (default: [claimcheck] paths).
    Check(CheckArgs),
    /// Scaffold research.toml and references.jsonl from a BibTeX file and/or source text folder.
    Init(InitArgs),
    /// List the rules with their ids, default severities and descriptions.
    Rules,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Text,
    Jsonl,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    fn enabled(self) -> bool {
        color_enabled(
            self,
            io::stdout().is_terminal(),
            std::env::var_os("NO_COLOR").as_deref(),
            std::env::var_os("TERM").as_deref(),
        )
    }
}

fn color_enabled(
    choice: ColorChoice,
    is_tty: bool,
    no_color: Option<&OsStr>,
    term: Option<&OsStr>,
) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            is_tty && no_color.is_none_or(OsStr::is_empty) && term != Some(OsStr::new("dumb"))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum DepthArg {
    Metadata,
    Abstract,
    Method,
    Full,
    Artifact,
    Reproduced,
}

impl DepthArg {
    fn to_depth(self) -> Depth {
        match self {
            DepthArg::Metadata => Depth::Metadata,
            DepthArg::Abstract => Depth::Abstract,
            DepthArg::Method => Depth::Method,
            DepthArg::Full => Depth::Full,
            DepthArg::Artifact => Depth::Artifact,
            DepthArg::Reproduced => Depth::Reproduced,
        }
    }
}

#[derive(clap::Args)]
struct CheckArgs {
    /// Markdown files or directories.
    paths: Vec<PathBuf>,
    /// Path to research.toml (default: search upward from the working directory).
    #[arg(long)]
    config: Option<PathBuf>,
    /// Reference registry (overrides the configuration).
    #[arg(long)]
    registry: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// When to highlight differing quote/match spans in text output (respects NO_COLOR in auto mode).
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto)]
    color: ColorChoice,
    /// Print counts by rule and severity (on stderr with --format jsonl).
    #[arg(long)]
    summary: bool,
    /// Hide findings below this severity (the exit code still counts every error).
    #[arg(long, value_enum, default_value_t = MinSeverity::Info)]
    min_severity: MinSeverity,
    /// Print rf.measure/1 lines, last on stdout: citing-sentence, then uncited-sentence.
    #[arg(long)]
    measure: bool,
}

#[derive(clap::Args)]
struct InitArgs {
    /// BibTeX (.bib) file to import citation keys, titles, authors, years, and abstracts.
    #[arg(long)]
    bib: Option<PathBuf>,
    /// Directory of plain-text source files (.txt, .md, .markdown, .rst, .tex) matched by key stem.
    #[arg(long)]
    sources: Option<PathBuf>,
    /// Markdown files or directories to check (repeatable; default: ["."]).
    #[arg(long = "path", value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Default inspection depth for entries with attached source texts (default: full).
    #[arg(long, value_enum)]
    depth: Option<DepthArg>,
    /// Path to write research.toml (default: research.toml in the working directory).
    #[arg(long, default_value = "research.toml")]
    config: PathBuf,
    /// Path to write references.jsonl (default: references.jsonl beside research.toml).
    #[arg(long)]
    registry: Option<PathBuf>,
    /// Overwrite existing research.toml and references.jsonl.
    #[arg(long, conflicts_with = "update_registry")]
    force: bool,
    /// Regenerate only references.jsonl, leaving research.toml untouched.
    #[arg(long)]
    update_registry: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum MinSeverity {
    Info,
    Warn,
    Error,
}

impl MinSeverity {
    fn severity(self) -> Severity {
        match self {
            MinSeverity::Info => Severity::Info,
            MinSeverity::Warn => Severity::Warn,
            MinSeverity::Error => Severity::Error,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Rules => print_rules()
            .map(|()| false)
            .map_err(|e| Error::new(e.to_string())),
        Command::Check(args) => check(args),
        Command::Init(args) => init_cmd(args).map(|()| false),
    };
    match result {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(e) => {
            eprintln!("claimcheck: {e}");
            ExitCode::from(2)
        }
    }
}

fn print_rules() -> io::Result<()> {
    let mut out = io::stdout().lock();
    for r in Rule::ALL {
        writeln!(
            out,
            "{:<24} {:<5}  {}",
            r.id(),
            r.default_severity(),
            r.summary()
        )?;
    }
    Ok(())
}

fn init_cmd(args: InitArgs) -> Result<(), Error> {
    let cwd = std::env::current_dir()
        .map_err(|e| Error::new(format!("cannot read working directory: {e}")))?;
    let config_path = cwd.join(&args.config);
    let root = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| cwd.clone());
    let registry_path = match &args.registry {
        Some(r) => cwd.join(r),
        None => root.join("references.jsonl"),
    };
    let opts = InitOptions {
        root,
        config_path,
        registry_path,
        bib: args.bib.map(|p| cwd.join(p)),
        sources: args.sources.map(|p| cwd.join(p)),
        paths: args.paths.into_iter().map(|p| cwd.join(p)).collect(),
        depth: args.depth.map(DepthArg::to_depth),
        force: args.force,
        update_registry: args.update_registry,
    };
    let report = init_project(&opts)?;
    let mut out = io::stdout().lock();
    let io_err = |e: io::Error| Error::new(format!("cannot write output: {e}"));
    if report.config_written {
        writeln!(out, "wrote {}", args.config.display()).map_err(io_err)?;
    }
    let reg_shown = args
        .registry
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| {
            report
                .registry_path
                .strip_prefix(&cwd)
                .unwrap_or(&report.registry_path)
                .display()
                .to_string()
        });
    writeln!(
        out,
        "wrote {reg_shown} ({} references: {} from BibTeX, {} source-only, {} text file(s) hashed)",
        report.entries, report.from_bib, report.source_only, report.texts_attached
    )
    .map_err(io_err)?;
    if report.entries == 0 {
        writeln!(
            out,
            "hint: pass --bib <file.bib> and/or --sources <dir> to populate references.jsonl"
        )
        .map_err(io_err)?;
    }
    if report.skipped_pdfs > 0 {
        eprintln!(
            "claimcheck: note: skipped {} PDF file(s) in sources (extract plain text, e.g. via pdftotext, to verify quotes and numbers)",
            report.skipped_pdfs
        );
    }
    Ok(())
}

/// Runs a check; returns whether any finding is an error.
fn check(args: CheckArgs) -> Result<bool, Error> {
    let cwd = std::env::current_dir()
        .map_err(|e| Error::new(format!("cannot read working directory: {e}")))?;
    let mut cfg = Config::load(&cwd, args.config.as_deref())?;
    if let Some(r) = &args.registry {
        cfg.registry = cwd.join(r);
    }
    let inputs: Vec<PathBuf> = if args.paths.is_empty() {
        if cfg.paths.is_empty() {
            return Err(Error::new(
                "no input paths: pass files or directories, or set [claimcheck] paths",
            ));
        }
        cfg.paths.clone()
    } else {
        args.paths.iter().map(|p| cwd.join(p)).collect()
    };
    let files = collect_inputs(&inputs, &cfg.exclude)?;
    let registry_display = cfg.display_path(&cfg.registry);
    let registry = Registry::load(&cfg.registry, &registry_display)?;
    let project = Project::new(cfg, registry);
    let (findings, stats) = run(&project, &files)?;
    let any_error = findings.iter().any(|f| f.severity == Severity::Error);
    let shown: Vec<&Finding> = findings
        .iter()
        .filter(|f| f.severity >= args.min_severity.severity())
        .collect();
    let use_color = args.color.enabled();
    let write = |w: &mut dyn Write| -> io::Result<()> {
        match args.format {
            Format::Jsonl => {
                let at = finding::now_rfc3339();
                for f in &shown {
                    writeln!(w, "{}", f.to_json(&at))?;
                }
            }
            Format::Text => {
                for f in &shown {
                    write_text(w, f, use_color)?;
                }
            }
        }
        Ok(())
    };
    let io_err = |e: io::Error| Error::new(format!("cannot write output: {e}"));
    write(&mut io::stdout().lock()).map_err(io_err)?;
    if args.summary {
        let text = summary(&findings, &stats);
        if args.format == Format::Jsonl {
            eprint!("{text}");
        } else {
            print!("{text}");
        }
    }
    // Last on stdout, also after a text-mode summary.
    if args.measure {
        let mut out = io::stdout().lock();
        for m in stats.measures() {
            writeln!(out, "{m}").map_err(io_err)?;
        }
    }
    Ok(any_error)
}

fn write_text(w: &mut dyn Write, f: &Finding, use_color: bool) -> io::Result<()> {
    writeln!(
        w,
        "{}: {}[{}] {}",
        f.subject,
        f.severity,
        f.rule.id(),
        f.message
    )?;
    for e in &f.evidence {
        if let Some(lineno) = e
            .locator
            .strip_prefix("line ")
            .filter(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        {
            writeln!(w, "    --> {}:{lineno}", e.path)?;
        } else {
            writeln!(w, "    --> {} ({})", e.path, e.locator)?;
        }
    }
    let quote = f.data.get("quote").and_then(|v| v.as_str());
    let matched = f
        .data
        .get("best_match")
        .and_then(|v| v.get("excerpt"))
        .and_then(|v| v.as_str());
    match (quote, matched, use_color) {
        (Some(q), Some(m), true) => {
            let (hq, hm) = highlight_quote_pair(q, m);
            writeln!(w, "    quote: \"{hq}\"")?;
            writeln!(w, "    match: \"{hm}\"")?;
        }
        _ => {
            if let Some(q) = quote {
                writeln!(w, "    quote: \"{q}\"")?;
            }
            if let Some(m) = matched {
                writeln!(w, "    match: \"{m}\"")?;
            }
        }
    }
    Ok(())
}

// ---- Quote/match token diff highlighting -----------------------------------

const ANSI_RED: &str = "\x1b[1;31m";
const ANSI_GREEN: &str = "\x1b[1;32m";
const ANSI_RESET: &str = "\x1b[0m";

struct Seg<'a> {
    text: &'a str,
    word_idx: Option<usize>,
}

fn tokenize_words(s: &str) -> (Vec<Seg<'_>>, Vec<String>) {
    let mut segs = Vec::new();
    let mut words = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let ch = s[i..].chars().next().expect("valid utf-8 boundary");
        if is_cjk(ch) {
            let end = i + ch.len_utf8();
            let idx = words.len();
            words.push(ch.to_lowercase().to_string());
            segs.push(Seg {
                text: &s[i..end],
                word_idx: Some(idx),
            });
            i = end;
        } else if ch.is_alphanumeric() {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = s[i..].chars().next().expect("valid utf-8 boundary");
                if c.is_alphanumeric() && !is_cjk(c) {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            let idx = words.len();
            words.push(s[start..i].to_lowercase());
            segs.push(Seg {
                text: &s[start..i],
                word_idx: Some(idx),
            });
        } else {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = s[i..].chars().next().expect("valid utf-8 boundary");
                if !c.is_alphanumeric() && !is_cjk(c) {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            segs.push(Seg {
                text: &s[start..i],
                word_idx: None,
            });
        }
    }
    (segs, words)
}

/// Upper bound on tokens per side for LCS diff highlighting so huge custom
/// `excerpt_chars` settings cannot OOM or overflow `u16`.
const MAX_DIFF_TOKENS: usize = 512;

/// Highlights differing word spans between a document `quote` (bold red) and
/// the aligned window of its source `matched` excerpt (bold green).
fn highlight_quote_pair(quote: &str, matched: &str) -> (String, String) {
    let (q_segs, q_words) = tokenize_words(quote);
    let (m_segs, m_words) = tokenize_words(matched);
    if q_words.is_empty()
        || m_words.is_empty()
        || q_words.len() > MAX_DIFF_TOKENS
        || m_words.len() > MAX_DIFF_TOKENS
    {
        return (quote.to_string(), matched.to_string());
    }

    // LCS DP table over normalized word tokens.
    let n = q_words.len();
    let m = m_words.len();
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if q_words[i] == m_words[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    if dp[0][0] == 0 {
        return (quote.to_string(), matched.to_string());
    }

    let mut q_matched = vec![false; n];
    let mut m_matched = vec![false; m];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if q_words[i] == m_words[j] {
            q_matched[i] = true;
            m_matched[j] = true;
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }

    let q_diff: Vec<bool> = q_matched.iter().map(|&ok| !ok).collect();
    // Only highlight unmatched words in `matched` that fall inside the aligned
    // quote window (between the first and last matched words, plus leading/trailing
    // unmatched span if `quote` also had unmatched words on that side).
    let first_m = m_matched.iter().position(|&ok| ok).unwrap_or(0);
    let last_m = m_matched.iter().rposition(|&ok| ok).unwrap_or(0);
    let q_lead_unmatched = q_matched.iter().take_while(|&&ok| !ok).count();
    let q_tail_unmatched = q_matched.iter().rev().take_while(|&&ok| !ok).count();
    let m_lo = first_m.saturating_sub(q_lead_unmatched);
    let m_hi = (last_m + q_tail_unmatched).min(m - 1);
    let m_diff: Vec<bool> = (0..m)
        .map(|idx| idx >= m_lo && idx <= m_hi && !m_matched[idx])
        .collect();

    (
        render_highlighted(&q_segs, &q_diff, ANSI_RED),
        render_highlighted(&m_segs, &m_diff, ANSI_GREEN),
    )
}

fn render_highlighted(segs: &[Seg<'_>], diff_word: &[bool], color: &str) -> String {
    // Mark each segment as highlighted if it is a diff word, or if it is
    // whitespace/punctuation strictly between two highlighted words.
    let mut seg_hi: Vec<bool> = segs
        .iter()
        .map(|s| s.word_idx.is_some_and(|w| diff_word[w]))
        .collect();
    for i in 1..segs.len().saturating_sub(1) {
        if segs[i].word_idx.is_none()
            && seg_hi[i - 1]
            && seg_hi[i + 1]
            && segs[i].text.chars().all(|c| c.is_whitespace() || c == '-')
        {
            seg_hi[i] = true;
        }
    }
    let mut out = String::new();
    let mut active = false;
    for (seg, &hi) in segs.iter().zip(&seg_hi) {
        if hi && !active {
            out.push_str(color);
            active = true;
        } else if !hi && active {
            out.push_str(ANSI_RESET);
            active = false;
        }
        out.push_str(seg.text);
    }
    if active {
        out.push_str(ANSI_RESET);
    }
    out
}

fn summary(findings: &[Finding], stats: &Stats) -> String {
    let mut counts: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for r in Rule::ALL {
        counts.insert(r.id(), [0; 3]);
    }
    for f in findings {
        let c = counts.entry(f.rule.id()).or_default();
        c[f.severity as usize] += 1;
    }
    let mut s = String::new();
    s.push_str(&format!(
        "\n{:<24} {:>6} {:>6} {:>6}\n",
        "rule", "error", "warn", "info"
    ));
    let mut total = [0; 3];
    for (rule, c) in &counts {
        s.push_str(&format!("{rule:<24} {:>6} {:>6} {:>6}\n", c[2], c[1], c[0]));
        for i in 0..3 {
            total[i] += c[i];
        }
    }
    s.push_str(&format!(
        "{:<24} {:>6} {:>6} {:>6}\n\n",
        "total", total[2], total[1], total[0]
    ));
    s.push_str(&format!(
        "files {}; citations {} ({} resolved); quotations checked {} ({} verbatim); numbers checked {} ({} found); claims classified {}\n",
        stats.files,
        stats.citations,
        stats.citations_resolved,
        stats.quotes_checked,
        stats.quotes_supported,
        stats.numbers_checked,
        stats.numbers_found,
        stats.claims_classified,
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_differing_quote_and_match_spans() {
        let q = "assumes that consecutive zeros are spaced at multiples, and assumes that the zeros are simple.";
        let m = "…Hypothesis that assumes that consecutive zeros are spaced at multiples, but does not assume that the zeros are simple. In this paper, …";
        let (hq, hm) = highlight_quote_pair(q, m);
        assert!(
            hq.contains(&format!("{ANSI_RED}and assumes{ANSI_RESET}")),
            "{hq:?}"
        );
        assert!(
            hm.contains(&format!("{ANSI_GREEN}but does not assume{ANSI_RESET}")),
            "{hm:?}"
        );
        // Surrounding context outside the aligned quote window stays uncolored.
        assert!(hm.starts_with("…Hypothesis that assumes"), "{hm:?}");
        assert!(hm.ends_with("In this paper, …"), "{hm:?}");
    }

    #[test]
    fn highlights_cjk_differences() {
        let q = "该模型准确率达到九成";
        let m = "该模型准确率低于八成";
        let (hq, hm) = highlight_quote_pair(q, m);
        assert!(hq.contains(ANSI_RED) && hm.contains(ANSI_GREEN));
    }

    #[test]
    fn skips_diff_highlighting_above_token_bound() {
        let huge = "word ".repeat(MAX_DIFF_TOKENS + 10);
        let (hq, hm) = highlight_quote_pair(&huge, &huge);
        assert_eq!(hq, huge);
        assert_eq!(hm, huge);
    }

    #[test]
    fn color_auto_honors_tty_no_color_and_dumb_term() {
        assert!(color_enabled(
            ColorChoice::Auto,
            true,
            None,
            Some(OsStr::new("xterm-256color"))
        ));
        // Per no-color.org, empty NO_COLOR="" does not disable color.
        assert!(color_enabled(
            ColorChoice::Auto,
            true,
            Some(OsStr::new("")),
            None
        ));
        assert!(!color_enabled(
            ColorChoice::Auto,
            true,
            Some(OsStr::new("1")),
            None
        ));
        assert!(!color_enabled(
            ColorChoice::Auto,
            true,
            None,
            Some(OsStr::new("dumb"))
        ));
        assert!(!color_enabled(ColorChoice::Auto, false, None, None));
        assert!(color_enabled(
            ColorChoice::Always,
            false,
            Some(OsStr::new("1")),
            Some(OsStr::new("dumb"))
        ));
        assert!(!color_enabled(ColorChoice::Never, true, None, None));
    }
}
