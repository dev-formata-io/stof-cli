//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

//! Dependencies: `stof init`, `add`, `remove`, `install`, `hash`, and `imported` (`update` and `outdated` are in
//! github.rs).
//!
//! A dependency is one pinned `#[load]` line, the same in every host:
//! ```stof
//! #[load] fn intent() { await import('https://example.com/intent.pkg', '9f2c...', '@formata/intent@1.4.0'); }
//! ```
//! In pkg.stof, these are a package's dependencies: `stof install` (and `run`, `test`, `docs`) resolves them and
//! theirs (one version of each package, the highest one needed; theirs pinned in pkg.stof with `// indirect`) and
//! writes each to the package directory (stof/formata/intent.pkg), without running any of them. `run` and `test` load
//! them from there. With `--embed`, the line goes in the document itself, which brings its dependency in when it's
//! loaded (`load()`), wherever it goes (Ex. a document a host embeds, like Limitr's policies).

use std::{collections::{BTreeMap, HashMap, HashSet, VecDeque}, fs, path::{Path, PathBuf}, sync::{Arc, LazyLock}};
use regex::Regex;
use stof::{model::{Graph, Profile, StofPackageFormat, stof_std::import::{DirImportCache, ImportCache, sha256_hex, split_package}}, runtime::{Runtime, Val, semver::Version}};


/// The package directory, relative to the working directory (where `import '@name'` reads packages).
pub const PACKAGE_DIR: &str = "stof";


/// The cache of fetched dependencies: STOF_CACHE_DIR, or the user's cache directory (Ex. ~/.cache/stof/imports).
pub fn cache_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("STOF_CACHE_DIR") {
        if !dir.trim().is_empty() { return Some(PathBuf::from(dir)); }
    }
    let base = if cfg!(windows) {
        std::env::var("LOCALAPPDATA").ok().map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var("HOME").ok().map(|home| PathBuf::from(home).join("Library/Caches"))
    } else {
        std::env::var("XDG_CACHE_HOME").ok().filter(|dir| !dir.is_empty()).map(PathBuf::from)
            .or_else(|| std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".cache")))
    };
    base.map(|base| base.join("stof").join("imports"))
}


/// Give a document the CLI's cache of fetched dependencies.
pub fn use_cache(graph: &mut Graph) {
    if let Some(dir) = cache_dir() {
        graph.import_cache = Some(Arc::new(DirImportCache::new(dir)));
    }
}


/// The pkg.stof of a package directory, if it has one.
pub fn pkg_file(dir: &Path) -> Option<PathBuf> {
    let file = dir.join("pkg.stof");
    if file.is_file() { Some(file) } else { None }
}


/// What `stof install` did.
#[derive(Debug, Default)]
pub struct Installed {
    /// The packages installed (direct and indirect): "@name@version" (or "@name").
    pub packages: Vec<String>,
    /// Direct dependencies raised to a version a dependency needs: (package, from, to).
    pub raised: Vec<(String, String, String)>,
    /// Indirect dependencies added and removed (pinned with `// indirect`).
    pub added: Vec<String>,
    pub removed: Vec<String>,
}


/// `stof install`: resolve pkg.stof's dependencies and the dependencies they bring (one version of each package: the
/// highest one required), pin the ones it brings in pkg.stof (`// indirect`), raise a direct pin that's lower than a
/// dependency needs, and write each package to the package directory, skipping the ones already there.
///
/// None of their code runs: the dependencies of a dependency are read from its pkg.stof (a .pkg) or its own lines (a
/// .stof file) as text. (A .bstf's dependencies load when it's loaded.)
pub fn install(dir: &Path) -> Result<Installed, String> {
    let Some(pkg) = pkg_file(dir) else { return Ok(Installed::default()); };
    let src = fs::read_to_string(&pkg).map_err(|error| format!("{}: {error}", pkg.display()))?;
    let lines = dep_lines(&src);
    let direct: Vec<DepLine> = lines.iter().filter(|line| !line.indirect && line.package().is_some()).cloned().collect();
    // the other dependencies (into a path, Ex. root.deps.rates) load when the document does: into the cache now, so
    // they load without the network
    for line in lines.iter().filter(|line| line.package().is_none()) {
        fetch_pinned(line)?;
    }
    let old_indirect: Vec<String> = lines.iter().filter(|line| line.indirect).filter_map(|line| line.package_name()).collect();
    let winners = resolve(&direct)?;

    // pkg.stof: direct pins raised where needed, and the indirect pins (the winners no direct line pins)
    let mut installed = Installed::default();
    let mut functions: Vec<String> = lines.iter().filter(|line| !line.indirect).map(|line| line.function.clone()).collect();
    let mut direct_names = Vec::new();
    let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    for raw in src.split('\n') {
        let bare = raw.trim_end_matches('\r');
        if let Some(line) = dep_line(bare) {
            if line.indirect { continue; } // re-pinned below
            if let Some(name) = line.package_name() {
                direct_names.push(name.clone());
                if let Some(winner) = winners.get(&name) {
                    if winner.line.sha256 != line.sha256 {
                        installed.raised.push((format!("@{name}"), version_text(&line), version_text(&winner.line)));
                        let mut raised = winner.line.clone();
                        raised.function = line.function.clone();
                        raised.indirect = false;
                        out.push(raised.text());
                        continue;
                    }
                }
            }
        }
        out.push(bare.to_string());
    }
    while out.last().is_some_and(|line| line.trim().is_empty()) { out.pop(); }
    for (name, winner) in &winners {
        if direct_names.contains(name) { continue; }
        let mut line = winner.line.clone();
        line.indirect = true;
        // the name it had (when it was pinned before), else one from its package name
        let base = lines.iter().find(|line| line.indirect && line.package_name().as_ref() == Some(name)).map(|line| line.function.clone()).unwrap_or_else(|| function_name(name));
        let mut function = base.clone();
        let mut n = 2;
        while functions.contains(&function) { function = format!("{base}_{n}"); n += 1; }
        functions.push(function.clone());
        line.function = function;
        if !old_indirect.contains(name) { installed.added.push(winner.line.into.clone()); }
        out.push(line.text());
    }
    let mut text = out.join(newline);
    text.push_str(newline);
    if text != src {
        fs::write(&pkg, &text).map_err(|error| format!("{}: {error}", pkg.display()))?;
    }

    // the package directory: the winners, from the cache (resolving fetched them); a package's file in another
    // format (Ex. intent.stof, when it's intent.pkg now) is removed, so `import '@name'` can't read an old one
    vendor(winners.values().map(|winner| &winner.line))?;
    for (name, winner) in &winners {
        remove_other_files(name, &winner.line.sha256)?;
    }
    for name in old_indirect {
        if !winners.contains_key(&name) {
            remove_package_files(&name)?;
            installed.removed.push(format!("@{name}"));
        }
    }
    installed.packages = winners.values().map(|winner| winner.line.into.clone()).collect();
    Ok(installed)
}


/// Remove a package's files in the package directory (stof/<name>.<ext>) that aren't these bytes (its file in
/// another format, from before). Nothing is removed unless the file with these bytes is there.
fn remove_other_files(package: &str, sha256: &str) -> Result<(), String> {
    let path = Path::new(PACKAGE_DIR).join(package);
    let (Some(dir), Some(stem)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else { return Ok(()) };
    let Ok(entries) = fs::read_dir(dir) else { return Ok(()) };
    let files: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|file| {
        file.is_file() && file.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.')))
    }).collect();
    let mut current = Vec::new();
    let mut others = Vec::new();
    for file in files {
        let bytes = fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        if sha256_hex(&bytes).as_str() == sha256 { current.push(file); } else { others.push(file); }
    }
    if current.is_empty() { return Ok(()); }
    for file in others {
        fs::remove_file(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    Ok(())
}

/// A line's version, for messages ("1.4.0", or "no version").
fn version_text(line: &DepLine) -> String {
    match line.package() {
        Some((_, Some(version))) => version.to_string(),
        _ => format!("no version ({})", &line.sha256[..12]),
    }
}


/// Write packages to the package directory without parsing them (Std.import, installing), skipping the ones already
/// there.
fn vendor<'a>(lines: impl Iterator<Item = &'a DepLine>) -> Result<(), String> {
    let src: Vec<String> = lines.map(|line| line.text()).collect();
    if src.is_empty() { return Ok(()); }
    let mut graph = Graph::default();
    graph.set_deadpools_enabled(false);
    graph.allow_system(); // the package directory, and env() for a private dependency's token
    graph.allow_http();
    graph.allow_private_network();
    graph.max_memory = None;
    graph.import_vendor_only = true; // write packages, never parse them
    use_cache(&mut graph);
    graph.parse_stof_src(&src.join("\n"), None, Profile::default()).map_err(|error| error.to_string())?;
    graph.load(None).map(|_| ()).map_err(|error| error.to_string())
}


#[derive(Debug, Clone)]
/// A package one of the dependencies needs.
pub struct Candidate {
    pub line: DepLine,
    pub version: Option<Version>,
    /// Who needs it: "pkg.stof", or the package that does ("@formata/tools@1.0.0").
    pub by: String,
    pub direct: bool,
}


/// The dependencies of pkg.stof's dependencies, and theirs: one package for each name (the highest version required;
/// see `pick`). Only the dependencies of the packages that win are followed.
pub fn resolve(direct: &[DepLine]) -> Result<BTreeMap<String, Candidate>, String> {
    let mut winners: Option<BTreeMap<String, Candidate>> = None;
    let mut brought: HashMap<String, Vec<DepLine>> = HashMap::new(); // each file's lines, by its sha256 (read once)
    for _ in 0..16 {
        let mut candidates: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
        let mut queue: VecDeque<(DepLine, String, bool)> = direct.iter().map(|line| (line.clone(), "pkg.stof".to_string(), true)).collect();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        while let Some((line, by, is_direct)) = queue.pop_front() {
            let Some((name, version)) = line.package() else { continue };
            if !seen.insert((name.clone(), line.sha256.clone())) { continue; }
            candidates.entry(name.clone()).or_default().push(Candidate { line: line.clone(), version: version.clone(), by, direct: is_direct });
            if let Some(winners) = &winners {
                if winners.get(&name).is_some_and(|winner| winner.line.sha256 != line.sha256) { continue; } // a loser's dependencies don't count
            }
            if !brought.contains_key(&line.sha256) {
                let bytes = fetch_pinned(&line)?;
                if let (Some(version), "pkg") = (&version, line.file_format().as_str()) {
                    if let Some(declared) = StofPackageFormat::declared_version(&bytes) {
                        if Version::parse(&declared).ok().as_ref() != Some(version) {
                            return Err(format!("{} ('{}'): its pkg.stof says it's version {declared}, not {version}", line.label(), line.url));
                        }
                    }
                }
                brought.insert(line.sha256.clone(), nested_lines(&bytes, &line.file_format()).into_iter().filter(|nested| nested.package().is_some()).collect());
            }
            for nested in &brought[&line.sha256] {
                queue.push_back((nested.clone(), line.label(), false));
            }
        }
        let picked = pick(&candidates)?;
        let stable = winners.as_ref().is_some_and(|winners| winners.len() == picked.len() && winners.iter().all(|(name, winner)| picked.get(name).is_some_and(|other| other.line.sha256 == winner.line.sha256)));
        winners = Some(picked);
        if stable { break; }
    }
    Ok(winners.unwrap_or_default())
}


/// One package for each name, the way a document loads them: the highest version required (compatible versions only,
/// and one version is one file). Without versions, pkg.stof's own pin, or the one file they all pin.
pub fn pick(candidates: &BTreeMap<String, Vec<Candidate>>) -> Result<BTreeMap<String, Candidate>, String> {
    let mut winners = BTreeMap::new();
    for (name, all) in candidates {
        let versioned: Vec<&Candidate> = all.iter().filter(|candidate| candidate.version.is_some()).collect();
        let winner = if !versioned.is_empty() {
            for a in &versioned {
                for b in &versioned {
                    let (va, vb) = (a.version.as_ref().unwrap(), b.version.as_ref().unwrap());
                    if !va.compatible(vb) {
                        return Err(format!("@{name}: {} needs {va} and {} needs {vb}, which aren't compatible ({} and {}), and a document has one version of a package", a.by, b.by, va.series(), vb.series()));
                    }
                    if va == vb && a.line.sha256 != b.line.sha256 {
                        return Err(format!("@{name}@{va}: {} pins '{}' and {} pins '{}', different files for the same version (a release changed, or a pin is wrong)", a.by, a.line.url, b.by, b.line.url));
                    }
                }
            }
            (*versioned.iter().max_by(|a, b| a.version.cmp(&b.version)).unwrap()).clone()
        } else if let Some(direct) = all.iter().find(|candidate| candidate.direct) {
            direct.clone()
        } else if all.iter().all(|candidate| candidate.line.sha256 == all[0].line.sha256) {
            all[0].clone()
        } else {
            let pins: Vec<String> = all.iter().map(|candidate| format!("{} pins '{}'", candidate.by, candidate.line.url)).collect();
            return Err(format!("@{name}: different files without versions ({}): pin it in pkg.stof (stof add), or give the dependencies versions", pins.join(", ")));
        };
        winners.insert(name.clone(), winner);
    }
    Ok(winners)
}


/// The dependency lines a package brings: its pkg.stof's (a .pkg), or its own (a .stof file). Other formats: none.
pub fn nested_lines(bytes: &[u8], format: &str) -> Vec<DepLine> {
    match format {
        "pkg" => StofPackageFormat::file(bytes, "pkg.stof").and_then(|pkg| std::str::from_utf8(&pkg).ok().map(dep_lines)).unwrap_or_default(),
        "stof" => std::str::from_utf8(bytes).map(dep_lines).unwrap_or_default(),
        _ => vec![],
    }
}


/// A dependency's bytes, checked against its pin: from the cache, or fetched (then cached).
pub fn fetch_pinned(line: &DepLine) -> Result<Vec<u8>, String> {
    let cache = cache_dir().map(DirImportCache::new);
    if let Some(cache) = &cache {
        if let Some(bytes) = cache.get(&line.sha256) {
            if sha256(&bytes) == line.sha256 { return Ok(bytes.to_vec()); }
        }
    }
    let bytes = fetch(&line.url, &line.headers()?).map_err(|error| format!("{}: {error}", line.label()))?;
    let actual = sha256(&bytes);
    if actual != line.sha256 {
        return Err(format!("{} ('{}'): its sha256 is {actual}, not the pinned {} (the file changed, or the pin is wrong)", line.label(), line.url, line.sha256));
    }
    keep(&line.sha256, &bytes);
    Ok(bytes)
}


/// Put checked bytes in the cache.
pub fn keep(sha256: &str, bytes: &[u8]) {
    if let Some(dir) = cache_dir() {
        DirImportCache::new(dir).put(sha256, &bytes.to_vec().into());
    }
}


/// The bytes at a URL (fetched with Stof's own Http, as a document would) or in a file.
pub fn read_source(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        fetch(source, &[]).map_err(|error| format!("{source}: {error}"))
    } else {
        fs::read(source).map_err(|error| format!("{source}: {error}"))
    }
}


/// Fetch a URL with headers (Stof's own Http, as a document would).
pub fn fetch(url: &str, headers: &[(String, String)]) -> Result<Vec<u8>, String> {
    let mut graph = Graph::default();
    graph.allow_http();
    graph.allow_private_network();
    graph.max_memory = None;
    graph.parse_stof_src(r#"
        fn get(url: str, headers: map) -> blob {
            const res = await Http::fetch(url, headers = headers);
            if (res.get('error') != null) throw(res.get('error'));
            if (!res.get('ok')) throw(`the server answered ${res.get('status')}`);
            res.get('bytes')
        }
    "#, None, Profile::default()).map_err(|error| error.to_string())?;
    let mut map = imbl::OrdMap::default();
    for (key, value) in headers {
        map.insert(stof::runtime::Item::new(Val::from(key.as_str())), stof::runtime::Item::new(Val::from(value.as_str())));
    }
    match graph.call("get", None, vec![Val::from(url), Val::Map(map)]) {
        Ok(Val::Blob(bytes)) => Ok(bytes.to_vec()),
        Ok(_) => Err("no body".into()),
        Err(error) => Err(error.to_string()),
    }
}


/// The sha256 of bytes, in hexadecimal (as `import` pins it).
pub fn sha256(bytes: &[u8]) -> String {
    sha256_hex(bytes).to_string()
}


/// A package name as `import` takes it, without the '@' (Ex. "formata/intent"): plain names separated by '/'.
pub fn package_name(name: &str) -> Result<String, String> {
    let name = name.trim().trim_start_matches('@');
    let plain = |part: &&str| !part.is_empty() && *part != "." && *part != ".." && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if name.is_empty() || !name.split('/').collect::<Vec<_>>().iter().all(plain) {
        return Err(format!("'{name}' isn't a package name (Ex. 'formata/intent': names of letters, digits, '_', '-', and '.', separated by '/')"));
    }
    Ok(name.to_string())
}


/// The default package name for a URL: its file's name without the extension (Ex. ".../intent.stof" is "intent"). A
/// GitHub release's file is the repository's owner and the file's name, without a version (Ex.
/// ".../formata/intent/releases/download/v1.4.0/intent-1.4.0.pkg" is "formata/intent").
pub fn name_from_url(url: &str) -> Result<String, String> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let path = path.split_once("://").map(|(_, rest)| rest).unwrap_or(path); // without the scheme
    let path = path.split_once('/').map(|(_, path)| path).unwrap_or_default(); // without the host
    let file = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let mut stem = file.split('.').next().unwrap_or_default().to_string();
    let release = release_parts(url);
    if let Some(release) = &release {
        // the file's name without its version (Ex. "intent-1.4.0.pkg"): the stem, up to the version
        let version = release.tag.trim_start_matches(['v', 'V']);
        for sep in ["-v", "_v", "-", "_"] {
            if let Some(index) = file.find(&format!("{sep}{version}")) { stem = file[..index].to_string(); break; }
        }
    }
    let name = match &release {
        Some(release) if !stem.is_empty() => format!("{}/{stem}", release.owner),
        _ => stem,
    };
    package_name(&name).map_err(|_| format!("can't name a package from '{url}': give it a name (stof add <url> <name>)"))
}


/// A GitHub release's file URL (".../<owner>/<repo>/releases/download/<tag>/<file>", on any host), for its name and
/// version.
pub fn release_parts(url: &str) -> Option<crate::github::ReleaseFile> {
    let path = url.split(['?', '#']).next()?;
    let (_, rest) = path.split_once("://")?;
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).skip(1).collect();
    if parts.len() != 6 || parts[2] != "releases" || parts[3] != "download" { return None; }
    Some(crate::github::ReleaseFile { api: String::new(), owner: parts[0].into(), repo: parts[1].into(), tag: parts[4].into(), name: parts[5].into() })
}


/// The version a package's pkg.stof gives (`version: '1.4.0'`), from its .pkg bytes.
pub fn pkg_version(bytes: &[u8]) -> Option<Version> {
    Version::parse(&StofPackageFormat::declared_version(bytes)?).ok()
}


/// An environment variable's name (letters, digits, and '_', not starting with a digit).
pub fn is_identifier(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}


/// Add a package's pkg.stof to a document that's one of its files (in a root of its own, so it can't replace the
/// document's data), so `load` runs its #[load] functions, as it does when the package directory is run (Ex. its
/// dependencies, imported from stof/, where `stof install` wrote them).
pub fn add_pkg_lines(graph: &mut Graph, dir: &Path) -> Result<(), String> {
    let Some(pkg) = pkg_file(dir) else { return Ok(()) };
    let root = graph.insert_root("__pkg__");
    graph.file_import("stof", &pkg.to_string_lossy(), Some(root), &Profile::default()).map_err(|error| format!("{}: {error}", pkg.display()))
}


/// The #[load] function's name for a package: its last part as an identifier (Ex. "formata/intent-v2" is
/// "intent_v2").
pub fn function_name(package: &str) -> String {
    let last = package.rsplit('/').next().unwrap_or(package);
    let mut name: String = last.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if name.chars().next().is_none_or(|c| c.is_ascii_digit()) { name.insert(0, '_'); }
    name
}


/// A dependency line: `#[load] fn name() { await import('url', 'sha256', 'into'); }` (awaited, so a failed import
/// fails the load). A package's `into` can have a version ('@formata/intent@1.4.0'). A private one also has its format
/// and headers that read a token from the environment when it loads (`token`: the variable's name, never its value),
/// and a dependency of a dependency that `stof install` pinned ends with `// indirect`.
#[derive(Debug, Clone, PartialEq)]
pub struct DepLine {
    pub function: String,
    pub url: String,
    pub sha256: String,
    pub into: String,
    pub format: Option<String>,
    pub token: Option<String>,
    pub indirect: bool,
}
impl DepLine {
    pub fn new(function: String, url: String, sha256: String, into: String) -> Self {
        Self { function, url, sha256, into, format: None, token: None, indirect: false }
    }

    pub fn text(&self) -> String {
        let mut args = format!("'{}', '{}', '{}'", self.url, self.sha256, self.into);
        if self.format.is_some() || self.token.is_some() {
            match &self.format { Some(format) => args.push_str(&format!(", '{format}'")), None => args.push_str(", null") }
        }
        if let Some(token) = &self.token {
            args.push_str(&format!(", headers = {{ 'Accept': 'application/octet-stream', 'Authorization': 'Bearer ' + env('{token}') }}"));
        }
        let indirect = if self.indirect { " // indirect" } else { "" };
        format!("#[load] fn {}() {{ await import({args}); }}{indirect}", self.function)
    }

    /// A package's name and version ('@formata/intent@1.4.0' is ("formata/intent", 1.4.0)), or None for another
    /// destination (Ex. 'root.deps.x').
    pub fn package(&self) -> Option<(String, Option<Version>)> {
        if !self.into.starts_with('@') { return None; }
        split_package(&self.into).ok()
    }

    /// The package's name, without the version (Ex. "formata/intent").
    pub fn package_name(&self) -> Option<String> {
        self.package().map(|(name, _)| name)
    }

    /// The format its bytes are in: the given one, else the URL's file extension, else stof.
    pub fn file_format(&self) -> String {
        if let Some(format) = &self.format { return format.clone(); }
        let path = self.url.split(['?', '#']).next().unwrap_or_default();
        let file = path.rsplit('/').next().unwrap_or_default();
        match file.rsplit_once('.') {
            Some((_, ext)) if !ext.is_empty() => ext.to_ascii_lowercase(),
            _ => "stof".into(),
        }
    }

    /// The request headers it needs (a token from the environment), or an error when the variable isn't set.
    pub fn headers(&self) -> Result<Vec<(String, String)>, String> {
        match &self.token {
            None => Ok(vec![]),
            Some(token) => Ok(token_headers(token)?),
        }
    }

    /// "@formata/intent@1.4.0", for messages.
    pub fn label(&self) -> String {
        if self.into.starts_with('@') { self.into.clone() } else { self.url.clone() }
    }
}

/// The headers for a private download: the file's bytes, with a token from this environment variable.
pub fn token_headers(token: &str) -> Result<Vec<(String, String)>, String> {
    let value = std::env::var(token).map_err(|_| format!("{token} isn't set (the token for a private dependency)"))?;
    Ok(vec![("Accept".into(), "application/octet-stream".into()), ("Authorization".into(), format!("Bearer {value}"))])
}

/// A dependency line: the block form `stof add` writes (and the expression form, `-> bool await import(..)`), with
/// an optional format and token headers, and `// indirect`. Compiled once.
static DEP_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*#\[load\]\s*fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(\s*\)\s*(?:\{\s*|->\s*\w+\s*)await\s+import\(\s*'([^'\\]*)'\s*,\s*'([0-9a-fA-F]{64})'\s*,\s*'([^'\\]*)'\s*(?:,\s*(?:'([^'\\]*)'|null)\s*)?(?:,\s*headers\s*=\s*\{\s*'Accept'\s*:\s*'application/octet-stream'\s*,\s*'Authorization'\s*:\s*'Bearer '\s*\+\s*env\(\s*'([A-Za-z_][A-Za-z0-9_]*)'\s*\)\s*\}\s*)?\)\s*;?\s*\}?\s*;?\s*(//\s*indirect\s*)?$"#).unwrap()
});

/// A line of Stof source as a dependency line, if it's one (the one-line form `stof add` writes).
pub fn dep_line(line: &str) -> Option<DepLine> {
    DEP_REGEX.captures(line.trim_end_matches('\r')).map(|caps| DepLine {
        function: caps[1].to_string(),
        url: caps[2].to_string(),
        sha256: caps[3].to_ascii_lowercase(),
        into: caps[4].to_string(),
        format: caps.get(5).map(|format| format.as_str().to_string()),
        token: caps.get(6).map(|token| token.as_str().to_string()),
        indirect: caps.get(7).is_some(),
    })
}

/// The dependency lines in Stof source.
pub fn dep_lines(src: &str) -> Vec<DepLine> {
    src.lines().filter_map(dep_line).collect()
}


/// Add a dependency line to a file, or replace the one with the same destination (Ex. a new version). A different
/// dependency with the same function name is an error. Keeps the file's line endings.
pub fn write_dep(file: &Path, dep: &DepLine) -> Result<bool, String> {
    let src = fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut replaced = false;
    let mut lines: Vec<String> = Vec::new();
    for line in src.split('\n') {
        let bare = line.trim_end_matches('\r');
        if let Some(existing) = dep_line(bare) {
            if same_destination(&existing.into, &dep.into) {
                if !replaced { lines.push(dep.text()); replaced = true; }
                continue;
            }
            if existing.function == dep.function {
                return Err(format!("{} already has a dependency named {} (for '{}'): remove it first, or give this one another name", file.display(), existing.function, existing.into));
            }
        }
        lines.push(bare.to_string());
    }
    if !replaced {
        while lines.last().is_some_and(|line| line.trim().is_empty()) { lines.pop(); }
        lines.push(dep.text());
    }
    let mut out = lines.join(newline);
    out.push_str(newline);
    fs::write(file, out).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(replaced)
}


/// Do these destinations name the same place: the same package (whatever the versions), or the same path?
pub fn same_destination(a: &str, b: &str) -> bool {
    if a.starts_with('@') && b.starts_with('@') {
        let name = |into: &str| split_package(into).map(|(name, _)| name).unwrap_or_else(|_| into.to_string());
        name(a) == name(b)
    } else {
        a == b
    }
}


/// Remove the dependency lines for a name (the function's name, or its destination) from a file. Returns the removed
/// lines (none if it wasn't there).
pub fn remove_dep(file: &Path, matches: impl Fn(&DepLine) -> bool) -> Result<Vec<DepLine>, String> {
    let src = fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut removed = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    for line in src.split('\n') {
        let bare = line.trim_end_matches('\r');
        if let Some(dep) = dep_line(bare) {
            if matches(&dep) { removed.push(dep); continue; }
        }
        lines.push(bare);
    }
    if !removed.is_empty() {
        fs::write(file, lines.join(newline)).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    Ok(removed)
}


/// Remove a package's files from the package directory (stof/<name>.<ext>, or stof/<name>/), and the directories
/// left empty under it. Returns the paths removed.
pub fn remove_package_files(package: &str) -> Result<Vec<PathBuf>, String> {
    let path = Path::new(PACKAGE_DIR).join(package);
    let mut removed = Vec::new();
    if path.is_dir() {
        fs::remove_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        removed.push(path.clone());
    }
    let (Some(parent), Some(stem)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else { return Ok(removed); };
    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.path().is_file() && name.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.')) {
                fs::remove_file(entry.path()).map_err(|error| format!("{}: {error}", entry.path().display()))?;
                removed.push(entry.path());
            }
        }
    }
    // the directories it was in, if nothing else is there (not the package directory itself)
    let mut dir = parent.to_path_buf();
    while dir != Path::new(PACKAGE_DIR) && dir.starts_with(PACKAGE_DIR) {
        if fs::read_dir(&dir).map(|mut entries| entries.next().is_none()).unwrap_or(false) {
            let _ = fs::remove_dir(&dir);
        } else {
            break;
        }
        match dir.parent() { Some(up) => dir = up.to_path_buf(), None => break }
    }
    Ok(removed)
}


/// The document a package starts with: the first file its pkg.stof imports (where `--embed` puts dependencies).
pub fn entry_file(dir: &Path) -> Result<PathBuf, String> {
    let Some(pkg) = pkg_file(dir) else {
        return Err(format!("no pkg.stof in {} (stof init makes one, or give a file with --file)", dir.display()));
    };
    let mut graph = Graph::default();
    graph.allow_system();
    graph.file_import("stof", &pkg.to_string_lossy(), None, &Profile::default()).map_err(|error| format!("{}: {error}", pkg.display()))?;
    let first = Runtime::call_source(&mut graph, r#"
        fn entry() -> str {
            let first = root.import ?? null;
            if (typeof first == 'list' || typeof first == 'tup' || typeof first == 'set') first = first.len() > 0 ? first[0] : null;
            if (typeof first == 'obj') first = first.path ?? null;
            first == null ? '' : str(first)
        }
    "#, None, vec![]).map_err(|error| format!("{}: {error}", pkg.display()))?;
    match first {
        Val::Str(path) if !path.is_empty() => Ok(dir.join(path.as_str())),
        _ => Err(format!("{} doesn't import a file (its 'import' field) for --embed to add to: give one with --file", pkg.display())),
    }
}


/// `stof init`: a pkg.stof (and a main.stof to start with, if there isn't one).
pub fn init(dir: &Path, name: Option<String>) -> Result<Vec<PathBuf>, String> {
    if pkg_file(dir).is_some() {
        return Err(format!("{} already has a pkg.stof", dir.display()));
    }
    fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let name = match name {
        Some(name) => name,
        None => std::path::absolute(dir).ok().and_then(|dir| dir.file_name().map(|name| name.to_string_lossy().to_string())).unwrap_or_else(|| "package".into()),
    };
    let name = name.replace('\\', "").replace('\'', "");
    let mut created = Vec::new();
    let pkg = dir.join("pkg.stof");
    fs::write(&pkg, format!(r#"// A Stof package: `stof run`, `stof test`, and `stof pkg` start here.
name: '{name}'
version: '0.1.0'
import: 'main.stof'

// Dependencies: `stof add <url>` adds a pinned #[load] line below, and `stof install` writes it to stof/,
// where `import '@name'` reads it.
"#)).map_err(|error| format!("{}: {error}", pkg.display()))?;
    created.push(pkg);
    let main = dir.join("main.stof");
    if !main.exists() {
        fs::write(&main, "#[main]\nfn main() {\n    pln('Hello, Stof!');\n}\n").map_err(|error| format!("{}: {error}", main.display()))?;
        created.push(main);
    }
    Ok(created)
}


/// The recorded imports in a loaded document: (where it went, sha256, url), in path order.
pub fn imported(graph: &mut Graph) -> Result<Vec<(String, String, String)>, String> {
    let list = Runtime::call_source(graph, "fn list() -> list imported().map((dep: map): list => [dep.get('into').path(), dep.get('sha256'), dep.get('url')])", None, vec![])
        .map_err(|error| error.to_string())?;
    let mut rows = Vec::new();
    if let Val::List(items) = list {
        for item in items.iter() {
            if let Val::List(cols) = item.read().clone() {
                let col = |i: usize| cols.get(i).map(|val| val.read().to_string()).unwrap_or_default();
                rows.push((col(0), col(1), col(2)));
            }
        }
    }
    Ok(rows)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(package_name("@formata/intent").unwrap(), "formata/intent");
        assert_eq!(package_name("intent").unwrap(), "intent");
        for bad in ["", "@", "../x", "a//b", "a/../b", "a b", "a\\b", "/abs"] { assert!(package_name(bad).is_err(), "{bad}"); }
        assert_eq!(name_from_url("https://example.com/pkgs/intent.stof?v=2").unwrap(), "intent");
        assert_eq!(name_from_url("https://example.com/pkgs/intent-v2.bstf").unwrap(), "intent-v2");
        assert!(name_from_url("https://example.com/").is_err());
        assert_eq!(function_name("formata/intent-v2"), "intent_v2");
        assert_eq!(function_name("2fa"), "_2fa");
    }

    #[test]
    fn lines() {
        let hash = "a".repeat(64);
        let src = format!("name: 'x'\r\n#[load] fn intent() {{ await import('https://e.com/i.stof', '{hash}', '@formata/intent'); }}\r\n#[load] fn other() {{ pln('not one'); }}\r\n#[load] fn expr() -> bool await import('https://e.com/e.stof', '{hash}', 'root.e')\r\n");
        let deps = dep_lines(&src);
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[0].function, "intent");
        assert_eq!(deps[0].into, "@formata/intent");
        assert_eq!(deps[0].text(), format!("#[load] fn intent() {{ await import('https://e.com/i.stof', '{hash}', '@formata/intent'); }}"));
        assert_eq!(deps[1].into, "root.e");

        // a version, a format and token, and an indirect pin: written and read back the same
        let mut line = DepLine::new("secret".into(), "https://api.github.com/repos/o/r/releases/assets/7".into(), hash.clone(), "@o/secret@1.0.0-rc.1".into());
        line.format = Some("pkg".into());
        line.token = Some("GITHUB_TOKEN".into());
        line.indirect = true;
        let read = dep_lines(&line.text());
        assert_eq!(read, vec![line.clone()], "{}", line.text());
        assert_eq!(line.package(), Some(("o/secret".into(), Version::parse("1.0.0-rc.1").ok())));
        line.format = None;
        assert!(line.text().contains("'@o/secret@1.0.0-rc.1', null, headers = {"));
        assert_eq!(dep_lines(&line.text()), vec![line.clone()]);
        let plain = DepLine::new("x".into(), "https://e.com/x.bstf".into(), hash.clone(), "@x".into());
        assert_eq!(plain.file_format(), "bstf");
        assert_eq!(dep_lines(&plain.text()), vec![plain]);
        assert!(same_destination("@formata/intent@1.2.0", "@formata/intent@1.4.0") && same_destination("@a", "@a@1.0.0") && !same_destination("@a", "@b") && same_destination("root.x", "root.x"));
    }

    #[test]
    fn release_names() {
        assert_eq!(name_from_url("https://github.com/formata/intent/releases/download/v1.4.0/intent.pkg").unwrap(), "formata/intent");
        assert_eq!(name_from_url("https://github.com/formata/intent/releases/download/v1.4.0/intent-1.4.0.pkg").unwrap(), "formata/intent");
        assert_eq!(name_from_url("https://github.com/formata/limitr/releases/download/1.4.0/policy-v1.4.0.bstf").unwrap(), "formata/policy");
        assert!(is_identifier("GITHUB_TOKEN") && is_identifier("_x1") && !is_identifier("1x") && !is_identifier("A-B") && !is_identifier(""));
    }
}
