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

use std::{collections::HashSet, fs, ops::Deref, path::PathBuf};
use clap::{Parser, Subcommand};
use colog::format::CologStyle;
use colored::Colorize;
use log::Level;
mod lsp;
mod deps;
mod github;
mod keyring;

use stof::{model::{Field, Graph, Profile, StofPackageFormat, prof::insert_profile_lib, stof_std::import::split_package}, runtime::{Error, Runtime, Val}};

// Stof's counting allocator, with mimalloc under it (the stof crate's `mimalloc` feature): faster, and a call's
// memory budget counts heap here the same way it does in the Python and JavaScript builds.
#[global_allocator]
static ALLOC: stof::runtime::memory::StofAlloc = stof::runtime::memory::StofAlloc;


pub struct StofCliLogger;
impl CologStyle for StofCliLogger {
    fn level_token(&self, level: &log::Level) -> &str {
        match *level {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }
}


const BANNER: &str = r#"
   _____ __________  ______
  / ___//_  __/ __ \/ ____/
  \__ \  / / / / / / /_    
 ___/ / / / / /_/ / __/    
/____/ /_/  \____/_/
"#;


const AFTER_HELP: &str = "\
Examples:
  stof run                     run the package here (pkg.stof, else main.stof): every #[main] function
  stof run app.stof            run one file (the pkg.stof here brings its dependencies)
  stof test                    run every #[test] function; exits 1 when one fails (CI)
  stof init                    make a package: pkg.stof and main.stof
  stof add <url> [name@ver]    pin a dependency (a .pkg, .stof, .bstf, ... URL) in pkg.stof and install it
  stof update / outdated       newer GitHub releases of your dependencies
  stof pkg . dist/x.pkg        bundle a package (or dist/x.bstf: one portable document; .bstz compressed)
  stof keyring unlock -n 2     make unlock keys; then `stof keyring seal --to unlock.pub --key openai=api.openai.com`

Every command exits 1 on failure. `stof <command> --help` describes each one.
Docs: https://stof.dev  Playground: https://stof.dev/playground";


#[derive(Parser, Debug)]
#[command(author, version, about = "Run, test, document, and package Stof: portable, sandboxed logic inside data", long_about = None, before_help = BANNER, after_help = AFTER_HELP)]
struct Cli {
    #[arg(short, long, action = clap::ArgAction::Count)]
    /// Turn debug logging on ("log_error" & "log_warn" always on) ("-d" for "log_info" logs, "-dd" for "log_trace" & "log_debug" also)
    debug: u8,

    #[command(subcommand)]
    command: Command,
}


#[derive(Subcommand, Debug)]
enum Command {
    /// Run a file or package, calling all #[main] functions (after installing its dependencies and loading it).
    Run {
        /// A file (Ex. app.stof, data.json, app.pkg), or a package directory (with a pkg.stof). Default: the working
        /// directory (its pkg.stof, else its main.stof).
        path: Option<String>,

        /// Optional function attributes to run instead of #[main].
        #[arg(short, long)]
        attribute: Vec<String>,

        #[arg(long)]
        /// Don't install dependencies or run #[load] functions first (Ex. offline, or to debug a load).
        no_load: bool,
    },

    /// Test a file or package, running all #[test] functions (after installing its dependencies and loading it).
    Test {
        #[arg(long)]
        /// Run tests one at a time and fail any test that leaves objects behind (created, never dropped, not in any field).
        leaks: bool,

        #[arg(long)]
        /// Don't install dependencies or run #[load] functions first (Ex. offline, or to debug a load).
        no_load: bool,

        /// A file (Ex. app.stof, data.json, app.pkg), or a package directory (with a pkg.stof). Default: the working
        /// directory (its pkg.stof, else its main.stof).
        path: Option<String>,

        /// Context to test.
        context: Option<String>,
    },

    /// Create documentation for a file or package using the "docs" format.
    Docs {
        #[arg(long)]
        /// Include tests in docs?
        tests: bool,

        /// Path to a directory or file to import.
        path: Option<String>,

        /// Optional document output directory.
        out: Option<String>,
    },

    /// Create a package file from a directory that contains a pkg.stof file: a .pkg (its files, for the CLI and
    /// installs), or a .bstf (the package parsed into one portable document, for hosts and embedding), or a .bstz (the
    /// same, compressed: about a tenth the size).
    Pkg {
        /// Path to a directory (with a pkg.stof file).
        path: Option<String>,

        /// Optional output file path (.pkg, .bstf, or .bstz).
        /// Default is <PATH>/out.pkg.
        out: Option<String>,
    },

    /// Unpackage a Stof package (.pkg) file into a directory of choice.
    Unpkg {
        /// Path to a Stof package (.pkg) file.
        path: String,

        /// Optional output directory (defaults to "stof/<PATH NAME>").
        out: Option<String>,
    },

    /// Start the Stof language server (stdio), used by editors (Ex. the VS Code extension).
    Lsp,

    /// Make a package: a pkg.stof (and a main.stof to start with).
    Init {
        /// Directory for the package (the working directory by default).
        path: Option<String>,

        #[arg(long)]
        /// The package's name (the directory's name by default).
        name: Option<String>,
    },

    /// Add a dependency: a pinned #[load] line in pkg.stof, written to stof/ (where `import '@name'` reads it).
    Add {
        /// URL of the dependency (a .stof, .bstf, .pkg, .json, ... file). Pin one that never changes (Ex. a GitHub
        /// release's file: .../releases/download/v1.4.0/intent.pkg).
        url: String,

        /// Its package name, with a version if you like (Ex. formata/intent or formata/intent@1.4.0; by default the
        /// URL's file name, and the version of its GitHub release or its pkg.stof).
        name: Option<String>,

        #[arg(long)]
        /// A private dependency: the environment variable with the token to fetch it (Ex. GITHUB_TOKEN), read when it
        /// loads (never written down). A GitHub release's file is fetched through GitHub's API.
        token: Option<String>,

        #[arg(long)]
        /// Put the #[load] line in the document instead (the first file pkg.stof imports, or --file), which brings the
        /// dependency in when it's loaded, wherever the document goes.
        embed: bool,

        #[arg(long)]
        /// With --embed: where it goes in the document (default root.deps.<name>).
        into: Option<String>,

        #[arg(long)]
        /// With --embed: the file to add the line to.
        file: Option<String>,
    },

    /// Remove a dependency (its #[load] line, and its files in stof/).
    Remove {
        /// The dependency's name (Ex. formata/intent, or its #[load] function's name).
        name: String,

        #[arg(long)]
        /// Remove it from the document instead (the first file pkg.stof imports, or --file).
        embed: bool,

        #[arg(long)]
        /// With --embed: the file to remove the line from.
        file: Option<String>,
    },

    /// Write pkg.stof's dependencies, and theirs, to stof/ (one version of each package: the highest one needed),
    /// pinning theirs in pkg.stof (`// indirect`); the ones already there are skipped (`run`, `test`, and `docs` do
    /// this too).
    Install {
        /// Package directory (the working directory by default).
        path: Option<String>,
    },

    /// Update dependencies pinned to GitHub releases to their newest compatible release (the same major version), or
    /// the newest of all with --major; then install.
    Update {
        /// A dependency to update (Ex. formata/intent); all of them by default.
        name: Option<String>,

        #[arg(long)]
        /// Update to the newest release, even a new major version (which may not be compatible).
        major: bool,
    },

    /// List the dependencies pinned to GitHub releases that have newer releases.
    Outdated,

    /// Print the sha256 of a URL or file, to pin it in an import.
    Hash {
        /// URL or file path.
        source: String,
    },

    /// List what a file or package imports when it's loaded: where it went, its sha256, and its URL.
    Imported {
        /// A file (Ex. app.stof, data.json, app.pkg), or a package directory (with a pkg.stof). Default: the working
        /// directory (its pkg.stof, else its main.stof).
        path: Option<String>,
    },

    /// Keyrings: many API keys sealed into one string that any one of its unlock keys opens (Stof's Keyring library).
    /// Make unlock keys, seal keys to their public halves, and check what a keyring holds.
    Keyring {
        #[command(subcommand)]
        command: keyring::KeyringCommand,
    },
}

/// Main.
fn main() {
    quiet_broken_pipe();
    let cli = Cli::parse();
    let mut builder = env_logger::builder();
    builder.format(colog::formatter(StofCliLogger));
    match cli.debug {
        0 => builder.filter(None, log::LevelFilter::Warn),
        1 => builder.filter(None, log::LevelFilter::Info),
        _ => builder.filter(None, log::LevelFilter::Trace),
    };
    builder.init();

    match cli.command {
        Command::Lsp => {
            if let Err(error) = lsp::run() {
                log::error!("language server: {error}");
                std::process::exit(1);
            }
        },
        Command::Run { path , mut attribute, no_load } => {
            if !no_load { install_or_exit(&package_dir(&path)); }
            let given = path.clone();
            let mut graph;
            if let Some(path) = path {
                if path == "." {
                    graph = create_graph("", GraphProfile::Prod);
                } else {
                    graph = create_graph(&path, GraphProfile::Prod);
                }
            } else {
                graph = create_graph("", GraphProfile::Prod);
            }

            if !no_load { load_or_exit(&mut graph, &given); }

            if attribute.len() < 1 { attribute.push("main".into()); } // main functions by default
            let attributes = attribute
                .into_iter()
                .collect();
            
            match Runtime::run_attribute_functions(&mut graph, None, &Some(attributes), true) {
                Ok(res) => println!("{res}"),
                Err(res) => {
                    println!("{res}");
                    std::process::exit(1); // failures are visible to scripts and CI
                },
            }
        },
        Command::Test { leaks, no_load, path, context } => {
            if !no_load { install_or_exit(&package_dir(&path)); }
            let given = path.clone();
            let mut graph;
            if let Some(path) = path {
                if path == "." {
                    graph = create_graph("", GraphProfile::Test);
                } else {
                    graph = create_graph(&path, GraphProfile::Test);
                }
            } else {
                graph = create_graph("", GraphProfile::Test);
            }
            if !no_load { load_or_exit(&mut graph, &given); }
            let res = if leaks { graph.test_leaks(context, true) } else { graph.test(context, true) };
            match res {
                Ok(res) => println!("{res}"),
                Err(res) => {
                    println!("{res}");
                    std::process::exit(1); // failing tests fail the command (CI)
                },
            }
        },
        Command::Docs { tests, path, out } => {
            let mut out_path = String::from("./");
            if let Some(out) = out {
                out_path = out;
            }

            let mut in_path = String::default();
            if let Some(path) = path {
                in_path = path;
            }

            install_or_exit(&package_dir(&Some(in_path.clone()).filter(|path| !path.is_empty())));
            let mut prof = GraphProfile::Docs;
            if tests { prof = GraphProfile::TestDocs; }
            let graph = create_graph(&in_path, prof);
            match graph.docs(&out_path, None) {
                Ok(_) => {
                    println!("{} {}", "created docs".green(), out_path.blue());
                },
                Err(error) => {
                    println!("{} {}", "docs creation error".red(), error.to_string());
                    std::process::exit(1);
                }
            }
        },
        Command::Pkg { path, out } => {
            let mut dir = ".".to_string();
            if let Some(path) = path {
                dir = path;
            }

            let mut out_path = format!("{dir}/out.pkg");
            if let Some(out) = out {
                out_path = out;
            }
            let mut included = HashSet::new();
            let mut excluded = HashSet::new();

            let pkg_path = format!("{dir}/pkg.stof");
            if let Ok(exists) = fs::exists(&pkg_path) {
                if exists {
                    let mut graph = Graph::default();
                    graph.allow_system(); // reading pkg.stof (and its imports) from disk
                    if let Err(error) = graph.file_import("stof", &pkg_path, None, &Profile::default()) {
                        log::error!("{} {}", "pkg.stof error:".red(), error.to_string());
                        std::process::exit(1);
                    }
                    let root = graph.ensure_main_root();

                    // Include files
                    if let Some(field) = Field::direct_field(&graph, &root, "include") {
                        if let Some(field) = graph.get_stof_data::<Field>(&field) {
                            match &field.value.get() {
                                Val::List(patterns) => {
                                    for pattern in patterns.iter() {
                                        match pattern.read().deref() {
                                            Val::Str(regex) => {
                                                included.insert(regex.to_string());
                                            },
                                            _ => {}
                                        }
                                    }
                                },
                                Val::Set(patterns) => {
                                    for pattern in patterns {
                                        match pattern.read().deref() {
                                            Val::Str(regex) => {
                                                included.insert(regex.to_string());
                                            },
                                            _ => {}
                                        }
                                    }
                                },
                                _ => {}
                            }
                        }
                    }

                    // Exclude files
                    if let Some(field) = Field::direct_field(&graph, &root, "exclude") {
                        if let Some(field) = graph.get_stof_data::<Field>(&field) {
                            match &field.value.get() {
                                Val::List(patterns) => {
                                    for pattern in patterns.iter() {
                                        match pattern.read().deref() {
                                            Val::Str(regex) => {
                                                excluded.insert(regex.to_string());
                                            },
                                            _ => {}
                                        }
                                    }
                                },
                                Val::Set(patterns) => {
                                    for pattern in patterns {
                                        match pattern.read().deref() {
                                            Val::Str(regex) => {
                                                excluded.insert(regex.to_string());
                                            },
                                            _ => {}
                                        }
                                    }
                                },
                                _ => {}
                            }
                        }
                    }
                }
            }

            if out_path.ends_with(".bstf") || out_path.ends_with(".bstz") {
                // the package parsed into one document (its files, and pkg.stof's #[load] functions), in BSTF (bstz:
                // compressed)
                let format = if out_path.ends_with(".bstz") { "bstz" } else { "bstf" };
                let mut graph = Graph::default();
                graph.set_deadpools_enabled(false);
                graph.allow_system(); // reading the package's files
                if let Err(error) = graph.file_import("pkg", &dir, None, &Profile::prod()) {
                    fail(&format!("{} {error}", "pkg error:".red()));
                }
                let root = graph.ensure_main_root();
                let bytes = graph.binary_export(format, Some(root)).unwrap_or_else(|error| fail(&format!("{} {error}", format!("{format} error:").red())));
                if let Some(parent) = PathBuf::from(&out_path).parent() {
                    if !parent.as_os_str().is_empty() { let _ = fs::create_dir_all(parent); }
                }
                if let Err(error) = fs::write(&out_path, &bytes) { fail(&format!("{} {}: {error}", "pkg creation error".red(), out_path.blue())); }
                println!("{} {}", "created".green(), out_path.blue());
                return;
            }
            if !out_path.ends_with(".pkg") { out_path.push_str(".pkg"); }

            // Never pack the output file itself (the default output is inside the directory, and an
            // older package there would otherwise end up in the new one)
            if let (Ok(out_abs), Ok(dir_abs)) = (std::path::absolute(&out_path), std::path::absolute(&dir)) {
                if let Ok(relative) = out_abs.strip_prefix(&dir_abs) {
                    let relative = relative.to_string_lossy().replace('\\', "/");
                    excluded.insert(format!("^{}$", regex_escape(&relative)));
                }
            }

            // Build in a temp file first so the package being written isn't part of its own contents
            let temp_path = std::env::temp_dir().join(format!("stof-pkg-{}.pkg", std::process::id()));
            let Some(created) = StofPackageFormat::create_package_file(&dir, &temp_path.to_string_lossy(), &included, &excluded) else {
                log::error!("{}", "pkg creation error".red());
                std::process::exit(1);
            };
            if let Some(parent) = PathBuf::from(&out_path).parent() {
                if !parent.as_os_str().is_empty() { let _ = fs::create_dir_all(parent); }
            }
            let copied = fs::copy(&created, &out_path);
            let _ = fs::remove_file(&created);
            match copied {
                Ok(_) => println!("{} {}", "created".green(), out_path.blue()),
                Err(error) => {
                    log::error!("{} {}: {}", "pkg creation error".red(), out_path.blue(), error);
                    std::process::exit(1);
                }
            }
        },
        Command::Init { path, name } => {
            let dir = PathBuf::from(path.unwrap_or_else(|| ".".into()));
            match deps::init(&dir, name) {
                Ok(created) => for file in created { println!("{} {}", "created".green(), file.display().to_string().blue()); },
                Err(error) => fail(&error),
            }
        },
        Command::Add { url, name, token, embed, into, file } => {
            if url.contains(['\'', '\\', '\n', '\r']) { fail(&format!("'{url}' isn't a URL a #[load] line can hold")); }
            let (package, given) = match &name {
                Some(name) => {
                    let (name, version) = split_package(&format!("@{}", name.trim().trim_start_matches('@'))).unwrap_or_else(|error| fail(&error));
                    (deps::package_name(&name).unwrap_or_else(|error| fail(&error)), version)
                },
                None => (deps::name_from_url(&url).unwrap_or_else(|error| fail(&error)), None),
            };
            if let Some(token) = &token {
                if !deps::is_identifier(token) { fail(&format!("'{token}' isn't an environment variable's name (Ex. GITHUB_TOKEN)")); }
            }
            // a GitHub release's file: its name and version (and for a private one, the API's URL for it)
            let api_file = github::download_url(&url);
            let release = api_file.clone().or_else(|| deps::release_parts(&url));
            let (line_url, format) = match (&token, &api_file) {
                (Some(token), Some(file)) => github::private_url(file, token).unwrap_or_else(|error| fail(&error)),
                _ => (url.clone(), None),
            };
            let headers = match &token { Some(token) => deps::token_headers(token).unwrap_or_else(|error| fail(&error)), None => vec![] };
            let bytes = if headers.is_empty() { deps::read_source(&line_url) } else { deps::fetch(&line_url, &headers).map_err(|error| format!("{line_url}: {error}")) }
                .unwrap_or_else(|error| fail(&error));
            let sha256 = deps::sha256(&bytes);
            deps::keep(&sha256, &bytes); // installing reads it from the cache
            let mut line = deps::DepLine::new(deps::function_name(&package), line_url, sha256.clone(), String::new());
            line.format = format;
            line.token = token;
            let version = given
                .or_else(|| release.as_ref().and_then(|file| file.version()))
                .or_else(|| if line.file_format() == "pkg" { deps::pkg_version(&bytes) } else { None });
            let cwd = PathBuf::from(".");
            if embed {
                let target = match file { Some(file) => PathBuf::from(file), None => deps::entry_file(&cwd).unwrap_or_else(|error| fail(&error)) };
                let into = into.unwrap_or_else(|| format!("root.deps.{}", line.function));
                if into.contains(['\'', '\\', '\n', '\r']) { fail(&format!("'{into}' isn't a destination a #[load] line can hold")); }
                line.into = match (&version, into.starts_with('@') && !into[1..].contains('@')) { (Some(version), true) => format!("{into}@{version}"), _ => into };
                let replaced = deps::write_dep(&target, &line).unwrap_or_else(|error| fail(&error));
                println!("{} {} {} {} ({})", if replaced { "updated" } else { "added" }.green(), line.into.blue(), "in".dimmed(), target.display(), &sha256[..12]);
            } else {
                let Some(pkg) = deps::pkg_file(&cwd) else { fail("no pkg.stof here (stof init makes one, or use --embed)") };
                line.into = match &version { Some(version) => format!("@{package}@{version}"), None => format!("@{package}") };
                let before = std::fs::read(&pkg).unwrap_or_else(|error| fail(&error.to_string()));
                let replaced = deps::write_dep(&pkg, &line).unwrap_or_else(|error| fail(&error));
                match deps::install(&cwd) {
                    Ok(installed) => {
                        println!("{} {} ({})", if replaced { "updated" } else { "added" }.green(), line.into.blue(), &sha256[..12]);
                        report(&installed);
                    },
                    Err(error) => {
                        let _ = std::fs::write(&pkg, before); // as it was: a dependency that doesn't install isn't added
                        fail(&error);
                    },
                }
            }
        },
        Command::Remove { name, embed, file } => {
            let cwd = PathBuf::from(".");
            if embed {
                let target = match file { Some(file) => PathBuf::from(file), None => deps::entry_file(&cwd).unwrap_or_else(|error| fail(&error)) };
                let function = deps::function_name(name.trim_start_matches('@'));
                let removed = deps::remove_dep(&target, |dep| dep.function == name || dep.function == function || dep.into == name)
                    .unwrap_or_else(|error| fail(&error));
                if removed.is_empty() { fail(&format!("no dependency '{name}' in {}", target.display())); }
                for dep in removed { println!("{} {} {} {}", "removed".green(), dep.into.blue(), "from".dimmed(), target.display()); }
            } else {
                let Some(pkg) = deps::pkg_file(&cwd) else { fail("no pkg.stof here") };
                let package = split_package(&format!("@{}", name.trim().trim_start_matches('@'))).ok().and_then(|(name, _)| deps::package_name(&name).ok());
                let removed = deps::remove_dep(&pkg, |dep| {
                    !dep.indirect && dep.package_name().is_some() && (dep.function == name || dep.package_name() == package)
                }).unwrap_or_else(|error| fail(&error));
                if removed.is_empty() { fail(&format!("no dependency '{name}' in pkg.stof")); }
                for dep in removed {
                    let package = dep.package_name().unwrap_or_default();
                    let files = deps::remove_package_files(&package).unwrap_or_else(|error| fail(&error));
                    println!("{} {} {}", "removed".green(), dep.into.blue(), format!("({} file{})", files.len(), if files.len() == 1 { "" } else { "s" }).dimmed());
                }
                // what only it needed goes too (its indirect pins)
                match deps::install(&cwd) {
                    Ok(installed) => report(&installed),
                    Err(error) => fail(&error),
                }
            }
        },
        Command::Install { path } => {
            let dir = PathBuf::from(path.unwrap_or_else(|| ".".into()));
            if deps::pkg_file(&dir).is_none() { fail(&format!("no pkg.stof in {}", dir.display())); }
            match deps::install(&dir) {
                Ok(installed) => {
                    report(&installed);
                    println!("{} {} {}", "installed".green(), deps::PACKAGE_DIR.blue(), format!("({} package{})", installed.packages.len(), if installed.packages.len() == 1 { "" } else { "s" }).dimmed());
                },
                Err(error) => fail(&error),
            }
        },
        Command::Update { name, major } => {
            let cwd = PathBuf::from(".");
            let Some(pkg) = deps::pkg_file(&cwd) else { fail("no pkg.stof here") };
            let src = fs::read_to_string(&pkg).unwrap_or_else(|error| fail(&error.to_string()));
            let wanted = name.as_ref().map(|name| split_package(&format!("@{}", name.trim().trim_start_matches('@'))).map(|(name, _)| name).unwrap_or_else(|error| fail(&error)));
            let lines: Vec<deps::DepLine> = deps::dep_lines(&src).into_iter()
                .filter(|line| !line.indirect)
                .filter(|line| match (&wanted, &name) { (Some(wanted), Some(name)) => line.package_name().as_ref() == Some(wanted) || &line.function == name, _ => true })
                .collect();
            if lines.is_empty() { fail(&match &name { Some(name) => format!("no dependency '{name}' in pkg.stof"), None => "no dependencies in pkg.stof".into() }); }
            for line in lines {
                let newer = github::newer(&line).unwrap_or_else(|error| fail(&error));
                let Some(newer) = newer else {
                    println!("{} {}", line.label().blue(), "can't check for updates (not a GitHub release's file)".dimmed());
                    continue;
                };
                let pick = if major { newer.latest.clone() } else { newer.compatible.clone() };
                let current = newer.current.as_ref().map(|version| version.to_string()).unwrap_or_else(|| newer.file.tag.clone());
                match pick {
                    Some((version, release)) => {
                        let updated = github::updated_line(&line, &newer, &version, &release).unwrap_or_else(|error| fail(&error));
                        deps::write_dep(&pkg, &updated).unwrap_or_else(|error| fail(&error));
                        println!("{} {} {current} -> {version}", "updated".green(), line.package_name().map(|name| format!("@{name}")).unwrap_or_else(|| line.label()).blue());
                    },
                    None => {
                        let note = match (&newer.latest, major) {
                            (Some((latest, _)), false) => format!(" ({latest} is out, a new major version: stof update --major)"),
                            _ => String::new(),
                        };
                        println!("{} {}{}", line.label().blue(), format!("is up to date ({current})").dimmed(), note.dimmed());
                    },
                }
            }
            match deps::install(&cwd) {
                Ok(installed) => report(&installed),
                Err(error) => fail(&error),
            }
        },
        Command::Outdated => {
            let cwd = PathBuf::from(".");
            let Some(pkg) = deps::pkg_file(&cwd) else { fail("no pkg.stof here") };
            let src = fs::read_to_string(&pkg).unwrap_or_else(|error| fail(&error.to_string()));
            let mut any = false;
            for line in deps::dep_lines(&src) {
                let label = line.label();
                match github::newer(&line).unwrap_or_else(|error| fail(&error)) {
                    None => println!("{}  {}", label.blue(), "can't check (not a GitHub release's file)".dimmed()),
                    Some(newer) => {
                        let current = newer.current.as_ref().map(|version| version.to_string()).unwrap_or_else(|| newer.file.tag.clone());
                        let compatible = newer.compatible.as_ref().map(|(version, _)| version.to_string());
                        let latest = newer.latest.as_ref().map(|(version, _)| version.to_string());
                        if compatible.is_none() && latest.is_none() { continue; }
                        any = true;
                        let indirect = if line.indirect { " (indirect)" } else { "" };
                        println!("{}{}  {current} -> {}{}", line.package_name().map(|name| format!("@{name}")).unwrap_or(label).blue(), indirect.dimmed(),
                            compatible.clone().unwrap_or_else(|| current.clone()),
                            match (&latest, &compatible) { (Some(latest), Some(compatible)) if latest != compatible => format!("  (latest {latest})"), (Some(latest), None) => format!("  (latest {latest}: stof update --major)"), _ => String::new() }.dimmed());
                    },
                }
            }
            if !any { println!("{}", "everything's up to date".dimmed()); }
        },
        Command::Keyring { command } => {
            keyring::run(command).unwrap_or_else(|error| fail(&error));
        },
        Command::Hash { source } => {
            let bytes = deps::read_source(&source).unwrap_or_else(|error| fail(&error));
            println!("{}", deps::sha256(&bytes));
        },
        Command::Imported { path } => {
            install_or_exit(&package_dir(&path));
            let mut graph = create_graph(path.as_deref().filter(|path| *path != ".").unwrap_or(""), GraphProfile::Prod);
            load_or_exit(&mut graph, &path);
            let rows = deps::imported(&mut graph).unwrap_or_else(|error| fail(&error));
            if rows.is_empty() { println!("{}", "nothing imported".dimmed()); }
            for (into, sha256, url) in rows {
                println!("{}  {}  {}", into.blue(), sha256[..12.min(sha256.len())].dimmed(), url);
            }
        },
        Command::Unpkg { mut path, out } => {
            if !path.contains('.') {
                path = format!("{path}.pkg");
            }
            let dir;
            if let Some(out) = out {
                dir = out;
            } else {
                let buf = PathBuf::from(&path);
                let mut stem = buf.file_stem().unwrap_or_default().to_str().unwrap_or_default().to_string();
                stem = stem.replace('.', "_");
                dir = format!("./stof/{stem}");
            }
            if !fs::exists(&path).unwrap_or(false) {
                log::error!("{} {}", "package not found:".red(), path.blue());
                std::process::exit(1);
            }
            let _ = fs::create_dir_all(&dir);

            StofPackageFormat::unzip_file(&path, &dir);
            println!("{} {}", "unpacked".green(), path.blue());
        },
    }
}


/// Print an error and exit with 1 (failures are visible to scripts and CI).
fn fail(message: &str) -> ! {
    log::error!("{message}");
    std::process::exit(1);
}


/// The package directory for a path: the directory given, or the working directory (for a file, or nothing).
fn package_dir(path: &Option<String>) -> PathBuf {
    match path {
        Some(path) if PathBuf::from(path).is_dir() => PathBuf::from(path),
        _ => PathBuf::from("."),
    }
}


/// Write a package's dependencies to stof/ (when it has a pkg.stof), or exit with the error.
fn install_or_exit(dir: &PathBuf) {
    if let Err(error) = deps::install(dir) {
        fail(&format!("installing dependencies: {error}"));
    }
}


/// Run a document's #[load] functions, or exit with the error. A file's package's pkg.stof dependencies load with it
/// (a package directory's come with it: the pkg format brings pkg.stof's #[load] functions).
fn load_or_exit(graph: &mut Graph, path: &Option<String>) {
    let dir = package_dir(path);
    let is_dir = path.as_ref().is_some_and(|path| PathBuf::from(path).is_dir()) || path.is_none();
    if !is_dir {
        if let Err(error) = deps::add_pkg_lines(graph, &dir) {
            fail(&format!("loading: {error}"));
        }
    }
    if let Err(error) = graph.load(None) {
        fail(&format!("loading: {error}"));
    }
}


/// Print what an install changed.
fn report(installed: &deps::Installed) {
    for (package, from, to) in &installed.raised {
        println!("{} {} {from} -> {to} {}", "raised".yellow(), package.blue(), "(a dependency needs it)".dimmed());
    }
    for package in &installed.added { println!("{} {} {}", "pinned".green(), package.blue(), "(indirect)".dimmed()); }
    for package in &installed.removed { println!("{} {} {}", "removed".green(), package.blue(), "(indirect, no longer needed)".dimmed()); }
}


/// Escape regex metacharacters (package include/exclude patterns are regexes).
fn regex_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(ch) { escaped.push('\\'); }
        escaped.push(ch);
    }
    escaped
}


enum GraphProfile {
    Test,
    TestDocs,
    Prod,
    Docs,
}


/// Create a stof graph from a file path.
fn create_graph(path: &str, prof: GraphProfile) -> Graph {
    let path_buf;
    if path.len() > 0 {
        path_buf = PathBuf::from(path);
    } else if let Ok(buf) = std::env::current_dir() {
        path_buf = buf;
    } else {
        panic!("{} {}: {}", "parse error".red(), path.blue(), "no directory or path found".dimmed());
    }
    
    let mut graph = Graph::default();
    graph.set_deadpools_enabled(false); // no need for deadpools with CLI

    // The CLI runs your own documents, like scripts: give them the file system, environment, and network (your
    // machine and private network too), no memory limit, and all of HTML's attributes (embedded Stof is sandboxed by
    // default; hosts opt in to these)
    graph.allow_system();
    graph.allow_http();
    graph.allow_private_network();
    graph.allow_html_attributes(["style", "action", "formaction"]);
    graph.max_memory = None;
    graph.keep_source(true); // so stringify('stof') writes functions as their source
    deps::use_cache(&mut graph); // imports keep and find fetched bytes in the user's cache

    let profile = match prof {
        GraphProfile::Prod => {
            // statement locations in error messages (file:line:col); costs ~1-2% when running
            let mut profile = Profile::prod();
            profile.debug_info = true;
            profile
        },
        GraphProfile::Docs => Profile::docs(false),
        GraphProfile::Test => Profile::test(),
        GraphProfile::TestDocs => Profile::docs(true),
    };
    insert_profile_lib(&mut graph, &profile); // should be redundant, but just in case

    let res;
    if path_buf.is_dir() && !path_buf.join("pkg.stof").is_file() {
        // a directory that isn't a package: its main.stof
        let main = path_buf.join("main.stof");
        if main.is_file() {
            res = graph.file_import("stof", main.to_str().unwrap(), None, &profile);
        } else {
            res = Err(Error::Custom(format!("{} has no pkg.stof or main.stof: give a file (Ex. stof run app.stof), or make a package (stof init)", path_buf.display()).into()));
        }
    } else if path_buf.is_dir() {
        res = graph.file_import("pkg", path_buf.to_str().unwrap(), None, &profile);
    } else if let Some(format) = path_buf.extension() {
        if let Some(format) = format.to_str() {
            res = graph.file_import(format, path_buf.to_str().unwrap(), None, &profile);
        } else {
            res = Err(Error::Custom("could not retrieve import format".into()));
        }
    } else {
        res = Err(Error::Custom("could not determine the import format (no file extension)".into()));
    }

    match res {
        Ok(_) => {
            graph
        },
        Err(error) => {
            log::error!("{}", error.to_string());
            std::process::exit(1); // nothing to run: don't continue with an empty document
        }
    }
}


/// Output piped to a program that stopped reading (Ex. `stof run main.stof | head`) can't be printed: exit quietly,
/// like other command line tools, instead of panicking. Printing panics on any platform (stdout or stderr).
fn quiet_broken_pipe() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload().downcast_ref::<String>().map(|s| s.as_str())
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or_default();
        if message.starts_with("failed printing to stdout") || message.starts_with("failed printing to stderr") {
            std::process::exit(0);
        }
        default_hook(info);
    }));
}
