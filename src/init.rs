//! Standalone project scaffolding (`claimcheck init`): builds `research.toml`
//! and an `rf.reference/1` registry from a BibTeX file and/or a local source
//! text directory.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::registry::Depth;
use crate::source::hex;

/// Options for [`init_project`].
#[derive(Clone, Debug)]
pub struct InitOptions {
    /// Directory containing `config_path` (all relative paths are computed from here).
    pub root: PathBuf,
    /// Path to write `research.toml`.
    pub config_path: PathBuf,
    /// Path to write `references.jsonl`.
    pub registry_path: PathBuf,
    /// Optional `.bib` file to import metadata and citation keys from.
    pub bib: Option<PathBuf>,
    /// Optional directory of plain-text source files (`.txt`, `.md`, `.markdown`, `.rst`, `.tex`).
    pub sources: Option<PathBuf>,
    /// Markdown files or directories for `[claimcheck] paths` (default: `["."]`).
    pub paths: Vec<PathBuf>,
    /// Default depth for entries with attached source texts (default: `Depth::Full`).
    pub depth: Option<Depth>,
    /// Overwrite existing `research.toml` and `references.jsonl`.
    pub force: bool,
    /// Write only `references.jsonl`, leaving `research.toml` untouched.
    pub update_registry: bool,
}

/// Summary of what [`init_project`] created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitReport {
    pub config_written: bool,
    pub config_path: PathBuf,
    pub registry_path: PathBuf,
    pub entries: usize,
    pub from_bib: usize,
    pub texts_attached: usize,
    pub source_only: usize,
    pub skipped_non_text: usize,
    pub skipped_pdfs: usize,
}

/// A parsed BibTeX entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BibEntry {
    pub entry_type: String,
    pub key: String,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<i64>,
    pub venue: Option<String>,
    pub doi: Option<String>,
    pub arxiv: Option<String>,
    pub version: Option<String>,
    pub url: Option<String>,
    pub abstract_text: Option<String>,
}

#[derive(Clone, Debug)]
struct AttachedText {
    rel_path: String,
    sha256: String,
}

#[derive(Clone, Debug)]
struct ScannedFile {
    stem: String,
    /// Immediate subdirectory name under `--sources`, if the file is nested.
    subdir: Option<String>,
    rel_path: String,
    sha256: String,
}

/// Generates `references.jsonl` and (unless `opts.update_registry`) `research.toml`.
pub fn init_project(opts: &InitOptions) -> Result<InitReport, Error> {
    if !opts.update_registry && !opts.force && opts.config_path.exists() {
        return Err(Error::new(format!(
            "{} already exists (pass --force to overwrite, or --update-registry to regenerate only the registry)",
            opts.config_path.display()
        )));
    }
    if !opts.force && !opts.update_registry && opts.registry_path.exists() {
        return Err(Error::new(format!(
            "{} already exists (pass --force to overwrite, or --update-registry to regenerate it)",
            opts.registry_path.display()
        )));
    }

    let bib_entries = match &opts.bib {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| {
                Error::new(format!("cannot read BibTeX file {}: {e}", path.display()))
            })?;
            parse_bibtex(&text, &path.display().to_string())?
        }
        None => Vec::new(),
    };

    let (scanned, skipped_non_text, skipped_pdfs) = match &opts.sources {
        Some(dir) => scan_sources(dir, &opts.root)?,
        None => (Vec::new(), 0, 0),
    };

    let from_bib = bib_entries.len();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut lower_to_key: HashMap<String, Option<String>> = HashMap::new();

    struct Pending {
        key: String,
        entry_type: String,
        title: Option<String>,
        authors: Vec<String>,
        year: Option<i64>,
        venue: Option<String>,
        doi: Option<String>,
        arxiv: Option<String>,
        version: Option<String>,
        url: Option<String>,
        abstract_text: Option<String>,
        texts: Vec<AttachedText>,
    }

    let mut records: Vec<Pending> = Vec::new();
    for entry in bib_entries {
        let idx = records.len();
        by_key.insert(entry.key.clone(), idx);
        let lower = entry.key.to_ascii_lowercase();
        lower_to_key
            .entry(lower)
            .and_modify(|slot| *slot = None)
            .or_insert_with(|| Some(entry.key.clone()));
        records.push(Pending {
            key: entry.key,
            entry_type: map_bib_entry_type(&entry.entry_type, entry.arxiv.is_some()).to_string(),
            title: entry.title,
            authors: entry.authors,
            year: entry.year,
            venue: entry.venue,
            doi: entry.doi,
            arxiv: entry.arxiv,
            version: entry.version,
            url: entry.url,
            abstract_text: entry.abstract_text,
            texts: Vec::new(),
        });
    }

    let mut texts_attached = 0;
    let mut source_only = 0;
    let mut source_by_key: HashMap<String, usize> = HashMap::new();

    fn match_bib_key(
        candidate: &str,
        bib_by_key: &HashMap<String, usize>,
        lower_to_key: &HashMap<String, Option<String>>,
    ) -> Option<usize> {
        if let Some(&idx) = bib_by_key.get(candidate) {
            return Some(idx);
        }
        let lower = candidate.to_ascii_lowercase();
        lower_to_key
            .get(&lower)
            .and_then(|opt| opt.as_deref())
            .and_then(|k| bib_by_key.get(k).copied())
    }

    for file in scanned {
        let attached = AttachedText {
            rel_path: file.rel_path,
            sha256: file.sha256,
        };
        let target_idx = match_bib_key(&file.stem, &by_key, &lower_to_key).or_else(|| {
            file.subdir
                .as_deref()
                .and_then(|s| match_bib_key(s, &by_key, &lower_to_key))
        });
        if let Some(idx) = target_idx {
            records[idx].texts.push(attached);
            texts_attached += 1;
        } else {
            let key = file.stem;
            if let Some(&idx) = source_by_key.get(&key) {
                records[idx].texts.push(attached);
            } else {
                let idx = records.len();
                source_by_key.insert(key.clone(), idx);
                records.push(Pending {
                    key,
                    entry_type: "paper".to_string(),
                    title: None,
                    authors: Vec::new(),
                    year: None,
                    venue: None,
                    doi: None,
                    arxiv: None,
                    version: None,
                    url: None,
                    abstract_text: None,
                    texts: vec![attached],
                });
                source_only += 1;
            }
            texts_attached += 1;
        }
    }

    let text_depth = opts.depth.unwrap_or(Depth::Full);
    let mut jsonl = String::new();
    for rec in &records {
        let depth = if !rec.texts.is_empty() {
            text_depth
        } else if rec.abstract_text.is_some() {
            Depth::Abstract
        } else {
            Depth::Metadata
        };
        let mut obj = Map::new();
        obj.insert("schema".into(), json!("rf.reference/1"));
        obj.insert("key".into(), json!(rec.key));
        obj.insert("type".into(), json!(rec.entry_type));
        if let Some(title) = &rec.title {
            obj.insert("title".into(), json!(title));
        }
        if !rec.authors.is_empty() {
            obj.insert("authors".into(), json!(rec.authors));
        }
        if let Some(year) = rec.year {
            obj.insert("year".into(), json!(year));
        }
        if let Some(venue) = &rec.venue {
            obj.insert("venue".into(), json!(venue));
        }
        let mut ids = Map::new();
        if let Some(doi) = &rec.doi {
            ids.insert("doi".into(), json!(doi));
        }
        if let Some(arxiv) = &rec.arxiv {
            ids.insert("arxiv".into(), json!(arxiv));
        }
        if let Some(url) = &rec.url {
            ids.insert("url".into(), json!(url));
        }
        if !ids.is_empty() {
            obj.insert("ids".into(), Value::Object(ids));
        }
        if let Some(version) = &rec.version {
            obj.insert("version".into(), json!(version));
        }
        obj.insert("depth".into(), json!(depth.as_str()));
        let texts: Vec<Value> = rec
            .texts
            .iter()
            .map(|t| json!({"path": t.rel_path, "sha256": t.sha256}))
            .collect();
        obj.insert("texts".into(), Value::Array(texts));
        if let Some(abs) = &rec.abstract_text {
            obj.insert("abstract".into(), json!(abs));
            obj.insert("abstract_source".into(), json!("bibtex"));
        }
        let line = serde_json::to_string(&Value::Object(obj))
            .map_err(|e| Error::new(format!("cannot serialize registry record: {e}")))?;
        jsonl.push_str(&line);
        jsonl.push('\n');
    }

    if let Some(parent) = opts.registry_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            Error::new(format!("cannot create directory {}: {e}", parent.display()))
        })?;
    }
    write_atomically(&opts.registry_path, jsonl.as_bytes()).map_err(|e| {
        Error::new(format!(
            "cannot write registry {}: {e}",
            opts.registry_path.display()
        ))
    })?;

    let mut config_written = false;
    if !opts.update_registry {
        let toml_text = render_config(opts);
        if let Some(parent) = opts.config_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| {
                Error::new(format!("cannot create directory {}: {e}", parent.display()))
            })?;
        }
        write_atomically(&opts.config_path, toml_text.as_bytes()).map_err(|e| {
            Error::new(format!(
                "cannot write config {}: {e}",
                opts.config_path.display()
            ))
        })?;
        config_written = true;
    }

    Ok(InitReport {
        config_written,
        config_path: opts.config_path.clone(),
        registry_path: opts.registry_path.clone(),
        entries: records.len(),
        from_bib,
        texts_attached,
        source_only,
        skipped_non_text,
        skipped_pdfs,
    })
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct StagingGuard(Option<PathBuf>);

impl StagingGuard {
    fn defuse(&mut self) {
        self.0 = None;
    }
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Writes `bytes` to `path` via a per-process unique sibling staging file
/// (`.{name}.{pid}.{seq}.tmp`), syncing before atomic rename and cleaning up
/// the staging file on any write, sync, or rename error.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::new("path has no file name"))?;
    let pid = std::process::id();

    let (tmp_path, mut file) = {
        let mut attempts = 0u32;
        loop {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let mut tmp_name = OsString::from(".");
            tmp_name.push(file_name);
            tmp_name.push(format!(".{pid}.{seq}.tmp"));
            let candidate = parent.join(tmp_name);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => break (candidate, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempts < 128 => {
                    attempts += 1;
                }
                Err(e) => return Err(Error::new(e.to_string())),
            }
        }
    };

    let mut guard = StagingGuard(Some(tmp_path.clone()));
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    write_res.map_err(|e| Error::new(e.to_string()))?;
    std::fs::rename(&tmp_path, path).map_err(|e| Error::new(e.to_string()))?;
    guard.defuse();
    Ok(())
}

fn render_config(opts: &InitOptions) -> String {
    let reg_rel = relative_posix(&opts.root, &opts.registry_path);
    let paths_rel: Vec<String> = if opts.paths.is_empty() {
        vec![".".to_string()]
    } else {
        opts.paths
            .iter()
            .map(|p| relative_posix(&opts.root, p))
            .collect()
    };

    let mut excludes: Vec<String> = Vec::new();
    if let Some(src_dir) = &opts.sources {
        let src_lex = lexical_clean(src_dir);
        let root_lex = lexical_clean(&opts.root);
        let src_resolved = crate::resolve(src_dir);
        let root_resolved = crate::resolve(&opts.root);
        let inside_lexical = if opts.paths.is_empty() {
            src_lex.starts_with(&root_lex)
        } else {
            opts.paths
                .iter()
                .any(|p| src_lex.starts_with(lexical_clean(p)))
        };
        let inside_resolved = if opts.paths.is_empty() {
            src_resolved.starts_with(&root_resolved)
        } else {
            opts.paths
                .iter()
                .any(|p| src_resolved.starts_with(crate::resolve(p)))
        };
        if inside_lexical {
            let rel = path_to_posix(&diff_paths(&src_lex, &root_lex).unwrap_or(src_lex));
            if rel != "." {
                excludes.push(rel);
            }
        } else if inside_resolved {
            let rel = relative_posix(&opts.root, src_dir);
            if rel != "." {
                excludes.push(rel);
            }
        }
    }

    let fmt_str = |s: &str| toml::Value::String(s.to_string()).to_string();
    let fmt_list = |items: &[String]| -> String {
        let inner: Vec<String> = items.iter().map(|s| fmt_str(s)).collect();
        format!("[{}]", inner.join(", "))
    };

    let mut out = String::new();
    out.push_str("# Generated by `claimcheck init`.\n");
    out.push_str("# Run `claimcheck check` to verify quotes, numbers, and citations.\n\n");
    out.push_str("[claimcheck]\n");
    out.push_str(&format!("registry = {}\n", fmt_str(&reg_rel)));
    out.push_str(&format!("paths = {}\n", fmt_list(&paths_rel)));
    if !excludes.is_empty() {
        out.push_str(&format!("exclude = {}\n", fmt_list(&excludes)));
    }
    out
}

/// Maps a BibTeX/BibLaTeX entry type onto the `rf.reference/1` `type` vocabulary
/// (`paper`, `dataset`, `software`, `web`, `standard`, `other`).
fn map_bib_type(ty: &str) -> &'static str {
    match ty.to_ascii_lowercase().as_str() {
        "software" => "software",
        "dataset" => "dataset",
        "standard" => "standard",
        "online" | "webpage" | "misc" | "electronic" => "web",
        "book" | "inbook" | "incollection" | "booklet" | "collection" | "mvbook"
        | "mvcollection" | "mvreference" | "reference" | "inreference" | "phdthesis"
        | "mastersthesis" | "thesis" | "manual" | "patent" | "periodical" => "other",
        // @article, @inproceedings, @conference, @proceedings, @techreport, @report,
        // @unpublished, and any remaining entry types default to "paper".
        _ => "paper",
    }
}

/// Maps a BibTeX entry type taking arXiv metadata into account: arXiv preprints
/// exported as `@misc` map to `"paper"` instead of `"web"`.
fn map_bib_entry_type(ty: &str, has_arxiv: bool) -> &'static str {
    if has_arxiv && ty.eq_ignore_ascii_case("misc") {
        return "paper";
    }
    map_bib_type(ty)
}

fn is_text_source(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "txt" | "md" | "markdown" | "rst" | "tex"
        )
    })
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

struct SourceWalker<'a> {
    base: &'a Path,
    root: &'a Path,
    visited: HashSet<PathBuf>,
    seen_files: HashSet<PathBuf>,
    out: Vec<ScannedFile>,
    skipped_non_text: usize,
    skipped_pdfs: usize,
}

impl SourceWalker<'_> {
    fn walk(&mut self, cur: &Path, real: PathBuf) -> Result<(), Error> {
        if !self.visited.insert(real) {
            return Ok(());
        }
        let entries = std::fs::read_dir(cur).map_err(|e| {
            Error::new(format!(
                "cannot read sources directory {}: {e}",
                cur.display()
            ))
        })?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| {
                Error::new(format!(
                    "cannot read sources directory {}: {e}",
                    cur.display()
                ))
            })?;
            names.push(entry.file_name());
        }
        names.sort();
        for name in names {
            if name.to_str().is_some_and(|n| n.starts_with('.')) {
                continue;
            }
            let path = cur.join(&name);
            let meta = std::fs::metadata(&path)
                .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
            let resolved = path
                .canonicalize()
                .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
            if meta.is_dir() {
                self.walk(&path, resolved)?;
            } else if is_text_source(&path) {
                if !self.seen_files.insert(resolved) {
                    continue;
                }
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        Error::new(format!(
                            "cannot derive reference key from {}",
                            path.display()
                        ))
                    })?
                    .to_string();
                let subdir = path.strip_prefix(self.base).ok().and_then(|rel| {
                    let mut comps = rel.components();
                    let first = comps.next()?;
                    // Only treat as a subdir key if there is at least one component after it.
                    comps.next()?;
                    match first {
                        Component::Normal(s) => s.to_str().map(str::to_string),
                        _ => None,
                    }
                });
                let bytes = std::fs::read(&path)
                    .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
                let sha256 = hex(&Sha256::digest(&bytes));
                let rel_path = relative_posix(self.root, &path);
                self.out.push(ScannedFile {
                    stem,
                    subdir,
                    rel_path,
                    sha256,
                });
            } else {
                self.skipped_non_text += 1;
                if is_pdf(&path) {
                    self.skipped_pdfs += 1;
                }
            }
        }
        Ok(())
    }
}

fn scan_sources(dir: &Path, root: &Path) -> Result<(Vec<ScannedFile>, usize, usize), Error> {
    let meta = std::fs::metadata(dir).map_err(|e| {
        Error::new(format!(
            "cannot read sources directory {}: {e}",
            dir.display()
        ))
    })?;
    if !meta.is_dir() {
        return Err(Error::new(format!(
            "sources path {} is not a directory",
            dir.display()
        )));
    }
    let resolved_dir = dir.canonicalize().map_err(|e| {
        Error::new(format!(
            "cannot read sources directory {}: {e}",
            dir.display()
        ))
    })?;
    let mut walker = SourceWalker {
        base: dir,
        root,
        visited: HashSet::new(),
        seen_files: HashSet::new(),
        out: Vec::new(),
        skipped_non_text: 0,
        skipped_pdfs: 0,
    };
    walker.walk(dir, resolved_dir)?;
    Ok((walker.out, walker.skipped_non_text, walker.skipped_pdfs))
}

/// Lexically resolves `.` and `..` without following symlinks.
fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Computes a POSIX-separated path for `target` relative to `base`.
fn relative_posix(base: &Path, target: &Path) -> String {
    let base_r = crate::resolve(base);
    let target_r = crate::resolve(target);
    let rel = diff_paths(&target_r, &base_r).unwrap_or(target_r);
    path_to_posix(&rel)
}

fn path_to_posix(rel: &Path) -> String {
    let mut prefix: Option<String> = None;
    let mut has_root = false;
    let mut parts: Vec<String> = Vec::new();
    for c in rel.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_string()),
            Component::Normal(os) => parts.push(os.to_string_lossy().into_owned()),
            Component::RootDir => has_root = true,
            Component::Prefix(p) => prefix = Some(p.as_os_str().to_string_lossy().into_owned()),
        }
    }
    let body = parts.join("/");
    match (prefix, has_root) {
        (Some(p), true) => format!("{p}/{body}"),
        (Some(p), false) if body.is_empty() => p,
        (Some(p), false) => format!("{p}/{body}"),
        (None, true) => format!("/{body}"),
        (None, false) if body.is_empty() => ".".to_string(),
        (None, false) => body,
    }
}

fn diff_paths(path: &Path, base: &Path) -> Option<PathBuf> {
    if path.is_absolute() != base.is_absolute() {
        return None;
    }
    let mut ita = path.components();
    let mut itb = base.components();
    let mut comps = Vec::new();
    loop {
        match (ita.next(), itb.next()) {
            (None, None) => break,
            (Some(a), None) => {
                comps.push(a);
                comps.extend(ita);
                break;
            }
            (None, Some(Component::RootDir | Component::Prefix(_))) => return None,
            (None, _) => comps.push(Component::ParentDir),
            (Some(a), Some(b)) if comps.is_empty() && a == b => {}
            (Some(Component::Prefix(_) | Component::RootDir), Some(_))
            | (Some(_), Some(Component::Prefix(_) | Component::RootDir)) => return None,
            (Some(a), Some(Component::CurDir)) => comps.push(a),
            (Some(_), Some(Component::ParentDir)) => return None,
            (Some(a), Some(_)) => {
                comps.push(Component::ParentDir);
                for _ in itb {
                    comps.push(Component::ParentDir);
                }
                comps.push(a);
                comps.extend(ita);
                break;
            }
        }
    }
    Some(comps.iter().collect())
}

// ---- BibTeX parser ---------------------------------------------------------

/// Parses a BibTeX file into entries, resolving `@string` macros and cleaning
/// common LaTeX escapes.
pub fn parse_bibtex(input: &str, display: &str) -> Result<Vec<BibEntry>, Error> {
    let mut p = BibParser::new(input, display);
    p.parse()
}

struct BibParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    display: &'a str,
    strings: BTreeMap<String, String>,
}

impl<'a> BibParser<'a> {
    fn new(src: &'a str, display: &'a str) -> Self {
        let mut strings = BTreeMap::new();
        for (k, v) in [
            ("jan", "January"),
            ("feb", "February"),
            ("mar", "March"),
            ("apr", "April"),
            ("may", "May"),
            ("jun", "June"),
            ("jul", "July"),
            ("aug", "August"),
            ("sep", "September"),
            ("oct", "October"),
            ("nov", "November"),
            ("dec", "December"),
        ] {
            strings.insert(k.to_string(), v.to_string());
        }
        BibParser {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            display,
            strings,
        }
    }

    fn line_at(&self, pos: usize) -> usize {
        self.src[..pos.min(self.src.len())]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1
    }

    fn err(&self, pos: usize, msg: impl Into<String>) -> Error {
        Error::new(format!(
            "{}:{}: {}",
            self.display,
            self.line_at(pos),
            msg.into()
        ))
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else if b == b'%' {
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    fn parse(&mut self) -> Result<Vec<BibEntry>, Error> {
        let mut entries = Vec::new();
        let mut seen_keys: HashMap<String, usize> = HashMap::new();

        loop {
            self.skip_ws_and_comments();
            let Some(b) = self.peek() else { break };
            if b != b'@' {
                self.pos += 1;
                continue;
            }
            self.pos += 1;
            let type_start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let raw_type = &self.src[type_start..self.pos];
            if raw_type.is_empty() {
                continue;
            }
            let entry_type = raw_type.to_ascii_lowercase();
            self.skip_ws_and_comments();
            let close = match self.peek() {
                Some(b'{') => {
                    self.pos += 1;
                    b'}'
                }
                Some(b'(') => {
                    self.pos += 1;
                    b')'
                }
                _ => {
                    // Bare `@` inside prose or comments outside entries: skip.
                    continue;
                }
            };

            if entry_type == "comment" || entry_type == "preamble" {
                self.skip_balanced(close, type_start)?;
                continue;
            }
            if entry_type == "string" {
                self.parse_string_macro(close, type_start)?;
                continue;
            }

            let entry_pos = type_start;
            self.skip_ws_and_comments();
            let key_start = self.pos;
            while let Some(b) = self.peek() {
                if b == b',' || b == close || b.is_ascii_whitespace() {
                    break;
                }
                self.pos += 1;
            }
            let key = self.src[key_start..self.pos].trim().to_string();
            if key.is_empty() {
                return Err(self.err(key_start, "missing BibTeX citation key"));
            }
            if let Some(&first_line) = seen_keys.get(&key) {
                return Err(self.err(
                    key_start,
                    format!("duplicate BibTeX key `{key}` (first on line {first_line})"),
                ));
            }
            seen_keys.insert(key.clone(), self.line_at(key_start));

            self.skip_ws_and_comments();
            let mut fields: BTreeMap<String, String> = BTreeMap::new();
            if self.peek() == Some(b',') {
                self.pos += 1;
                self.parse_fields(close, entry_pos, &mut fields)?;
            } else if self.peek() == Some(close) {
                self.pos += 1;
            } else {
                return Err(self.err(
                    self.pos,
                    format!("expected `,` or `{}` after key `{key}`", close as char),
                ));
            }

            let title = fields
                .get("title")
                .map(|v| clean_latex(v))
                .filter(|s| !s.is_empty());
            let authors = fields
                .get("author")
                .or_else(|| fields.get("editor"))
                .map(|v| parse_authors(v))
                .unwrap_or_default();
            let year = fields
                .get("year")
                .and_then(|v| parse_year(v))
                .or_else(|| fields.get("date").and_then(|v| parse_year(v)));
            let venue = ["journal", "journaltitle", "booktitle"]
                .iter()
                .find_map(|k| {
                    fields
                        .get(*k)
                        .map(|v| clean_latex(v))
                        .filter(|s| !s.is_empty())
                });
            let doi = fields.get("doi").and_then(|v| normalize_doi(v));
            let url = fields
                .get("url")
                .map(|v| clean_bib_verbatim(v))
                .filter(|s| !s.is_empty());
            let is_arxiv_eprint = ["archiveprefix", "eprinttype"]
                .iter()
                .filter_map(|k| fields.get(*k))
                .any(|v| clean_bib_verbatim(v).eq_ignore_ascii_case("arxiv"));
            let (arxiv, version) = fields
                .get("eprint")
                .filter(|raw| {
                    is_arxiv_eprint || strip_prefix_ci(&clean_bib_verbatim(raw), "arxiv:").is_some()
                })
                .and_then(|v| parse_arxiv(v))
                .or_else(|| fields.get("arxiv").and_then(|v| parse_arxiv(v)))
                .or_else(|| doi.as_deref().and_then(parse_arxiv_doi))
                .or_else(|| url.as_deref().and_then(parse_arxiv_url))
                .map_or((None, None), |(id, ver)| (Some(id), ver));
            let abstract_text = fields
                .get("abstract")
                .map(|v| clean_latex(v))
                .filter(|s| !s.is_empty());

            entries.push(BibEntry {
                entry_type,
                key,
                title,
                authors,
                year,
                venue,
                doi,
                arxiv,
                version,
                url,
                abstract_text,
            });
        }

        Ok(entries)
    }

    fn skip_balanced(&mut self, close: u8, start: usize) -> Result<(), Error> {
        let open = if close == b'}' { b'{' } else { b'(' };
        let mut depth = 1usize;
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'\\' && self.peek().is_some() {
                self.pos += 1;
            } else if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
            }
        }
        Err(self.err(start, "unterminated BibTeX block"))
    }

    fn parse_string_macro(&mut self, close: u8, start: usize) -> Result<(), Error> {
        self.skip_ws_and_comments();
        let name_start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let name = self.src[name_start..self.pos].to_ascii_lowercase();
        self.skip_ws_and_comments();
        if self.peek() != Some(b'=') {
            return self.skip_balanced(close, start);
        }
        self.pos += 1;
        let value = self.parse_value(close)?;
        self.skip_ws_and_comments();
        if self.peek() == Some(close) {
            self.pos += 1;
        } else {
            self.skip_balanced(close, start)?;
        }
        if !name.is_empty() {
            self.strings.insert(name, value);
        }
        Ok(())
    }

    fn parse_fields(
        &mut self,
        close: u8,
        entry_pos: usize,
        out: &mut BTreeMap<String, String>,
    ) -> Result<(), Error> {
        loop {
            self.skip_ws_and_comments();
            match self.peek() {
                None => return Err(self.err(entry_pos, "unterminated BibTeX entry")),
                Some(b) if b == close => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(b',') => {
                    self.pos += 1;
                    continue;
                }
                _ => {}
            }
            let name_start = self.pos;
            while let Some(b) = self.peek() {
                if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let name = self.src[name_start..self.pos].to_ascii_lowercase();
            if name.is_empty() {
                return Err(self.err(self.pos, "expected BibTeX field name"));
            }
            self.skip_ws_and_comments();
            if self.peek() != Some(b'=') {
                return Err(self.err(self.pos, format!("expected `=` after field `{name}`")));
            }
            self.pos += 1;
            let value = self.parse_value(close)?;
            self.skip_ws_and_comments();
            if self.peek() == Some(b',') {
                out.insert(name, value);
                self.pos += 1;
            } else if self.peek() == Some(close) {
                out.insert(name, value);
                self.pos += 1;
                return Ok(());
            } else {
                return Err(self.err(
                    self.pos,
                    format!("expected `,` or `{}` after field `{name}`", close as char),
                ));
            }
        }
    }

    fn parse_value(&mut self, close: u8) -> Result<String, Error> {
        let mut combined = String::new();
        loop {
            self.skip_ws_and_comments();
            let part = match self.peek() {
                Some(b'{') => self.parse_braced()?,
                Some(b'"') => self.parse_quoted()?,
                Some(_) => {
                    let start = self.pos;
                    while let Some(b) = self.peek() {
                        if b == b',' || b == close || b == b'#' || b.is_ascii_whitespace() {
                            break;
                        }
                        self.pos += 1;
                    }
                    let token = &self.src[start..self.pos];
                    let lower = token.to_ascii_lowercase();
                    self.strings
                        .get(&lower)
                        .cloned()
                        .unwrap_or_else(|| token.to_string())
                }
                None => return Err(self.err(self.pos, "unexpected end of file in BibTeX value")),
            };
            combined.push_str(&part);
            self.skip_ws_and_comments();
            if self.peek() == Some(b'#') {
                self.pos += 1;
            } else {
                break;
            }
        }
        Ok(combined)
    }

    fn parse_braced(&mut self) -> Result<String, Error> {
        let start = self.pos;
        self.pos += 1; // '{'
        let content_start = self.pos;
        let mut depth = 1usize;
        while let Some(b) = self.peek() {
            if b == b'\\' && self.pos + 1 < self.bytes.len() {
                self.pos += 2;
                continue;
            }
            if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                depth -= 1;
                if depth == 0 {
                    let content = &self.src[content_start..self.pos];
                    self.pos += 1;
                    return Ok(content.to_string());
                }
            }
            self.pos += 1;
        }
        Err(self.err(start, "unterminated `{...}` in BibTeX value"))
    }

    fn parse_quoted(&mut self) -> Result<String, Error> {
        let start = self.pos;
        self.pos += 1; // '"'
        let content_start = self.pos;
        let mut brace_depth = 0usize;
        while let Some(b) = self.peek() {
            if b == b'\\' && self.pos + 1 < self.bytes.len() {
                self.pos += 2;
                continue;
            }
            if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' {
                brace_depth = brace_depth.saturating_sub(1);
            } else if b == b'"' && brace_depth == 0 {
                let content = &self.src[content_start..self.pos];
                self.pos += 1;
                return Ok(content.to_string());
            }
            self.pos += 1;
        }
        Err(self.err(start, "unterminated `\"...\"` in BibTeX value"))
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let start = s.len().checked_sub(suffix.len())?;
    let tail = s.get(start..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| &s[..start])
}

/// Unwraps a wrapping `\url{...}` macro when the opening brace closes at the
/// end of `s`.
fn unwrap_url_macro(s: &str) -> &str {
    let Some(rest) = s.strip_prefix("\\url") else {
        return s;
    };
    let rest = rest.trim_start();
    if !rest.starts_with('{') || !rest.ends_with('}') {
        return s;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (idx, c) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return if idx + 1 == rest.len() {
                        &rest[1..rest.len() - 1]
                    } else {
                        s
                    };
                }
            }
            _ => {}
        }
    }
    s
}

/// Cleans BibTeX grouping braces and common LaTeX identifier escapes (`\_`,
/// `\%`, `\&`, `\#`, `\$`, `\{`, `\}`, `\~{}`) without altering literal URL or
/// DOI characters such as `~` or `--`.
fn clean_bib_verbatim(raw: &str) -> String {
    let unwrapped = unwrap_url_macro(raw.trim());
    let chars: Vec<char> = unwrapped.chars().collect();
    let mut out = String::with_capacity(unwrapped.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' | '}' => {
                i += 1;
            }
            '\\' if i + 1 < chars.len() => {
                let next = chars[i + 1];
                match next {
                    '_' | '%' | '&' | '#' | '$' | '{' | '}' => {
                        out.push(next);
                        i += 2;
                    }
                    '~' => {
                        out.push('~');
                        i += 2;
                        if i + 1 < chars.len() && chars[i] == '{' && chars[i + 1] == '}' {
                            i += 2;
                        }
                    }
                    _ => {
                        out.push('\\');
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

/// Normalizes a BibTeX `doi` field by stripping `doi:` and `doi.org` /
/// `dx.doi.org` URL prefixes.
fn normalize_doi(raw: &str) -> Option<String> {
    let cleaned = clean_bib_verbatim(raw);
    let mut s = cleaned.as_str();
    if let Some(rest) = strip_prefix_ci(s, "doi:") {
        s = rest.trim_start();
    }
    let no_scheme = strip_prefix_ci(s, "https://")
        .or_else(|| strip_prefix_ci(s, "http://"))
        .unwrap_or(s);
    if let Some(rest) = ["doi.org/", "dx.doi.org/", "www.doi.org/"]
        .iter()
        .find_map(|host| strip_prefix_ci(no_scheme, host))
    {
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        s = rest.trim_end_matches('/');
    }
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Splits an optional trailing `vN` (`N > 0`) version from a bare arXiv id.
fn split_arxiv_version(raw: &str) -> Option<(String, Option<String>)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(pos) = s.rfind(['v', 'V'])
        && pos > 0
        && s.as_bytes()[pos - 1].is_ascii_digit()
    {
        let digits = &s[pos + 1..];
        if !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(v) = digits.parse::<u32>()
            && v > 0
        {
            let base = s[..pos].trim_end();
            if !base.is_empty() {
                return Some((base.to_string(), Some(format!("v{v}"))));
            }
        }
    }
    Some((s.to_string(), None))
}

/// Extracts the bare arXiv id segment from an `arxiv.org` `/abs/`, `/pdf/`, or
/// `/html/` URL. Returns `None` for non-arXiv hosts or other paths.
fn strip_arxiv_url_path(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let no_scheme = strip_prefix_ci(s, "https://")
        .or_else(|| strip_prefix_ci(s, "http://"))
        .unwrap_or(s);
    let path = ["arxiv.org/", "www.arxiv.org/", "export.arxiv.org/"]
        .iter()
        .find_map(|host| strip_prefix_ci(no_scheme, host))?;
    let rest = ["abs/", "pdf/", "html/"]
        .iter()
        .find_map(|kind| strip_prefix_ci(path, kind))?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.trim_end_matches('/');
    Some(strip_suffix_ci(rest, ".pdf").unwrap_or(rest))
}

/// Parses an arXiv identifier from a BibTeX `eprint` or `arxiv` field,
/// stripping any `arXiv:` prefix or `arxiv.org` URL and splitting an optional
/// trailing `vN` version into `version`.
fn parse_arxiv(raw: &str) -> Option<(String, Option<String>)> {
    let cleaned = clean_bib_verbatim(raw);
    let s = cleaned.as_str();
    let candidate = if let Some(rest) = strip_prefix_ci(s, "arxiv:") {
        rest.trim_start()
    } else if let Some(rest) = strip_arxiv_url_path(s) {
        rest
    } else {
        s
    };
    split_arxiv_version(candidate)
}

/// Extracts an arXiv identifier and optional version from a normalized arXiv
/// DOI (`10.48550/arXiv.<id>`, matched case-insensitively).
fn parse_arxiv_doi(doi: &str) -> Option<(String, Option<String>)> {
    let rest = strip_prefix_ci(doi.trim(), "10.48550/arxiv.")?;
    split_arxiv_version(rest)
}

/// Extracts an arXiv identifier and optional version from an `arxiv.org`
/// `/abs/`, `/pdf/`, or `/html/` URL. Returns `None` for non-arXiv URLs.
fn parse_arxiv_url(url: &str) -> Option<(String, Option<String>)> {
    let rest = strip_arxiv_url_path(url)?;
    split_arxiv_version(rest)
}

fn parse_year(raw: &str) -> Option<i64> {
    let cleaned = clean_latex(raw);
    let bytes = cleaned.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i..i + 4].iter().all(u8::is_ascii_digit) {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let next_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
            if prev_ok && next_ok {
                let y: i64 = cleaned[i..i + 4].parse().ok()?;
                if (1000..=2999).contains(&y) {
                    return Some(y);
                }
            }
        }
        i += 1;
    }
    None
}

/// Splits a BibTeX `author` / `editor` field on top-level `and` separators
/// (respecting `{...}` groups) and normalizes `"Last, First"` names.
pub fn parse_authors(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let chars: Vec<(usize, char)> = raw.char_indices().collect();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let (byte_i, c) = chars[i];
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '\\' => {
                i += 1;
            }
            _ if depth == 0 && c.is_whitespace() => {
                // Check for whitespace + "and" + whitespace.
                let mut j = i;
                while j < chars.len() && chars[j].1.is_whitespace() {
                    j += 1;
                }
                if j + 3 < chars.len()
                    && chars[j].1.eq_ignore_ascii_case(&'a')
                    && chars[j + 1].1.eq_ignore_ascii_case(&'n')
                    && chars[j + 2].1.eq_ignore_ascii_case(&'d')
                    && chars[j + 3].1.is_whitespace()
                {
                    parts.push(&raw[start..byte_i]);
                    let mut k = j + 3;
                    while k < chars.len() && chars[k].1.is_whitespace() {
                        k += 1;
                    }
                    start = chars.get(k).map_or(raw.len(), |&(b, _)| b);
                    i = k;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&raw[start..]);

    let mut out = Vec::new();
    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("others") {
            continue;
        }
        let comma_parts = split_top_level_commas(trimmed);
        let formatted = match comma_parts.as_slice() {
            [single] => clean_latex(single),
            [last, first] => {
                let first = clean_latex(first);
                let last = clean_latex(last);
                if first.is_empty() {
                    last
                } else {
                    format!("{first} {last}")
                }
            }
            [last, jr, first, ..] => {
                let last = clean_latex(last);
                let jr = clean_latex(jr);
                let first = clean_latex(first);
                // Keep `Last, First Jr.` so surname() extracts `Last` cleanly.
                let rest = [first, jr]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if rest.is_empty() {
                    last
                } else {
                    format!("{last}, {rest}")
                }
            }
            [] => String::new(),
        };
        if !formatted.is_empty() {
            out.push(formatted);
        }
    }
    out
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut prev_bs = false;
    for (i, c) in s.char_indices() {
        if prev_bs {
            prev_bs = false;
            continue;
        }
        match c {
            '\\' => prev_bs = true,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Cleans common LaTeX escapes and grouping braces from a BibTeX field value
/// and collapses whitespace.
pub fn clean_latex(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' | '}' => {
                i += 1;
            }
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if i + 2 < chars.len() && chars[i + 1] == '-' && chars[i + 2] == '-' => {
                out.push('—');
                i += 3;
            }
            '-' if i + 1 < chars.len() && chars[i + 1] == '-' => {
                out.push('–');
                i += 2;
            }
            '\\' if i + 1 < chars.len() => {
                let next = chars[i + 1];
                match next {
                    '&' | '%' | '_' | '$' | '#' | '{' | '}' => {
                        out.push(next);
                        i += 2;
                    }
                    '\\' | ',' | ';' | ':' | ' ' => {
                        out.push(' ');
                        i += 2;
                    }
                    '!' => {
                        i += 2;
                    }
                    '\'' | '`' | '"' | '^' | '~' | '=' | '.' => {
                        if let Some((composed, consumed)) = decode_accent(next, &chars[i + 2..]) {
                            out.push(composed);
                            i += 2 + consumed;
                        } else {
                            i += 2;
                        }
                    }
                    c if c.is_ascii_alphabetic() => {
                        let cmd_start = i + 1;
                        let mut end = cmd_start;
                        while end < chars.len() && chars[end].is_ascii_alphabetic() {
                            end += 1;
                        }
                        let cmd: String = chars[cmd_start..end].iter().collect();
                        if let Some((composed, consumed)) = decode_named_latex(&cmd, &chars[end..])
                        {
                            out.push_str(composed);
                            i = end + consumed;
                        } else if matches!(cmd.as_str(), "c" | "v" | "u" | "H" | "r")
                            && let Some((composed, consumed)) =
                                decode_letter_accent(&cmd, &chars[end..])
                        {
                            out.push(composed);
                            i = end + consumed;
                        } else {
                            // Formatting macros like \emph{...}, \textit{...}: drop command name, keep argument.
                            i = end;
                            if i < chars.len() && chars[i] == ' ' {
                                i += 1;
                            }
                        }
                    }
                    _ => {
                        out.push(next);
                        i += 2;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    collapse_ws(&out)
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(c);
        }
    }
    out
}

fn next_accent_target(rest: &[char]) -> Option<(char, usize)> {
    let mut k = 0;
    while k < rest.len() && rest[k] == ' ' {
        k += 1;
    }
    if k >= rest.len() {
        return None;
    }
    if rest[k] == '{' {
        // `{e}` or `{\i}`
        if k + 2 < rest.len() && rest[k + 2] == '}' {
            return Some((rest[k + 1], k + 3));
        }
        if k + 3 < rest.len() && rest[k + 1] == '\\' && rest[k + 2] == 'i' && rest[k + 3] == '}' {
            return Some(('i', k + 4));
        }
        return None;
    }
    if rest[k] == '\\' && k + 1 < rest.len() && rest[k + 1] == 'i' {
        return Some(('i', k + 2));
    }
    Some((rest[k], k + 1))
}

fn decode_accent(mark: char, rest: &[char]) -> Option<(char, usize)> {
    let (base, consumed) = next_accent_target(rest)?;
    let composed = match (mark, base) {
        ('\'', 'a') => 'á',
        ('\'', 'e') => 'é',
        ('\'', 'i') => 'í',
        ('\'', 'o') => 'ó',
        ('\'', 'u') => 'ú',
        ('\'', 'y') => 'ý',
        ('\'', 'A') => 'Á',
        ('\'', 'E') => 'É',
        ('\'', 'I') => 'Í',
        ('\'', 'O') => 'Ó',
        ('\'', 'U') => 'Ú',
        ('\'', 'c') => 'ć',
        ('\'', 'n') => 'ń',
        ('\'', 's') => 'ś',
        ('\'', 'z') => 'ź',
        ('`', 'a') => 'à',
        ('`', 'e') => 'è',
        ('`', 'i') => 'ì',
        ('`', 'o') => 'ò',
        ('`', 'u') => 'ù',
        ('`', 'A') => 'À',
        ('`', 'E') => 'È',
        ('`', 'O') => 'Ò',
        ('"', 'a') => 'ä',
        ('"', 'e') => 'ë',
        ('"', 'i') => 'ï',
        ('"', 'o') => 'ö',
        ('"', 'u') => 'ü',
        ('"', 'y') => 'ÿ',
        ('"', 'A') => 'Ä',
        ('"', 'O') => 'Ö',
        ('"', 'U') => 'Ü',
        ('^', 'a') => 'â',
        ('^', 'e') => 'ê',
        ('^', 'i') => 'î',
        ('^', 'o') => 'ô',
        ('^', 'u') => 'û',
        ('~', 'a') => 'ã',
        ('~', 'n') => 'ñ',
        ('~', 'o') => 'õ',
        ('~', 'N') => 'Ñ',
        ('=', 'a') => 'ā',
        ('=', 'e') => 'ē',
        ('=', 'o') => 'ō',
        ('=', 'u') => 'ū',
        ('.', 'z') => 'ż',
        _ => return Some((base, consumed)),
    };
    Some((composed, consumed))
}

fn decode_letter_accent(cmd: &str, rest: &[char]) -> Option<(char, usize)> {
    let (base, consumed) = next_accent_target(rest)?;
    let composed = match (cmd, base) {
        ("c", 'c') => 'ç',
        ("c", 'C') => 'Ç',
        ("c", 's') => 'ş',
        ("v", 'c') => 'č',
        ("v", 's') => 'š',
        ("v", 'z') => 'ž',
        ("v", 'r') => 'ř',
        ("v", 'C') => 'Č',
        ("v", 'S') => 'Š',
        ("v", 'Z') => 'Ž',
        ("u", 'g') => 'ğ',
        ("H", 'o') => 'ő',
        ("H", 'u') => 'ű',
        ("r", 'a') => 'å',
        ("r", 'A') => 'Å',
        _ => base,
    };
    Some((composed, consumed))
}

fn decode_named_latex(cmd: &str, rest: &[char]) -> Option<(&'static str, usize)> {
    let s = match cmd {
        "ss" => "ß",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "o" => "ø",
        "O" => "Ø",
        "l" => "ł",
        "L" => "Ł",
        "aa" => "å",
        "AA" => "Å",
        _ => return None,
    };
    let consumed = if rest.first() == Some(&' ') { 1 } else { 0 };
    Some((s, consumed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bibtex_entries_strings_and_latex() {
        let bib = r#"
@string{JNT = "Journal of Number Theory"}
@comment{ignored block {nested}}
@article{baluyot2025,
  title = {The {Alternative} Hypothesis for Zeros of the {Riemann} Zeta-Function},
  author = {Baluyot, Siegfred Alan C. and Goldston, Daniel Alan and P{\'o}lya, Gy{\"o}rgy},
  journal = JNT,
  year = 2025,
  abstract = {We study zeros spaced at multiples of 1/2 -- see Section 2 \& 3.},
}
@inproceedings(harper2013,
  title = "Sharp conditional bounds" # " for moments",
  author = "Adam J. Harper and others",
  date = {2013-05-14},
)
"#;
        let entries = parse_bibtex(bib, "refs.bib").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "baluyot2025");
        assert_eq!(
            entries[0].title.as_deref(),
            Some("The Alternative Hypothesis for Zeros of the Riemann Zeta-Function")
        );
        assert_eq!(
            entries[0].authors,
            vec![
                "Siegfred Alan C. Baluyot",
                "Daniel Alan Goldston",
                "György Pólya",
            ]
        );
        assert_eq!(entries[0].year, Some(2025));
        assert_eq!(
            entries[0].venue.as_deref(),
            Some("Journal of Number Theory")
        );
        assert_eq!(
            entries[0].abstract_text.as_deref(),
            Some("We study zeros spaced at multiples of 1/2 – see Section 2 & 3.")
        );

        assert_eq!(entries[1].key, "harper2013");
        assert_eq!(
            entries[1].title.as_deref(),
            Some("Sharp conditional bounds for moments")
        );
        assert_eq!(entries[1].authors, vec!["Adam J. Harper"]);
        assert_eq!(entries[1].year, Some(2013));
    }

    #[test]
    fn rejects_duplicate_bibtex_keys() {
        let bib = "@article{k1, title={A}}\n@misc{k1, title={B}}\n";
        let err = parse_bibtex(bib, "refs.bib").unwrap_err();
        assert!(
            err.to_string()
                .contains("refs.bib:2: duplicate BibTeX key `k1` (first on line 1)"),
            "{err}"
        );
    }

    #[test]
    fn preserves_corporate_authors_and_suffixes() {
        assert_eq!(
            parse_authors("{National Institute of Standards and Technology} and Smith, Jr., John"),
            vec![
                "National Institute of Standards and Technology",
                "Smith, John Jr.",
            ]
        );
    }

    #[test]
    fn cleans_latex_math_spacing_without_inserting_punctuation() {
        assert_eq!(
            clean_latex(r"42.5\,\% and $p\,<\,0.01$"),
            "42.5 % and $p < 0.01$"
        );
        assert_eq!(clean_latex(r"a\;b\:c\!d\ e"), "a b cd e");
        assert_eq!(path_to_posix(Path::new("/")), "/");
    }

    const VALID_REF_TYPES: [&str; 6] = ["paper", "dataset", "software", "web", "standard", "other"];

    #[test]
    fn maps_bibtex_entry_types_to_valid_rf_reference_types() {
        let cases = [
            ("book", "other"),
            ("inbook", "other"),
            ("incollection", "other"),
            ("phdthesis", "other"),
            ("mastersthesis", "other"),
            ("manual", "other"),
            ("techreport", "paper"),
            ("software", "software"),
            ("dataset", "dataset"),
            ("standard", "standard"),
            ("online", "web"),
            ("webpage", "web"),
            ("misc", "web"),
            ("article", "paper"),
            ("inproceedings", "paper"),
            ("conference", "paper"),
            ("proceedings", "paper"),
            ("unpublished", "paper"),
            ("BOOK", "other"),
            ("PhdThesis", "other"),
            ("customtype", "paper"),
        ];
        for (bib_type, expected) in cases {
            let mapped = map_bib_type(bib_type);
            assert_eq!(mapped, expected, "unexpected mapping for @{bib_type}");
            assert!(
                VALID_REF_TYPES.contains(&mapped),
                "mapped type `{mapped}` for @{bib_type} is outside rf.reference/1 vocabulary"
            );
        }
    }

    #[test]
    fn init_project_emits_valid_rf_reference_types_from_bib() {
        let root = std::env::temp_dir().join(format!(
            "claimcheck-init-types-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bib_path = root.join("refs.bib");
        let bib = r#"
@book{k_book, title={A Book}, author={Author, A.}, year=2020}
@inbook{k_inbook, title={A Chapter}, author={Author, B.}, year=2020}
@incollection{k_incollection, title={In Collection}, author={Author, C.}, year=2020}
@phdthesis{k_phd, title={A PhD Thesis}, author={Author, D.}, year=2021}
@mastersthesis{k_ms, title={A Masters Thesis}, author={Author, E.}, year=2021}
@techreport{k_tr, title={A Tech Report}, author={Author, F.}, year=2022}
@software{k_sw, title={A Software Tool}, author={Author, G.}, year=2023}
@dataset{k_ds, title={A Dataset}, author={Author, H.}, year=2023}
@online{k_web, title={A Web Page}, author={Author, I.}, year=2024}
@standard{k_std, title={A Standard}, author={Author, J.}, year=2024}
@article{k_art, title={An Article}, author={Author, K.}, year=2025}
"#;
        std::fs::write(&bib_path, bib).unwrap();

        let opts = InitOptions {
            root: root.clone(),
            config_path: root.join("research.toml"),
            registry_path: root.join("references.jsonl"),
            bib: Some(bib_path),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: true,
            update_registry: false,
        };
        let report = init_project(&opts).unwrap();
        assert_eq!(report.from_bib, 11);

        let content = std::fs::read_to_string(&opts.registry_path).unwrap();
        let expected: HashMap<&str, &str> = HashMap::from([
            ("k_book", "other"),
            ("k_inbook", "other"),
            ("k_incollection", "other"),
            ("k_phd", "other"),
            ("k_ms", "other"),
            ("k_tr", "paper"),
            ("k_sw", "software"),
            ("k_ds", "dataset"),
            ("k_web", "web"),
            ("k_std", "standard"),
            ("k_art", "paper"),
        ]);

        let mut seen = 0usize;
        for line in content.lines() {
            let val: Value = serde_json::from_str(line).unwrap();
            let key = val["key"].as_str().unwrap();
            let ty = val["type"].as_str().unwrap();
            assert!(
                VALID_REF_TYPES.contains(&ty),
                "emitted type `{ty}` for key `{key}` is outside rf.reference/1 vocabulary"
            );
            assert_eq!(ty, expected[key], "unexpected type for key `{key}`");
            seen += 1;
        }
        assert_eq!(seen, expected.len());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normalizes_doi_arxiv_url_and_venue_from_bibtex() {
        assert_eq!(
            normalize_doi("https://doi.org/10.1145/12345.67890"),
            Some("10.1145/12345.67890".to_string())
        );
        assert_eq!(
            normalize_doi("http://dx.doi.org/10.1145/12345.67890/"),
            Some("10.1145/12345.67890".to_string())
        );
        assert_eq!(
            normalize_doi("HTTPS://WWW.DOI.ORG/10.1000/a\\_b?ref=1"),
            Some("10.1000/a_b".to_string())
        );
        assert_eq!(
            normalize_doi("DOI: 10.1007/978-3-030-12345-6"),
            Some("10.1007/978-3-030-12345-6".to_string())
        );
        assert_eq!(normalize_doi("doi:   "), None);
        assert_eq!(normalize_doi("https://doi.org/"), None);

        assert_eq!(
            parse_arxiv("2601.11863v2"),
            Some(("2601.11863".to_string(), Some("v2".to_string())))
        );
        assert_eq!(
            parse_arxiv("arXiv:1706.03762"),
            Some(("1706.03762".to_string(), None))
        );
        assert_eq!(
            parse_arxiv("ARXIV: hep-th/9901001V3"),
            Some(("hep-th/9901001".to_string(), Some("v3".to_string())))
        );
        assert_eq!(
            parse_arxiv("https://arxiv.org/abs/2601.11863v1"),
            Some(("2601.11863".to_string(), Some("v1".to_string())))
        );
        assert_eq!(parse_arxiv("arXiv:"), None);

        let bib = r#"
@article{doi_url,
  title = {Article With Identifiers},
  author = {Doe, Jane},
  year = 2025,
  journal = {Journal of {Testing} \& Verification},
  doi = {https://doi.org/10.1145/12345.67890},
  url = {\url{https://example.edu/\~{}jane/a--b\_c\%20d}},
}
@misc{arxiv_misc,
  title = {ArXiv Preprint},
  author = {Smith, Alex},
  year = 2026,
  eprint = {2601.11863v2},
  archivePrefix = {arXiv},
  primaryClass = {cs.CL},
  url = {https://arxiv.org/abs/2601.11863},
}
@inproceedings{biblatex_eprint,
  title = {Conference Paper},
  author = {Lee, Pat},
  year = 2024,
  booktitle = {Proceedings of {NeurIPS} 2024},
  eprinttype = {arXiv},
  eprint = {arXiv:2401.00001},
}
@article{explicit_arxiv,
  title = {Explicit ArXiv Field},
  author = {Kim, Jo},
  year = 2025,
  journaltitle = {Transactions on {AI}},
  arxiv = {2501.01234v1},
  doi = {doi:10.1000/xyz},
}
@article{non_arxiv_eprint,
  title = {JSTOR Entry},
  author = {Ng, Sam},
  year = 2020,
  journal = {},
  booktitle = {Fallback Venue},
  eprinttype = {jstor},
  eprint = {1234567},
  url = {https://example.org/~sam/paper--1},
}
"#;
        let entries = parse_bibtex(bib, "refs.bib").unwrap();
        assert_eq!(entries.len(), 5);

        assert_eq!(
            entries[0].venue.as_deref(),
            Some("Journal of Testing & Verification")
        );
        assert_eq!(entries[0].doi.as_deref(), Some("10.1145/12345.67890"));
        assert_eq!(entries[0].arxiv, None);
        assert_eq!(entries[0].version, None);
        assert_eq!(
            entries[0].url.as_deref(),
            Some("https://example.edu/~jane/a--b_c%20d")
        );

        assert_eq!(entries[1].arxiv.as_deref(), Some("2601.11863"));
        assert_eq!(entries[1].version.as_deref(), Some("v2"));
        assert_eq!(
            entries[1].url.as_deref(),
            Some("https://arxiv.org/abs/2601.11863")
        );

        assert_eq!(
            entries[2].venue.as_deref(),
            Some("Proceedings of NeurIPS 2024")
        );
        assert_eq!(entries[2].arxiv.as_deref(), Some("2401.00001"));
        assert_eq!(entries[2].version, None);

        assert_eq!(entries[3].venue.as_deref(), Some("Transactions on AI"));
        assert_eq!(entries[3].arxiv.as_deref(), Some("2501.01234"));
        assert_eq!(entries[3].version.as_deref(), Some("v1"));
        assert_eq!(entries[3].doi.as_deref(), Some("10.1000/xyz"));

        assert_eq!(entries[4].venue.as_deref(), Some("Fallback Venue"));
        assert_eq!(entries[4].arxiv, None);
        assert_eq!(entries[4].version, None);
        assert_eq!(
            entries[4].url.as_deref(),
            Some("https://example.org/~sam/paper--1")
        );
    }

    #[test]
    fn init_project_emits_ids_venue_version_and_misc_arxiv_paper_type() {
        let root = std::env::temp_dir().join(format!(
            "claimcheck-init-ids-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bib_path = root.join("refs.bib");
        let bib = r#"
@article{art_doi,
  title = {Structured Retrieval},
  author = {Ada Lovelace},
  year = 2025,
  journal = {Journal of Retrieval},
  doi = {https://doi.org/10.1145/12345.67890},
  url = {https://example.org/structured-retrieval},
}
@misc{preprint_arxiv,
  title = {ArXiv Preprint Title},
  author = {Alan Turing},
  year = 2026,
  archivePrefix = {arXiv},
  eprint = {2601.11863v2},
}
@misc{web_misc,
  title = {Project Homepage},
  author = {Grace Hopper},
  year = 2025,
  url = {https://example.org/project},
}
@article{bare_entry,
  title = {No Identifiers Here},
  author = {Donald Knuth},
  year = 1997,
}
"#;
        std::fs::write(&bib_path, bib).unwrap();

        let opts = InitOptions {
            root: root.clone(),
            config_path: root.join("research.toml"),
            registry_path: root.join("references.jsonl"),
            bib: Some(bib_path),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: true,
            update_registry: false,
        };
        let report = init_project(&opts).unwrap();
        assert_eq!(report.from_bib, 4);

        let content = std::fs::read_to_string(&opts.registry_path).unwrap();
        let records: HashMap<String, Value> = content
            .lines()
            .map(|line| {
                let v: Value = serde_json::from_str(line).unwrap();
                (v["key"].as_str().unwrap().to_string(), v)
            })
            .collect();

        let art = &records["art_doi"];
        assert_eq!(art["type"], "paper");
        assert_eq!(art["venue"], "Journal of Retrieval");
        assert_eq!(art["ids"]["doi"], "10.1145/12345.67890");
        assert_eq!(
            art["ids"]["url"],
            "https://example.org/structured-retrieval"
        );
        assert!(art["ids"].get("arxiv").is_none());
        assert!(art.get("version").is_none());

        let arxiv = &records["preprint_arxiv"];
        assert_eq!(arxiv["type"], "paper");
        assert_eq!(arxiv["ids"]["arxiv"], "2601.11863");
        assert_eq!(arxiv["version"], "v2");
        assert!(arxiv["ids"].get("doi").is_none());
        assert!(arxiv["ids"].get("url").is_none());

        let web = &records["web_misc"];
        assert_eq!(web["type"], "web");
        assert_eq!(web["ids"]["url"], "https://example.org/project");
        assert!(web["ids"].get("arxiv").is_none());
        assert!(web.get("version").is_none());

        let bare = &records["bare_entry"];
        assert_eq!(bare["type"], "paper");
        assert!(bare.get("ids").is_none());
        assert!(bare.get("venue").is_none());
        assert!(bare.get("version").is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_arxiv_fallback_from_doi_and_url_only_for_arxiv_targets() {
        assert_eq!(
            parse_arxiv_doi("10.48550/arXiv.2401.12345"),
            Some(("2401.12345".to_string(), None))
        );
        assert_eq!(
            parse_arxiv_doi("10.48550/ARXIV.2401.12345v2"),
            Some(("2401.12345".to_string(), Some("v2".to_string())))
        );
        assert_eq!(
            parse_arxiv_doi("10.48550/arxiv.hep-th/9901001V3"),
            Some(("hep-th/9901001".to_string(), Some("v3".to_string())))
        );
        assert_eq!(parse_arxiv_doi("10.1145/12345.67890"), None);
        assert_eq!(parse_arxiv_doi("10.48550/other.2401.12345"), None);
        assert_eq!(parse_arxiv_doi("10.48550/arXiv."), None);
        assert_eq!(parse_arxiv_doi("10.48550/arXiv.   "), None);

        assert_eq!(
            parse_arxiv_url("https://arxiv.org/abs/2401.12345v2"),
            Some(("2401.12345".to_string(), Some("v2".to_string())))
        );
        assert_eq!(
            parse_arxiv_url("http://www.arxiv.org/pdf/2401.12345v3.pdf"),
            Some(("2401.12345".to_string(), Some("v3".to_string())))
        );
        assert_eq!(
            parse_arxiv_url("https://export.arxiv.org/html/2401.12345v1/"),
            Some(("2401.12345".to_string(), Some("v1".to_string())))
        );
        assert_eq!(
            parse_arxiv_url("https://arxiv.org/pdf/hep-th/9901001.Pdf?download=1#page=2"),
            Some(("hep-th/9901001".to_string(), None))
        );
        assert_eq!(parse_arxiv_url("https://arxiv.org/abs/"), None);
        assert_eq!(parse_arxiv_url("https://arxiv.org/pdf/.pdf"), None);
        assert_eq!(parse_arxiv_url("https://arxiv.org/list/cs.CL/recent"), None);
        assert_eq!(parse_arxiv_url("https://notarxiv.org/abs/2401.12345"), None);
        assert_eq!(
            parse_arxiv_url("https://arxiv.org.example.com/abs/2401.12345"),
            None
        );
        assert_eq!(
            parse_arxiv_url("https://example.org/arxiv.org/abs/2401.12345"),
            None
        );
        assert_eq!(parse_arxiv_url("https://example.org/abs/2401.12345"), None);
    }

    #[test]
    fn init_project_extracts_arxiv_from_doi_and_url_and_preserves_ids() {
        let root = std::env::temp_dir().join(format!(
            "claimcheck-init-arxiv-fallback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bib_path = root.join("refs.bib");
        let bib = r#"
@misc{from_abs_url,
  title = {Preprint via Abs URL},
  author = {Doe, Jane},
  year = 2024,
  url = {https://arxiv.org/abs/2401.12345v2},
}
@misc{from_pdf_url,
  title = {Preprint via PDF URL},
  author = {Smith, Alex},
  year = 2024,
  url = {https://www.arxiv.org/pdf/2402.00001v3.pdf},
}
@misc{from_html_url,
  title = {Preprint via HTML URL},
  author = {Lee, Pat},
  year = 2024,
  url = {https://export.arxiv.org/html/2403.54321},
}
@misc{from_arxiv_doi,
  title = {Preprint via ArXiv DOI},
  author = {Kim, Jo},
  year = 2024,
  doi = {https://doi.org/10.48550/arXiv.2404.99999},
  url = {https://example.org/landing},
}
@misc{doi_beats_url,
  title = {DOI Precedence Over URL},
  author = {Ng, Sam},
  year = 2024,
  doi = {10.48550/ARXIV.2405.11111v1},
  url = {https://arxiv.org/abs/2405.22222v4},
}
@misc{eprint_beats_fallback,
  title = {Eprint Precedence Over Fallback},
  author = {Wu, Kai},
  year = 2024,
  archivePrefix = {arXiv},
  eprint = {2406.00001v2},
  doi = {10.48550/arXiv.2406.99999},
  url = {https://arxiv.org/abs/2406.88888},
}
@misc{non_arxiv_doi_and_url,
  title = {Regular Web Resource},
  author = {Team, Web},
  year = 2024,
  doi = {10.1145/12345.67890},
  url = {https://example.org/abs/2401.12345},
}
@misc{spoofed_host,
  title = {Lookalike Host},
  author = {Team, Other},
  year = 2024,
  url = {https://notarxiv.org/abs/2401.12345},
}
"#;
        std::fs::write(&bib_path, bib).unwrap();

        let opts = InitOptions {
            root: root.clone(),
            config_path: root.join("research.toml"),
            registry_path: root.join("references.jsonl"),
            bib: Some(bib_path),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: true,
            update_registry: false,
        };
        let report = init_project(&opts).unwrap();
        assert_eq!(report.from_bib, 8);

        let content = std::fs::read_to_string(&opts.registry_path).unwrap();
        let records: HashMap<String, Value> = content
            .lines()
            .map(|line| {
                let v: Value = serde_json::from_str(line).unwrap();
                (v["key"].as_str().unwrap().to_string(), v)
            })
            .collect();

        let abs = &records["from_abs_url"];
        assert_eq!(abs["type"], "paper");
        assert_eq!(abs["ids"]["arxiv"], "2401.12345");
        assert_eq!(abs["version"], "v2");
        assert_eq!(abs["ids"]["url"], "https://arxiv.org/abs/2401.12345v2");

        let pdf = &records["from_pdf_url"];
        assert_eq!(pdf["type"], "paper");
        assert_eq!(pdf["ids"]["arxiv"], "2402.00001");
        assert_eq!(pdf["version"], "v3");
        assert_eq!(
            pdf["ids"]["url"],
            "https://www.arxiv.org/pdf/2402.00001v3.pdf"
        );

        let html = &records["from_html_url"];
        assert_eq!(html["type"], "paper");
        assert_eq!(html["ids"]["arxiv"], "2403.54321");
        assert!(html.get("version").is_none());
        assert_eq!(
            html["ids"]["url"],
            "https://export.arxiv.org/html/2403.54321"
        );

        let doi = &records["from_arxiv_doi"];
        assert_eq!(doi["type"], "paper");
        assert_eq!(doi["ids"]["arxiv"], "2404.99999");
        assert!(doi.get("version").is_none());
        assert_eq!(doi["ids"]["doi"], "10.48550/arXiv.2404.99999");
        assert_eq!(doi["ids"]["url"], "https://example.org/landing");

        let doi_prec = &records["doi_beats_url"];
        assert_eq!(doi_prec["type"], "paper");
        assert_eq!(doi_prec["ids"]["arxiv"], "2405.11111");
        assert_eq!(doi_prec["version"], "v1");
        assert_eq!(doi_prec["ids"]["doi"], "10.48550/ARXIV.2405.11111v1");
        assert_eq!(doi_prec["ids"]["url"], "https://arxiv.org/abs/2405.22222v4");

        let eprint_prec = &records["eprint_beats_fallback"];
        assert_eq!(eprint_prec["type"], "paper");
        assert_eq!(eprint_prec["ids"]["arxiv"], "2406.00001");
        assert_eq!(eprint_prec["version"], "v2");
        assert_eq!(eprint_prec["ids"]["doi"], "10.48550/arXiv.2406.99999");
        assert_eq!(
            eprint_prec["ids"]["url"],
            "https://arxiv.org/abs/2406.88888"
        );

        let non_arxiv = &records["non_arxiv_doi_and_url"];
        assert_eq!(non_arxiv["type"], "web");
        assert!(non_arxiv["ids"].get("arxiv").is_none());
        assert!(non_arxiv.get("version").is_none());
        assert_eq!(non_arxiv["ids"]["doi"], "10.1145/12345.67890");
        assert_eq!(
            non_arxiv["ids"]["url"],
            "https://example.org/abs/2401.12345"
        );

        let spoofed = &records["spoofed_host"];
        assert_eq!(spoofed["type"], "web");
        assert!(spoofed["ids"].get("arxiv").is_none());
        assert!(spoofed.get("version").is_none());
        assert_eq!(spoofed["ids"]["url"], "https://notarxiv.org/abs/2401.12345");

        let _ = std::fs::remove_dir_all(&root);
    }

    fn tmp_files_in(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().to_string_lossy().into_owned();
                name.ends_with(".tmp").then_some(name)
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn init_project_atomic_writes_leave_no_tmp_files_across_modes() {
        let root = std::env::temp_dir().join(format!(
            "claimcheck-init-atomic-modes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bib_path = root.join("refs.bib");
        std::fs::write(
            &bib_path,
            "@article{first2025, title={First Paper}, author={Ada Lovelace}, year=2025}\n",
        )
        .unwrap();

        let config_path = root.join("research.toml");
        let registry_path = root.join("references.jsonl");

        // 1. Normal init
        let opts = InitOptions {
            root: root.clone(),
            config_path: config_path.clone(),
            registry_path: registry_path.clone(),
            bib: Some(bib_path.clone()),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: false,
            update_registry: false,
        };
        let report = init_project(&opts).unwrap();
        assert!(report.config_written);
        assert_eq!(report.from_bib, 1);
        assert!(tmp_files_in(&root).is_empty(), "leftover tmp files");

        // 2. --update-registry overwrites only references.jsonl and leaves no .tmp files
        let custom_config = format!(
            "{}\n# custom comment\n",
            std::fs::read_to_string(&config_path).unwrap()
        );
        std::fs::write(&config_path, &custom_config).unwrap();
        std::fs::write(
            &bib_path,
            concat!(
                "@article{first2025, title={First Paper}, author={Ada Lovelace}, year=2025}\n",
                "@article{second2026, title={Second Paper}, author={Grace Hopper}, year=2026}\n",
            ),
        )
        .unwrap();
        let update_opts = InitOptions {
            update_registry: true,
            ..opts.clone()
        };
        let update_report = init_project(&update_opts).unwrap();
        assert!(!update_report.config_written);
        assert_eq!(update_report.from_bib, 2);
        assert_eq!(
            std::fs::read_to_string(&config_path).unwrap(),
            custom_config
        );
        assert_eq!(
            std::fs::read_to_string(&registry_path)
                .unwrap()
                .lines()
                .count(),
            2
        );
        assert!(tmp_files_in(&root).is_empty(), "leftover tmp files");

        // 3. --force overwrites both files and leaves no .tmp files
        let force_opts = InitOptions {
            force: true,
            update_registry: false,
            ..opts
        };
        let force_report = init_project(&force_opts).unwrap();
        assert!(force_report.config_written);
        assert_eq!(force_report.from_bib, 2);
        assert!(
            !std::fs::read_to_string(&config_path)
                .unwrap()
                .contains("# custom comment")
        );
        assert!(tmp_files_in(&root).is_empty(), "leftover tmp files");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn init_project_cleans_up_staging_tmp_file_on_rename_failure() {
        let root = std::env::temp_dir().join(format!(
            "claimcheck-init-atomic-fail-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reg_case = root.join("registry_is_dir");
        let cfg_case = root.join("config_is_dir");
        std::fs::create_dir_all(reg_case.join("references.jsonl")).unwrap();
        std::fs::create_dir_all(cfg_case.join("research.toml")).unwrap();

        let bib_reg = reg_case.join("refs.bib");
        std::fs::write(
            &bib_reg,
            "@article{k1, title={Paper}, author={Ada Lovelace}, year=2025}\n",
        )
        .unwrap();

        let reg_err = init_project(&InitOptions {
            root: reg_case.clone(),
            config_path: reg_case.join("research.toml"),
            registry_path: reg_case.join("references.jsonl"),
            bib: Some(bib_reg),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: false,
            update_registry: true,
        })
        .unwrap_err();
        assert!(
            reg_err.to_string().contains("cannot write registry"),
            "{reg_err}"
        );
        assert!(
            tmp_files_in(&reg_case).is_empty(),
            "stale tmp files after registry rename failure: {:?}",
            tmp_files_in(&reg_case)
        );
        assert!(reg_case.join("references.jsonl").is_dir());

        let bib_cfg = cfg_case.join("refs.bib");
        std::fs::write(
            &bib_cfg,
            "@article{k1, title={Paper}, author={Ada Lovelace}, year=2025}\n",
        )
        .unwrap();

        let cfg_err = init_project(&InitOptions {
            root: cfg_case.clone(),
            config_path: cfg_case.join("research.toml"),
            registry_path: cfg_case.join("references.jsonl"),
            bib: Some(bib_cfg),
            sources: None,
            paths: Vec::new(),
            depth: None,
            force: true,
            update_registry: false,
        })
        .unwrap_err();
        assert!(
            cfg_err.to_string().contains("cannot write config"),
            "{cfg_err}"
        );
        assert!(
            tmp_files_in(&cfg_case).is_empty(),
            "stale tmp files after config rename failure: {:?}",
            tmp_files_in(&cfg_case)
        );
        assert!(cfg_case.join("research.toml").is_dir());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn write_atomically_handles_missing_filename_and_replaces_existing_file() {
        let err = write_atomically(Path::new(""), b"x").unwrap_err();
        assert!(err.to_string().contains("no file name"), "{err}");

        let root = std::env::temp_dir().join(format!(
            "claimcheck-write-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("target.txt");
        write_atomically(&target, b"first version").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"first version");
        assert!(tmp_files_in(&root).is_empty());

        write_atomically(&target, b"second version").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"second version");
        assert!(tmp_files_in(&root).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
