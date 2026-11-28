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

//! Dependency commands (init, add, remove, install, update, outdated, hash, imported, pkg) and loading before run and
//! test, run as the `stof` binary in a temporary project against a local server (and a fake GitHub API).

use std::{collections::HashMap, fs, io::{Read, Write}, net::TcpListener, path::{Path, PathBuf}, process::Command, sync::{atomic::{AtomicUsize, Ordering}, Arc, Mutex}, thread};
use stof::{model::{Graph, Profile}, runtime::Val};


/// A tiny HTTP server: path -> body, counting requests per path (and keeping the last request's head for each).
struct Server {
    base: String,
    hits: Arc<Mutex<HashMap<String, usize>>>,
    heads: Arc<Mutex<HashMap<String, String>>>,
}
impl Server {
    fn start(routes: Vec<(&str, &str)>) -> Self {
        let routes: Vec<(String, Vec<u8>)> = routes.into_iter().map(|(path, body)| (path.to_string(), body.as_bytes().to_vec())).collect();
        Self::start_with(move |_| routes)
    }
    /// Routes made knowing the server's base url (for packages that import from it).
    fn start_with(make: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: Arc<HashMap<String, Vec<u8>>> = Arc::new(make(&base).into_iter().collect());
        let hits = Arc::new(Mutex::new(HashMap::new()));
        let heads = Arc::new(Mutex::new(HashMap::new()));
        let counter = hits.clone();
        let seen = heads.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let routes = routes.clone();
                let counter = counter.clone();
                let seen = seen.clone();
                thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf) { Ok(0) | Err(_) => return, Ok(n) => request.extend_from_slice(&buf[..n]) }
                    }
                    let head = String::from_utf8_lossy(&request).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    *counter.lock().unwrap().entry(path.clone()).or_insert(0) += 1;
                    seen.lock().unwrap().insert(path.clone(), head.to_ascii_lowercase());
                    // the API answers JSON for the same path when asked for it (Ex. an asset's details, or its bytes)
                    let json = head.to_ascii_lowercase().contains("accept: application/vnd.github+json");
                    let route = if json { routes.get(&format!("{path}#json")).or_else(|| routes.get(&path)) } else { routes.get(&path) };
                    let (status, body) = match route { Some(body) => (200, body.clone()), None => (404, b"not found".to_vec()) };
                    let ctype = if body.starts_with(b"[") || body.starts_with(b"{\"") { "application/json" } else { "text/plain" };
                    let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                });
            }
        });
        Self { base, hits, heads }
    }
    fn hits(&self, path: &str) -> usize { *self.hits.lock().unwrap().get(path).unwrap_or(&0) }
    fn head(&self, path: &str) -> String { self.heads.lock().unwrap().get(path).cloned().unwrap_or_default() }
    fn url(&self, path: &str) -> String { format!("{}{path}", self.base) }
}


/// A temporary project directory (no dots in its path: package paths split on them), removed when it's done.
struct Project { dir: PathBuf }
impl Project {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let dir = std::env::temp_dir().join(format!("stofcli{}x{}x{nanos}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    /// Run the stof binary here (its own cache directory, no colors). Returns (success, stdout + stderr).
    fn stof(&self, args: &[&str]) -> (bool, String) {
        self.stof_env(args, &[])
    }
    /// Run the stof binary here with environment variables (Ex. STOF_GITHUB_API).
    fn stof_env(&self, args: &[&str], vars: &[(&str, &str)]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_stof"));
        command.args(args).current_dir(&self.dir).env("STOF_CACHE_DIR", self.dir.join("cache")).env("NO_COLOR", "1").env_remove("STOF_GITHUB_API").env_remove("GITHUB_TOKEN");
        for (name, value) in vars { command.env(name, value); }
        let out = command.output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }
    fn ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.stof(args);
        assert!(ok, "stof {} failed:\n{out}", args.join(" "));
        out
    }
    fn fails(&self, args: &[&str]) -> String {
        let (ok, out) = self.stof(args);
        assert!(!ok, "stof {} should have failed:\n{out}", args.join(" "));
        out
    }
    fn ok_env(&self, args: &[&str], vars: &[(&str, &str)]) -> String {
        let (ok, out) = self.stof_env(args, vars);
        assert!(ok, "stof {} failed:\n{out}", args.join(" "));
        out
    }
    fn fails_env(&self, args: &[&str], vars: &[(&str, &str)]) -> String {
        let (ok, out) = self.stof_env(args, vars);
        assert!(!ok, "stof {} should have failed:\n{out}", args.join(" "));
        out
    }
    fn path(&self, rest: &str) -> PathBuf { self.dir.join(rest) }
    fn read(&self, rest: &str) -> String { fs::read_to_string(self.path(rest)).unwrap() }
    fn write(&self, rest: &str, content: &str) {
        let path = self.path(rest);
        if let Some(parent) = path.parent() { fs::create_dir_all(parent).unwrap(); }
        fs::write(path, content).unwrap();
    }
}
impl Drop for Project {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.dir); }
}

fn sha(text: &str) -> String {
    let mut graph = Graph::default();
    graph.parse_stof_src("fn hash(text: str) -> str sha256(text)", None, Profile::default()).unwrap();
    match graph.call("hash", None, vec![Val::from(text)]).unwrap() { Val::Str(hash) => hash.to_string(), other => panic!("{other:?}") }
}

const GREET: &str = "fn greet() -> str 'hi from greet'\n";
const GREET2: &str = "fn greet() -> str 'hi from greet 2'\n";
const TOOLS: &str = "tools: { fn shout(text: str) -> str text.upper() }\n";
const WITH_LOAD: &str = "#[init] fn ran() { pln('PACKAGE CODE RAN'); }\nfn greet() -> str 'hi'\n";

fn server() -> Server {
    Server::start(vec![("/greet.stof", GREET), ("/v2/greet.stof", GREET2), ("/tools.stof", TOOLS), ("/runs.stof", WITH_LOAD)])
}


#[test]
/// init makes a package that runs; a second init is an error.
fn init() {
    let project = Project::new();
    let out = project.ok(&["init", "--name", "demo"]);
    assert!(out.contains("pkg.stof") && out.contains("main.stof"), "{out}");
    assert!(project.read("pkg.stof").contains("name: 'demo'"));
    assert!(project.ok(&["run"]).contains("Hello, Stof!"));
    assert!(project.fails(&["init"]).contains("already has a pkg.stof"));
}


#[test]
/// add pins a dependency in pkg.stof and writes it to stof/; run reinstalls it from the cache; add again updates the
/// pin; remove takes the line and the files.
fn add_run_remove() {
    let server = server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "import '@lib/greet'\n#[main] fn main() { pln(self.greet()); }\n");

    let out = project.ok(&["add", &server.url("/greet.stof"), "lib/greet"]);
    assert!(out.contains("added @lib/greet"), "{out}");
    let line = format!("#[load] fn greet() {{ await import('{}', '{}', '@lib/greet'); }}", server.url("/greet.stof"), sha(GREET));
    assert!(project.read("pkg.stof").contains(&line), "{}", project.read("pkg.stof"));
    assert_eq!(project.read("stof/lib/greet.stof"), GREET);
    assert!(project.ok(&["run"]).contains("hi from greet"));
    assert_eq!(server.hits("/greet.stof"), 1, "add fetches it to pin it (and caches it), then installs it from the cache");

    // gone from stof/: run installs it again, from the cache
    fs::remove_dir_all(project.path("stof")).unwrap();
    assert!(project.ok(&["run"]).contains("hi from greet"));
    assert_eq!(server.hits("/greet.stof"), 1, "from the cache");
    project.ok(&["install"]);
    assert_eq!(server.hits("/greet.stof"), 1, "installed already");

    // a new version: the same name, so the line is replaced
    let out = project.ok(&["add", &server.url("/v2/greet.stof"), "lib/greet"]);
    assert!(out.contains("updated @lib/greet"), "{out}");
    assert_eq!(project.read("pkg.stof").matches("await import(").count(), 1);
    assert!(project.ok(&["run"]).contains("hi from greet 2"));

    let out = project.ok(&["remove", "lib/greet"]);
    assert!(out.contains("removed @lib/greet"), "{out}");
    assert!(!project.read("pkg.stof").contains("await import("));
    assert!(!project.path("stof/lib").exists(), "its files, and the directory they left empty");
    assert!(project.fails(&["remove", "lib/greet"]).contains("no dependency"));
}


#[test]
/// install writes packages without running them; a wrong pin fails it.
fn install() {
    let server = server();
    let project = Project::new();
    project.ok(&["init"]);
    let pkg = project.read("pkg.stof");
    project.write("pkg.stof", &format!("{pkg}#[load] fn runs() {{ await import('{}', '{}', '@runs'); }}\n", server.url("/runs.stof"), sha(WITH_LOAD)));
    let out = project.ok(&["install"]);
    assert!(!out.contains("PACKAGE CODE RAN"), "installing runs none of it:\n{out}");
    assert_eq!(project.read("stof/runs.stof"), WITH_LOAD);

    project.write("pkg.stof", &format!("{pkg}#[load] fn runs() {{ await import('{}', '{}', '@runs2'); }}\n", server.url("/runs.stof"), "a".repeat(64)));
    let out = project.fails(&["install"]);
    assert!(out.contains("not the pinned"), "{out}");
    assert!(!project.path("stof/runs2.stof").exists());
}


#[test]
/// --embed puts the line in the document: run loads it into the graph (and caches it); imported lists it; remove
/// --embed takes the line out.
fn embed() {
    let server = server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root.deps.tools.tools.shout('loud')); }\n");
    let out = project.ok(&["add", "--embed", &server.url("/tools.stof")]);
    assert!(out.contains("added root.deps.tools"), "{out}");
    assert!(project.read("main.stof").contains(&format!("#[load] fn tools() {{ await import('{}', '{}', 'root.deps.tools'); }}", server.url("/tools.stof"), sha(TOOLS))));
    assert!(!project.path("stof/tools.stof").exists(), "embedded: nothing written to stof/");

    assert!(project.ok(&["run"]).contains("LOUD"));
    let out = project.ok(&["imported"]);
    assert!(out.contains("root.deps.tools") && out.contains(&sha(TOOLS)[..12]) && out.contains("/tools.stof"), "{out}");
    let fetched = server.hits("/tools.stof");
    assert!(project.ok(&["run"]).contains("LOUD"));
    assert_eq!(server.hits("/tools.stof"), fetched, "from the cache");

    // where it goes, and the file it goes in
    project.write("other.stof", "#[main] fn main() { pln(root.helpers.tools.shout('x')); }\n");
    project.ok(&["add", "--embed", "--file", "other.stof", "--into", "root.helpers", &server.url("/tools.stof"), "tools"]);
    assert!(project.read("other.stof").contains("'root.helpers'); }"));
    assert!(project.ok(&["run", "other.stof"]).contains('X'));

    let out = project.ok(&["remove", "--embed", "tools"]);
    assert!(out.contains("removed root.deps.tools"), "{out}");
    assert!(!project.read("main.stof").contains("await import("));
    assert!(project.read("other.stof").contains("await import("), "only the document it was asked to change");
}


#[test]
/// --no-load skips installing and loading.
fn no_load() {
    let server = server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root?.deps?.tools?.tools?.shout('loud') ?? 'not loaded'); }\n");
    project.ok(&["add", "--embed", &server.url("/tools.stof")]);
    assert!(project.ok(&["run", "--no-load"]).contains("not loaded"));
    assert!(project.ok(&["run"]).contains("LOUD"));
}


#[test]
/// test installs and loads first, like run.
fn test_command() {
    let server = server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "import '@greet'\n#[test] fn greets() { assert_eq(self.greet(), 'hi from greet'); }\n");
    project.ok(&["add", &server.url("/greet.stof")]);
    fs::remove_dir_all(project.path("stof")).unwrap();
    project.ok(&["test"]);
}


#[test]
/// hash prints the sha256 of a URL or a file.
fn hash() {
    let server = server();
    let project = Project::new();
    assert_eq!(project.ok(&["hash", &server.url("/greet.stof")]).trim(), sha(GREET));
    project.write("local.stof", GREET);
    assert_eq!(project.ok(&["hash", "local.stof"]).trim(), sha(GREET));
    assert!(project.fails(&["hash", &server.url("/missing.stof")]).contains("404"));
}


#[test]
/// add checks its arguments: a package name, a pkg.stof (or --embed), and a URL it can fetch.
fn add_errors() {
    let server = server();
    let project = Project::new();
    assert!(project.fails(&["add", &server.url("/greet.stof")]).contains("no pkg.stof"));
    project.ok(&["init"]);
    assert!(project.fails(&["add", &server.url("/greet.stof"), "../escape"]).contains("isn't a package name"));
    assert!(project.fails(&["add", &server.url("/missing.stof")]).contains("404"));
    assert!(!project.read("pkg.stof").contains("await import("));
    project.ok(&["add", &server.url("/greet.stof")]);
    let out = project.fails(&["add", &server.url("/tools.stof"), "other/greet"]);
    assert!(out.contains("already has a dependency named greet"), "{out}");
}


/*****************************************************************************
 * Versions, dependencies of dependencies, GitHub releases, private files.
 *****************************************************************************/

const LIB12: &str = "fn version() -> str '1.2'\n";
const LIB14: &str = "fn version() -> str '1.4'\n";
const LIB20: &str = "fn version() -> str '2.0'\n";

/// A .pkg file's bytes, made the way `stof pkg` makes one (from files in a directory).
fn pkg_bytes(files: &[(&str, String)]) -> Vec<u8> {
    let project = Project::new();
    for (name, contents) in files { project.write(&format!("src/{name}"), contents); }
    let out = project.path("out.pkg");
    let created = stof::model::StofPackageFormat::create_package_file(&project.path("src").to_string_lossy(), &out.to_string_lossy(), &Default::default(), &Default::default()).unwrap();
    fs::read(created).unwrap()
}

/// Packages that share a dependency (lib): a .pkg that needs lib 1.2 (in its pkg.stof), and a .stof that needs 1.4
/// (its own line); and lib 2.0.
fn shared_server() -> Server {
    Server::start_with(|base| {
        let a = pkg_bytes(&[
            ("pkg.stof", format!("name: 'a'\nversion: '1.0.0'\nimport: 'main.stof'\n#[load] fn lib() {{ await import('{base}/lib12.stof', '{}', '@lib@1.2.0'); }}\n", sha(LIB12))),
            ("main.stof", "fn a() -> str 'a'\n".to_string()),
        ]);
        let b = format!("fn b() -> str 'b'\n#[load] fn lib() {{ await import('{base}/lib14.stof', '{}', '@lib@1.4.0'); }}\n", sha(LIB14));
        let c = format!("fn c() -> str 'c'\n#[load] fn lib() {{ await import('{base}/lib20.stof', '{}', '@lib@2.0.0'); }}\n", sha(LIB20));
        vec![
            ("/a.pkg".into(), a),
            ("/b.stof".into(), b.into_bytes()),
            ("/c.stof".into(), c.into_bytes()),
            ("/lib12.stof".into(), LIB12.as_bytes().to_vec()),
            ("/lib14.stof".into(), LIB14.as_bytes().to_vec()),
            ("/lib20.stof".into(), LIB20.as_bytes().to_vec()),
        ]
    })
}

#[test]
/// install follows dependencies of dependencies (read as text, none of their code run): it pins them in pkg.stof
/// (`// indirect`) at the highest version needed, writes them to stof/, and run loads them; removing what needed
/// them takes them out again.
fn indirect_dependencies() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "import '@tools/a'\nimport '@tools/b'\n#[main] fn main() { pln(`${self.a()} ${self.b()} ${root.version()}`); }\n");

    let out = project.ok(&["add", &server.url("/a.pkg"), "tools/a"]);
    assert!(out.contains("added @tools/a@1.0.0") && out.contains("pinned @lib@1.2.0"), "the version from its pkg.stof; its dependency pinned:\n{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains(&format!("'{}', '{}', '@lib@1.2.0'); }} // indirect", server.url("/lib12.stof"), sha(LIB12))), "{pkg}");
    assert_eq!(project.read("stof/lib.stof"), LIB12);
    assert!(project.path("stof/tools/a.pkg").exists());

    let out = project.ok(&["add", &server.url("/b.stof"), "tools/b"]);
    assert!(out.contains("added @tools/b"), "{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains("'@lib@1.4.0'); } // indirect") && !pkg.contains("@lib@1.2.0"), "the highest version needed:\n{pkg}");
    assert_eq!(pkg.matches("// indirect").count(), 1);
    assert_eq!(project.read("stof/lib.stof"), LIB14);
    project.ok(&["install"]);
    assert_eq!(project.read("pkg.stof"), pkg, "installing again changes nothing");
    assert_eq!(project.ok(&["run"]).trim(), "a b 1.4");
    assert_eq!(project.ok(&["run", "main.stof"]).trim(), "a b 1.4", "a file's package's dependencies load too");
    assert_eq!(server.hits("/lib14.stof"), 1);

    let out = project.ok(&["remove", "tools/b"]);
    assert!(out.contains("removed @tools/b"), "{out}");
    assert!(project.read("pkg.stof").contains("'@lib@1.2.0'); } // indirect"), "back to what's needed");
    assert_eq!(project.read("stof/lib.stof"), LIB12);
    assert_eq!(server.hits("/lib12.stof"), 1, "from the cache");

    let out = project.ok(&["remove", "tools/a"]);
    assert!(out.contains("removed @lib (indirect, no longer needed)"), "{out}");
    assert!(!project.read("pkg.stof").contains("await import("));
    assert!(!project.path("stof/lib.stof").exists());
}

#[test]
/// A direct pin lower than a dependency needs is raised; incompatible versions are an error (pkg.stof unchanged).
fn raised_and_conflicts() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    project.ok(&["add", &server.url("/lib12.stof"), "lib@1.2.0"]);
    assert!(project.read("pkg.stof").contains("'@lib@1.2.0'); }\n"));
    let out = project.ok(&["add", &server.url("/b.stof"), "b"]);
    assert!(out.contains("raised @lib 1.2.0 -> 1.4.0"), "{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains("#[load] fn lib() { await import(") && pkg.contains("'@lib@1.4.0'); }\n") && !pkg.contains("// indirect"), "the direct line, raised:\n{pkg}");

    let before = project.read("pkg.stof");
    let out = project.fails(&["add", &server.url("/c.stof"), "c"]);
    assert!(out.contains("@lib: ") && out.contains("aren't compatible"), "{out}");
    assert_eq!(project.read("pkg.stof"), before, "as it was");

    let out = project.fails(&["add", &server.url("/lib20.stof"), "lib@1.4"]);
    assert!(out.contains("isn't a version"), "{out}");
}

/// A fake GitHub: releases of formata/lib (1.2.0, 1.4.0, 2.0.0, a pre-release, and a draft), and a private release of
/// formata/secret (1.0.0, a .pkg) behind the API.
fn github() -> Server {
    Server::start_with(|base| {
        let release = |tag: &str, file: &str, pre: bool, draft: bool, id: u64| format!(
            r#"{{"tag_name": "{tag}", "prerelease": {pre}, "draft": {draft}, "assets": [{{"id": {id}, "name": "{file}", "browser_download_url": "{base}/formata/lib/releases/download/{tag}/{file}"}}]}}"#);
        let releases = format!("[{}, {}, {}, {}, {}, {}]",
            release("v9.0.0", "lib.stof", false, true, 9),
            release("v2.0.0", "lib.stof", false, false, 20),
            release("v1.5.0-rc.1", "lib.stof", true, false, 15),
            release("v1.4.0", "lib.stof", false, false, 14),
            release("v1.3.0", "other.stof", false, false, 13),
            release("v1.2.0", "lib.stof", false, false, 12));
        let secret = pkg_bytes(&[("pkg.stof", "version: '1.0.0'\nimport: 'main.stof'\n".to_string()), ("main.stof", "fn secret() -> str 'secret'\n".to_string())]);
        let secret2 = pkg_bytes(&[("pkg.stof", "version: '1.1.0'\nimport: 'main.stof'\n".to_string()), ("main.stof", "fn secret() -> str 'secret 1.1'\n".to_string())]);
        let secret_release = format!(r#"{{"tag_name": "v1.0.0", "prerelease": false, "draft": false, "assets": [{{"id": 7, "name": "secret.pkg", "browser_download_url": "{base}/formata/secret/releases/download/v1.0.0/secret.pkg"}}]}}"#);
        let secret_release2 = format!(r#"{{"tag_name": "v1.1.0", "prerelease": false, "draft": false, "assets": [{{"id": 8, "name": "secret.pkg", "browser_download_url": "{base}/formata/secret/releases/download/v1.1.0/secret.pkg"}}]}}"#);
        let uses_lib = format!("fn uses() -> str 'uses'\n#[load] fn lib() {{ await import('{base}/formata/lib/releases/download/v1.2.0/lib.stof', '{}', '@formata/lib@1.2.0'); }}\n", sha(LIB12));
        let secret_asset = format!(r#"{{"id": 7, "name": "secret.pkg", "browser_download_url": "{base}/formata/secret/releases/download/v1.0.0/secret.pkg"}}"#);
        vec![
            ("/repos/formata/lib/releases?per_page=100&page=1".into(), releases.into_bytes()),
            ("/formata/lib/releases/download/v1.2.0/lib.stof".into(), LIB12.as_bytes().to_vec()),
            ("/formata/lib/releases/download/v1.4.0/lib.stof".into(), LIB14.as_bytes().to_vec()),
            ("/formata/lib/releases/download/v2.0.0/lib.stof".into(), LIB20.as_bytes().to_vec()),
            ("/repos/formata/secret/releases/tags/v1.0.0".into(), secret_release.clone().into_bytes()),
            ("/repos/formata/secret/releases?per_page=100&page=1".into(), format!("[{secret_release2}, {secret_release}]").into_bytes()),
            ("/repos/formata/secret/releases/assets/7".into(), secret),
            ("/repos/formata/secret/releases/assets/8".into(), secret2),
            ("/uses-lib.stof".into(), uses_lib.into_bytes()),
            ("/assets-json".into(), secret_asset.clone().into_bytes()),
            ("/repos/formata/secret/releases/assets/7#json".into(), secret_asset.into_bytes()),
        ]
    })
}

#[test]
/// A GitHub release's file: named and versioned from its URL; outdated lists newer releases; update moves to the
/// newest compatible one (not a pre-release, a draft, or a release without the file), or with --major the newest.
fn github_update() {
    let server = github();
    let project = Project::new();
    let api = [("STOF_GITHUB_API", server.base.as_str())];
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root.version()); }\n");
    let out = project.ok_env(&["add", &server.url("/formata/lib/releases/download/v1.2.0/lib.stof")], &api);
    assert!(out.contains("added @formata/lib@1.2.0"), "named and versioned from the release:\n{out}");
    assert_eq!(project.ok(&["run"]).trim(), "1.2");

    let out = project.ok_env(&["outdated"], &api);
    assert!(out.contains("@formata/lib  1.2.0 -> 1.4.0  (latest 2.0.0)"), "{out}");

    let out = project.ok_env(&["update"], &api);
    assert!(out.contains("updated @formata/lib 1.2.0 -> 1.4.0"), "{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains(&format!("'{}', '{}', '@formata/lib@1.4.0'); }}", server.url("/formata/lib/releases/download/v1.4.0/lib.stof"), sha(LIB14))), "{pkg}");
    assert_eq!(project.ok(&["run"]).trim(), "1.4");

    let out = project.ok_env(&["update", "formata/lib"], &api);
    assert!(out.contains("is up to date (1.4.0)") && out.contains("2.0.0 is out, a new major version: stof update --major"), "{out}");
    let out = project.ok_env(&["update", "--major"], &api);
    assert!(out.contains("updated @formata/lib 1.4.0 -> 2.0.0"), "{out}");
    assert_eq!(project.ok(&["run"]).trim(), "2.0");
    assert!(project.ok_env(&["outdated"], &api).contains("everything's up to date"));

    // not a GitHub release's file
    project.ok(&["add", &server.url("/assets-json"), "plain"]);
    let out = project.ok_env(&["update", "plain"], &api);
    assert!(out.contains("can't check for updates"), "{out}");
    assert!(project.fails_env(&["update", "missing"], &api).contains("no dependency 'missing'"));
    // without STOF_GITHUB_API, only github.com is GitHub
    assert!(project.ok(&["update", "formata/lib"]).contains("can't check for updates"));
}

#[test]
/// A private dependency: fetched through the API with the token named (never written), and its format given; it
/// installs from the cache; without the token it can't be fetched.
fn private_token() {
    let server = github();
    let project = Project::new();
    let vars = [("STOF_GITHUB_API", server.base.as_str()), ("STOF_TEST_TOKEN", "s3cret")];
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root.secret()); }\n");
    let out = project.ok_env(&["add", "--token", "STOF_TEST_TOKEN", &server.url("/formata/secret/releases/download/v1.0.0/secret.pkg")], &vars);
    assert!(out.contains("added @formata/secret@1.0.0"), "{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains(&format!("await import('{}/repos/formata/secret/releases/assets/7', ", server.base)), "{pkg}");
    assert!(pkg.contains("'@formata/secret@1.0.0', 'pkg', headers = { 'Accept': 'application/octet-stream', 'Authorization': 'Bearer ' + env('STOF_TEST_TOKEN') }); }"), "{pkg}");
    assert!(!pkg.contains("s3cret"), "the token isn't written down");
    let head = server.head("/repos/formata/secret/releases/assets/7");
    assert!(head.contains("authorization: bearer s3cret") && head.contains("accept: application/octet-stream"), "{head}");
    assert_eq!(project.ok_env(&["run"], &vars).trim(), "secret");

    fs::remove_dir_all(project.path("stof")).unwrap();
    fs::remove_dir_all(project.path("cache")).unwrap();
    let out = project.fails_env(&["install"], &[("STOF_GITHUB_API", server.base.as_str())]);
    assert!(out.contains("STOF_TEST_TOKEN isn't set"), "{out}");
    assert!(project.fails(&["add", "--token", "NOT-A-NAME", &server.url("/x.stof")]).contains("isn't an environment variable's name"));
}

#[test]
/// pkg makes a .bstf too: the package parsed into one document, with pkg.stof's #[load] functions, so its
/// dependencies load wherever it goes.
fn pkg_bstf() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "fn hello() -> str 'hello'\n");
    project.ok(&["add", &server.url("/lib14.stof"), "lib@1.4.0"]);
    let out = project.ok(&["pkg", ".", "dist/tools.bstf"]);
    assert!(out.contains("created dist/tools.bstf"), "{out}");

    let bytes = fs::read(project.path("dist/tools.bstf")).unwrap();
    let mut graph = Graph::default();
    graph.allow_http_hosts([server.base.trim_start_matches("http://").to_string()]);
    graph.binary_import("bstf", bytes.into(), None, &Profile::default()).unwrap();
    graph.load(None).unwrap();
    assert_eq!(graph.call("hello", None, vec![]).unwrap(), Val::from("hello"));
    assert_eq!(graph.call("version", None, vec![]).unwrap(), Val::from("1.4"), "its dependency loaded");
    let root = graph.main_root().unwrap();
    assert!(stof::model::Field::direct_field(&graph, &root, "name").is_none(), "pkg.stof's own fields stay out");
}


#[test]
/// run and test work without a path (the working directory: its pkg.stof, else its main.stof), with a file, and
/// without a pkg.stof; a directory with neither is an error that says what to do.
fn without_a_package() {
    let project = Project::new();
    project.write("main.stof", "#[main] fn main() { pln('main ran'); }\n#[test] fn passes() { assert(true); }\n");
    assert!(project.ok(&["run"]).contains("main ran"));
    assert!(project.ok(&["run", "."]).contains("main ran"));
    assert!(project.ok(&["run", "main.stof"]).contains("main ran"));
    assert!(project.ok(&["test"]).contains("1 passed"));
    assert!(project.ok(&["test", "main.stof"]).contains("1 passed"));
    fs::remove_file(project.path("main.stof")).unwrap();
    let out = project.fails(&["run"]);
    assert!(out.contains("has no pkg.stof or main.stof") && out.contains("stof init"), "{out}");

    project.ok(&["init"]);
    assert!(project.ok(&["run"]).contains("Hello, Stof!"), "a package");
    assert!(project.ok(&["--help"]).contains("Examples:"));
}


#[test]
/// A private dependency updates through the API (its release found from its asset), with the token.
fn private_update() {
    let server = github();
    let project = Project::new();
    let vars = [("STOF_GITHUB_API", server.base.as_str()), ("STOF_TEST_TOKEN", "s3cret")];
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root.secret()); }\n");
    project.ok_env(&["add", "--token", "STOF_TEST_TOKEN", &server.url("/formata/secret/releases/download/v1.0.0/secret.pkg")], &vars);
    let out = project.ok_env(&["update"], &vars);
    assert!(out.contains("updated @formata/secret 1.0.0 -> 1.1.0"), "{out}");
    let pkg = project.read("pkg.stof");
    assert!(pkg.contains(&format!("'{}/repos/formata/secret/releases/assets/8', ", server.base)) && pkg.contains("'@formata/secret@1.1.0', 'pkg', headers = {"), "{pkg}");
    assert_eq!(project.ok_env(&["run"], &vars).trim(), "secret 1.1");
}

#[test]
/// The version a .pkg's pkg.stof declares must be the one it's pinned as.
fn declared_versions() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    let out = project.fails(&["add", &server.url("/a.pkg"), "tools/a@2.0.0"]);
    assert!(out.contains("its pkg.stof says it's version 1.0.0, not 2.0.0"), "{out}");
    assert!(!project.read("pkg.stof").contains("await import("));
    project.ok(&["add", &server.url("/a.pkg"), "tools/a@1.0.0"]);
}

#[test]
/// A package's file in another format from before (Ex. its .stof, when it's a .pkg now) is removed, so
/// `import '@name'` reads the current one.
fn other_formats_removed() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    project.write("stof/tools/a.stof", "fn a() -> str 'old a'\n");
    project.write("main.stof", "import '@tools/a'\n#[main] fn main() { pln(self.a()); }\n");
    project.ok(&["add", &server.url("/a.pkg"), "tools/a"]);
    assert!(!project.path("stof/tools/a.stof").exists() && project.path("stof/tools/a.pkg").exists());
    assert_eq!(project.ok(&["run"]).trim(), "a");
}

#[test]
/// A file run from a package loads its pkg.stof (its own #[load] functions too, as running the package does), and
/// dependencies into a path are cached when installing, so they load without fetching again.
fn file_in_a_package() {
    let server = shared_server();
    let project = Project::new();
    project.ok(&["init"]);
    let pkg = project.read("pkg.stof");
    project.write("pkg.stof", &format!("{pkg}#[load] fn setup() {{ root.ready = 'ready'; }}\n#[load] fn lib() {{ await import('{}', '{}', 'root.deps.lib'); }}\n", server.url("/lib14.stof"), sha(LIB14)));
    project.write("main.stof", "#[main] fn main() { pln(`${root.ready} ${root.deps.lib.version()}`); }\n");
    project.ok(&["install"]);
    assert_eq!(server.hits("/lib14.stof"), 1, "cached when installing");
    assert_eq!(project.ok(&["run", "main.stof"]).trim(), "ready 1.4");
    assert_eq!(project.ok(&["run"]).trim(), "ready 1.4");
    assert_eq!(server.hits("/lib14.stof"), 1, "from the cache");
}

#[test]
/// --embed with a package destination gets its version too; outdated shows indirect dependencies.
fn embed_versions_and_indirect_outdated() {
    let server = github();
    let api = [("STOF_GITHUB_API", server.base.as_str())];
    let project = Project::new();
    project.ok(&["init"]);
    project.write("main.stof", "#[main] fn main() { pln(root.version()); }\n");
    let out = project.ok_env(&["add", "--embed", "--into", "@formata/lib", &server.url("/formata/lib/releases/download/v1.2.0/lib.stof"), "lib"], &api);
    assert!(out.contains("added @formata/lib@1.2.0 in"), "{out}");
    assert!(project.read("main.stof").contains("'@formata/lib@1.2.0'); }"));
    assert_eq!(project.ok(&["run"]).trim(), "1.2");

    let other = Project::new();
    other.ok(&["init"]);
    other.ok_env(&["add", &server.url("/uses-lib.stof"), "uses"], &api);
    assert!(other.read("pkg.stof").contains("'@formata/lib@1.2.0'); } // indirect"));
    let out = other.ok_env(&["outdated"], &api);
    assert!(out.contains("@formata/lib (indirect)  1.2.0 -> 1.4.0  (latest 2.0.0)"), "{out}");
}
