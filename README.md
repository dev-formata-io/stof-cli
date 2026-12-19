<h1 align="center">
    <a href="https://stof.dev">
        <picture>
            <source height="110" media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/dev-formata-io/stof/main/content/stof.png">
            <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/dev-formata-io/stof/main/content/image_dark.png">
            <img height="110" alt="Stof" src="https://raw.githubusercontent.com/dev-formata-io/stof/main/content/image_dark.png">
        </picture>
    </a>
    <br>
    <a href="https://crates.io/crates/stof-cli"><img src="https://img.shields.io/crates/v/stof-cli?label=stof-cli&color=aqua"></a>
    <a href="https://github.com/dev-formata-io/stof"><img src="https://img.shields.io/github/stars/dev-formata-io/stof"></a>
    <a href="https://stof.dev"><img src="https://img.shields.io/badge/docs-stof.dev-purple"></a>
    <a href="https://crates.io/crates/stof-cli"><img src="https://img.shields.io/crates/l/stof-cli?color=maroon"></a>
</h1>

<h3 align="center">The Stof command line: run, test, document, and package Stof documents.</h3>

[Stof](https://github.com/dev-formata-io/stof) is just-in-time software: data and logic together in one document that runs anywhere, travels anywhere, and builds itself as it goes, sandboxed, in Rust, JavaScript, and Python. This CLI is how you work with Stof documents directly: run them while you build, test them in CI (Ex. a customer's document before you approve an agent's change), generate docs, and bundle them into packages. AI and intents are built in.

## Install

macOS and Linux:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/dev-formata-io/stof-cli/releases/latest/download/stof-cli-installer.sh | sh
```

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/dev-formata-io/stof-cli/releases/latest/download/stof-cli-installer.ps1 | iex"
```

These install the `stof` command, prebuilt, with no Rust needed. There are binaries for macOS (Apple silicon and Intel), Linux (x86_64 and ARM, static, so they run on any distribution), and Windows (x64). You can also download one from [Releases](https://github.com/dev-formata-io/stof-cli/releases) and put it on your `PATH`.

With Rust installed, `cargo binstall stof-cli` downloads the same binary, and `cargo install stof-cli` builds it from source.

To try Stof without installing anything, use the [Playground](https://stof.dev/playground).

## Quick start

`hello.stof`:

```js
name: "world"

#[main]
fn main() {
    pln(`Hello, ${self.name}!`);
}

#[test]
fn has_a_name() {
    assert_eq(self.name, "world");
}
```

```text
$ stof run hello.stof
Hello, world!

$ stof test hello.stof
running 1 tests ...
test root has_a_name ... ok

test result: ok. 1 passed; 0 failed; finished in 0s
```

## AI and intents

`@formata/ai` is built into the CLI, so a document can call models, run agents, and declare intents with nothing to
install. Give it a key from your environment, and run it:

```js
import '@formata/ai';

#[intents]
Ai ai: { intent_model: 'anthropic/claude-sonnet-5-5' }

#[init]
fn keys() { Http::secret('anthropic', env('ANTHROPIC_API_KEY'), ['api.anthropic.com']); }

intent fn greet(name: str) -> str 'a short, friendly greeting for the name';

#[main]
fn main() { pln(self.greet('Ada')); }
```

```text
$ stof run hello.stof
Hello, Ada! Great to meet you.   (whatever the model's code says)
```

The first run has the model write `greet`, check it, and keep it; after that it's plain Stof. The document uses the
key but never reads it, and it's only sent to the hosts you list. See [Intents](https://stof.dev/ai/intents).

## Commands

| Command | What it does |
|---|---|
| `stof run [path]` | Runs a file, or a package directory (default: the working directory, its `pkg.stof`, else its `main.stof`). Installs the package's dependencies, loads the document (`#[load]` functions), and runs every `#[main]` function. `-a <attr>` runs functions with another attribute instead (repeatable). `--no-load` skips installing and loading. |
| `stof test [path] [filter]` | Installs and loads like `run`, then runs every `#[test]` function. The optional filter runs only tests on objects whose path contains it (Ex. `Libs.Http`). `--leaks` runs tests one at a time and fails any that leave objects behind (never dropped, not in any field). `--no-load` skips installing and loading. |
| `stof init [dir]` | Makes a package: a `pkg.stof` (and a `main.stof` to start with). `--name` names it. |
| `stof add <url> [name]` | Adds a dependency: a pinned `#[load]` line in `pkg.stof` (a version too, from the name, its GitHub release, or its `pkg.stof`), then installs. Adding the same name again updates it. `--token <VAR>` adds a private one (its token read from that environment variable when it loads). `--embed` puts the line in the document instead (`--file`, `--into`). |
| `stof remove <name>` | Removes a dependency: its line, its files in `stof/`, and what only it needed (`--embed`: from the document). |
| `stof install [dir]` | Writes `pkg.stof`'s dependencies, and theirs, to `stof/`: one version of each package, the highest one needed, pinning theirs in `pkg.stof` (`// indirect`). The ones already there are skipped. |
| `stof update [name]` | Updates dependencies pinned to GitHub releases to their newest compatible release, then installs. `--major` takes the newest, even a new major version. |
| `stof outdated` | Lists the dependencies pinned to GitHub releases that have newer releases. |
| `stof hash <url or file>` | Prints the sha256 to pin in an `import`. |
| `stof imported [path]` | Loads the document and lists what it imported: where it went, its sha256, and its URL. |
| `stof docs [path] [out]` | Writes Markdown docs for the document (and the standard library) into `out` (default `./`). `--tests` includes test functions. |
| `stof pkg [dir] [out]` | Bundles a directory with a `pkg.stof` file into a `.pkg` file (default `<dir>/out.pkg`), or, when `out` ends with `.bstf`, into one BSTF document (the package parsed, with its dependency lines), and with `.bstz`, the same compressed (about a tenth the size). |
| `stof unpkg <file> [out]` | Unpacks a `.pkg` file into a directory (default `./stof/<name>`). |
| `stof keyring <command>` | Keyrings: many API keys sealed into one string that any one of its unlock keys opens (see [Keyrings](#keyrings)). `unlock` makes unlock keys, `public` prints one's public half, `seal` seals keys to public halves, and `check` lists a keyring's key names and hosts. |
| `stof lsp` | Starts the Stof language server on stdin/stdout, for editors (the [VS Code extension](https://marketplace.visualstudio.com/items?itemName=Formata.stof) uses it): errors and warnings, outline, go to definition, hover, completion, references, and rename. |

`path` can be a `.stof` file, any supported data file (JSON, YAML, TOML, ...), a package directory, or a `.pkg` file. It defaults to the current directory.

Global flags: `-d` shows `log_info` output, `-dd` also shows debug and trace logs. `stof <command> --help` lists every option.

### Running other attributes

Attributes are just labels, so one file can hold several entry points:

```js
#[nightly]
fn cleanup() { pln("cleaning up"); }

#[weekly]
fn report() { pln("weekly report"); }
```

```bash
stof run jobs.stof -a nightly            # only #[nightly]
stof run jobs.stof -a nightly -a weekly  # both
```

### Errors and exit codes

Errors show the message, the line that failed, and the Stof call stack:

```text
$ stof run rates.stof
main root main ... failed
error: cannot multiply null: the right value is null or missing (use ?? to give a default)
  --> rates.stof:9:5
   |
 9 |     units * self.rate
   |     ^
  at root.total (rates.stof:9:5)
  at root.main (rates.stof:5:5)
```

Every command exits with code `1` when something fails (a parse error, a failing test, a failed `#[main]`), so `stof test` works as a CI step as-is.

## Packages

A package is a directory with a `pkg.stof` file that says what to import:

```js
// my-lib/pkg.stof
name: "my-lib"
version: 0.1.0
import: ["src/main.stof"]   // files to import when the package is run or imported
exclude: ["^tests"]         // optional: regexes for paths to leave out of the .pkg
// include: ["^src"]        // optional: only package paths that match
```

```bash
stof run my-lib              # run the package directory
stof pkg my-lib              # -> my-lib/out.pkg
stof run my-lib/out.pkg      # run the packaged file
stof unpkg my-lib/out.pkg    # -> ./stof/out/
```

Inside Stof, `import pkg '@my-lib'` imports the package in `stof/my-lib` (where `stof unpkg` puts packages), and `import '@name'` imports the file `stof/name.stof` (or `stof/name.pkg`, `.bstf`, ...: whichever format it's in), both relative to the working directory.

### Dependencies

A dependency is one pinned `#[load]` line. `stof add` writes it for you, and installs it:

```bash
stof add https://github.com/formata/intent/releases/download/v1.4.0/intent.pkg
```

```js
// pkg.stof
#[load] fn intent() { await import('https://github.com/formata/intent/releases/download/v1.4.0/intent.pkg', '9f2c...', '@formata/intent@1.4.0'); }
```

`stof install` (and `run`, `test`, and `docs`, first) writes each dependency to `stof/` (here `stof/formata/intent.pkg`), and `run` and `test` load them into the document's root (from `stof/`, with no network) before they run anything. Your code can also import one like any package: `import '@formata/intent'` finds `stof/formata/intent` in whichever format it was written. Installing runs none of a dependency's code. The sha256 pins the exact file: a different file is an error, and one already in `stof/` or in the cache isn't fetched again.

Pin a URL that never changes: a release's file (`/releases/download/v1.4.0/...`), never `/releases/latest/...`, whose file changes with every release (and its hash with it). Don't replace a release's files once it's out (GitHub's immutable releases setting keeps them as they were).

**Any file.** A dependency can be any file: Stof (`.stof`, `.bstf`, `.pkg`), data (`.json`, `.toml`, `.yaml`, `.csv`), text, an image, or a document. It loads as an `import` statement would load the file (another extension as text, or bytes when it isn't text), so a document can depend on remote data: `stof add --embed --into root.rates https://example.com/rates.json`.

**Names and versions.** A GitHub release's file is named for its owner and file (`formata/intent`) and versioned by its tag (`v1.4.0`); a `.pkg` otherwise by its `pkg.stof`'s `version`; or give them: `stof add <url> formata/intent@1.4.0`. A version means that version or a newer compatible one: the same major version (for `0.x`, the same minor version, as Cargo does it; a pre-release only with its own version's pre-releases and later releases). A `.pkg` must be the version its `pkg.stof` says.

**Dependencies of dependencies.** A `.pkg`'s dependencies are the `#[load]` lines in its `pkg.stof` (a `.stof` file's, its own lines). `stof install` reads them (as text: none of their code runs) and follows them, and a document has one version of each package: the highest one needed. It pins the ones your dependencies bring in your `pkg.stof`, marked `// indirect`, so you see everything you depend on, and they load first, from `stof/`. When a dependency needs a newer version than your own line pins, install raises your line. Incompatible versions (Ex. one dependency needs 1.x and another 2.x) are an error that names both. `stof remove` takes out what only that dependency needed. (A `.bstf`'s dependencies are inside it, so they load when it's loaded, not at install.)

**Updating.** `stof outdated` lists newer releases of the dependencies pinned to GitHub releases, and `stof update [name]` moves them to the newest compatible release (`--major` for the newest of all), with the new file's hash, then installs. A release's file is found by its name (or its name with the version changed, Ex. `intent-1.2.0.pkg` is `intent-1.4.0.pkg`). Pre-releases and drafts are skipped (unless you're on a pre-release). `GITHUB_TOKEN`, when it's set, goes with these API requests (GitHub allows far more of them with a token, Ex. in CI). `STOF_GITHUB_API` sets the API's address (Ex. GitHub Enterprise's `https://<host>/api/v3`).

**Private dependencies.** `stof add <url> --token GITHUB_TOKEN` pins a file only a token can fetch. A GitHub release's file goes through GitHub's API (its asset URL), and the line reads the token from that environment variable when it loads, so the token is never written down:

```js
#[load] fn secret() { await import('https://api.github.com/repos/formata/secret/releases/assets/42', '4b1e...', '@formata/secret@1.0.0', 'pkg', headers = { 'Accept': 'application/octet-stream', 'Authorization': 'Bearer ' + env('GITHUB_TOKEN') }); }
```

**Network rules.** GitHub's release files redirect to `release-assets.githubusercontent.com`. Redirects are checked like any request, so a host or a sealed part that lists the hosts it may reach needs both `github.com` and `release-assets.githubusercontent.com`.

With `--embed`, the line goes in the document itself (the first file `pkg.stof` imports), with the dependency going into the graph (`root.deps.<name>` by default) when the document is loaded. Use it for a document you send somewhere else, like a policy a service embeds: it brings its dependencies with it, in any host that allows the network.

Fetched dependencies are cached by their sha256 in your user cache directory (Ex. `~/.cache/stof/imports`), or in `STOF_CACHE_DIR`. Package paths (`stof/`) are relative to the working directory, so run the CLI from the package's directory.

### Publishing a package from CI

A release of a Stof package is two files on a GitHub release, built by the CLI:

- **`.pkg`**: the package's files and its `pkg.stof`, for `stof add` and installs (its dependencies are followed and pinned).
- **`.bstf`**: the package parsed into one portable document (with its dependency lines), for hosts that load Stof themselves (Ex. a TypeScript or Python app with `import(...)`, or a document that embeds it). It's binary, so it parses fast and goes over the wire as is. (Or a `.bstz`: the same, compressed to about a tenth the size; whatever loads a `.bstf` loads it.)

This workflow builds both when you push a tag (Ex. `v1.4.0`, matching `pkg.stof`'s `version`), uploads them to a draft release, prints the `#[load]` line for each in the release notes, then publishes the release (so it works with immutable releases too):

```yaml
# .github/workflows/package.yml
name: Package
on:
  push:
    tags: ['v*']
permissions:
  contents: write
jobs:
  package:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Install the stof CLI
        run: curl --proto '=https' --tlsv1.2 -LsSf https://github.com/dev-formata-io/stof-cli/releases/latest/download/stof-cli-installer.sh | sh
      - name: Test
        run: stof test
      - name: Build
        run: |
          stof pkg . dist/intent.pkg
          stof pkg . dist/intent.bstf
      - name: Release
        env:
          GH_TOKEN: ${{ github.token }}
          TAG: ${{ github.ref_name }}
        run: |
          URL="https://github.com/${{ github.repository }}/releases/download/$TAG"
          NAME="formata/intent@${TAG#v}"
          {
            echo '```rust'
            echo "// stof add, and the CLI: the .pkg"
            echo "#[load] fn intent() { await import('$URL/intent.pkg', '$(stof hash dist/intent.pkg)', '@$NAME'); }"
            echo "// hosts that load Stof themselves: the .bstf"
            echo "#[load] fn intent() { await import('$URL/intent.bstf', '$(stof hash dist/intent.bstf)', '@$NAME'); }"
            echo '```'
          } > notes.md
          gh release create "$TAG" --draft --title "$TAG" --notes-file notes.md dist/intent.pkg dist/intent.bstf
          gh release edit "$TAG" --draft=false
```

Then `stof add https://github.com/<owner>/<repo>/releases/download/v1.4.0/intent.pkg` adds it, and `stof update` finds the next release.

## Keyrings

A keyring is many keys for HTTP requests (Ex. one API key per model provider) sealed into one string, `stof-keyring-1:...`, that fits in an environment variable. Any one of the unlock keys it was sealed to opens it, and a document that opens it (`Keyring::open`, or a host's `keyring(..)`) uses the keys with `Keyring::secret(name)` without ever seeing them, each for its own hosts only. Keep the keyring and the unlock keys in different places: neither gives a key alone. Unlock keys are post-quantum age keys.

```sh
stof keyring unlock -n 2 > unlock.keys          # two unlock keys (one to use, one spare); public halves in unlock.pub
stof keyring seal --to unlock.pub \
  --key openai=api.openai.com \
  --key anthropic=api.anthropic.com -o keyring.txt   # asks for each key (hidden), seals them here
stof keyring check keyring.txt --unlock unlock.keys   # anthropic  api.anthropic.com / openai  api.openai.com
```

`seal` reads the keys on your machine, so they never pass through whoever keeps the unlock keys: only the public halves (`unlock.pub`, about 2KB each) come from them. Outside a terminal, it reads one line per `--key` from stdin, in order; `--keys-file keys.json` takes `{ "name": { "key": "...", "hosts": ["..."] } }` instead. Adding an unlock key means sealing again, so seal to a spare. `check` never prints keys.

## Permissions

Embedded Stof is sandboxed: a document can only see itself and the functions its host app gives it. The CLI runs your own files, so it turns on everything a script would expect: the file system (`fs`), environment variables (`env`), file and package imports, and the network (`Http::fetch`, including `localhost` and your private network). There's no memory limit, and `html` exports keep `style`, `action`, and `formaction`. Calls still have a time limit. Run files you'd trust as scripts.

When you embed Stof in an app, nothing is on until you allow it (`allow_system()`, `allow_http()`), and calls have time and memory limits. See [Security and the Sandbox](https://stof.dev/start/security).

## Learn more

- [Stof](https://github.com/dev-formata-io/stof): the runtime, embedding in Rust, JavaScript, and Python, and the changelog
- [stof.dev](https://stof.dev): docs and the standard library
- [Playground](https://stof.dev/playground): try Stof in the browser
- [Discord](https://discord.gg/Up5kxdeXZt): questions and discussion

## Building and releasing

`cargo build --release` builds against the published `stof` crate. To build against a local checkout of Stof (Ex. a change that isn't released yet), point Cargo at it for that build, and don't commit the `Cargo.lock` change it makes:

```bash
cargo build --release --config 'patch.crates-io.stof.path="../stof"'
```

Releases are built by [dist](https://axodotdev.github.io/cargo-dist/) (`dist-workspace.toml`, which generates `.github/workflows/release.yml`). To release:

1. Bump `version` in `Cargo.toml` (and the `stof` dependency, if it changed), add the release to `CHANGELOG.md`, and commit. When the `stof` dependency changed, run `cargo update -p stof` once the new crate is on crates.io, so `Cargo.lock` pins it from the registry (not a local patch), and commit that too.
2. In GitHub, **Actions > Release > Run workflow**, with the tag `v<version>` (Ex. `v0.15.0`).

The workflow builds each platform, creates the GitHub Release with the binaries and installers, then publishes to crates.io with trusted publishing (the `release` environment, no token). It runs only when started by hand.

## License

Apache 2.0. See [LICENSE](LICENSE).
