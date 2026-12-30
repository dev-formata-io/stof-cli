# Changelog

## 0.17.10

Built on [Stof 0.14.10](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): a memory limit for a sealed part
that lasts from call to call (`seal(plugin, reads = [], memory = 10MB)`), a BSTF merge that keeps what both copies added,
lists in the attributes of untrusted source, and `{}` alone as a document. Parsing (and the language server, in editors)
warns when a for loop's own `index`, `length`, `first`, `last`, or `iterable` hides a variable of yours.

## 0.17.9

Built on [Stof 0.14.9](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): keyrings (the `Keyring` library:
many keys for HTTP requests sealed into one string, opened by any one of several post-quantum unlock keys),
post-quantum `Age::generate`, and updated dependencies.

- **`stof keyring`:** make unlock keys (`unlock`, with their public halves in a file), print an unlock key's public half
  (`public`), seal keys into a keyring on your own machine (`seal --to unlock.pub --key openai=api.openai.com`: each key
  asked for in a hidden prompt, or read from stdin or `--keys-file`), and list a keyring's key names and hosts without
  printing a key (`check`).

## 0.17.8

Built on [Stof 0.14.8](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): `Time.start_of_period` with
`monthly:last` and `monthly:29` to `monthly:31` falls back to the right day in shorter months.

## 0.17.7

Built on [Stof 0.14.7](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): the objects a sealed type gives
each new instance belong to the instance again, so what's put in them can be removed (0.14.6 sealed them).

## 0.17.6

Built on [Stof 0.14.6](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): about 1.5x to 2.2x faster with no
change in what code does, `Std::from_json` and `Std::to_json`, tighter seals (untrusted source is held until it's
sealed, copies of sealed parts are sealed, and untrusted source can't declare `#[main]`), `seal(.., writes = [..])`,
and intents that change the document (`#[writes]`) or skip the sandbox (`#[trusted]`).

## 0.17.5

Built on [Stof 0.14.5](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): the language server no longer
reports "execution timed out" on a big package (each value a parse evaluates gets the time limit to itself, so a
package like Limitr's parses in the editor's 2-second sandbox), a failed call carries what the document threw,
`ai.forward` takes `retries` and `fallback` options, and `Time::start_of_period` takes a bare `'monthly'`, `'weekly'`,
`'quarterly'`, or `'yearly'`.

## 0.17.4

Built on [Stof 0.14.4](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): a call that waits on the network,
a timer, or a host promise sleeps until what it waits on happens instead of checking back on a timer (much faster with
many calls waiting at once), the AI package does less work per streamed event, a hook's refusal can be a rate limit
(a 429 that SDKs retry), a field and a function can no longer share a name in one object, an inline `using` passed to
an async call is dropped when it ends, and reading the body of a failed request says why it failed.

## 0.17.3

Built on [Stof 0.14.3](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): `ai.forward` finishes a stream's
call with its last frames and sends a model with a '/' to the provider it's given, a hook can refuse with
`retry_after`, usage carries a provider's reported cost and OpenAI's 12-hour cache writes, template strings nest, and a
sealed package's imported children can be read by name.

## 0.17.2

Built on [Stof 0.14.2](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): token counting (`Bpe`, and
`ai.count`), `ai.forward` for a provider's own requests, Gemini, Bedrock, Vertex AI, and Azure OpenAI out of the box,
and signed requests.

- **`stof pkg . dist/x.bstz`**: the package as one document, compressed (about a tenth the size of a `.bstf`).
  `stof run`, `stof add`, and `import` load a `.bstz` as they load a `.bstf`.
- **Fixed in Stof:** a busy loop in one of several tests running side by side (`stof test`) never hit the time limit,
  and `(expr)[index]` gave the whole value instead of indexing it.

## 0.17.1

Built on [Stof 0.14.1](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md).

- **`stof test` reports each test once.** A test that starts an async block that throws (for the test to catch)
  printed `test ... failed` for each one, then `ok`, though the summary counted it as passed. Now only the test's own
  result is printed, and an `#[errors]` test that awaits a call that throws passes, as it should.
- **An intent whose model call fails says why** (Ex. a bad or missing key): the error ends with the provider's reason.

## 0.17.0

Built on [Stof 0.14.0](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): AI built in, and intents.

- **`@formata/ai` is built in:** `import '@formata/ai'` works with nothing to install, so a document can call models
  (OpenAI, Anthropic, and compatible ones), run tools and agents, and use MCP servers' tools. A document gives its
  own keys from your environment (Ex. `Http::secret('anthropic', env('ANTHROPIC_API_KEY'), ['api.anthropic.com'])`):
  it uses them but never reads them, and they're only sent to the hosts listed.
- **Intents:** `intent fn greet(name: str) -> str 'a friendly greeting';` runs, and with an `#[intents]` Ai, a model
  writes it the first time it's called, checked and sealed, then it runs as plain Stof.
- **Language server:** `intent` is a keyword in completion, and hover and completion show an intent's signature as
  `intent fn ..` (and `async intent fn ..`).

## 0.16.0

Built on [Stof 0.13.0](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): a faster runtime (about 2-3x
on most benchmarks), collections in about half the memory, assignment that gives a variable a new value, indexing by
key (`x[k]` is `get`, `x[k] = v` is `set`), and references to fields and items that work both ways.

- Field values are read with `get()`, list items with `iter()`, and a map's items are made with `Item::new` (Stof
  0.13 keeps plain values in a collection itself, and `Variable.val` is private). Nothing else changes in what the
  CLI does.

## 0.15.0

Built on [Stof 0.12.0](https://github.com/dev-formata-io/stof/blob/main/CHANGELOG.md): runtime dependencies (`#[load]`
and `import`), packages with versions, `.pkg` files read in memory, and semver versions.

### Dependencies

A dependency is one pinned `#[load]` line in `pkg.stof`, and the CLI manages them:

- **`stof init`** makes a package: a `pkg.stof`, and a `main.stof` to start with.
- **`stof add <url> [name]`** pins a dependency (its sha256) and installs it. Its name and version come from the name
  you give (`formata/intent@1.4.0`), its GitHub release (`.../releases/download/v1.4.0/intent.pkg`), or its
  `pkg.stof`. Any file works: Stof, a `.pkg` or `.bstf`, JSON, CSV, an image. `--embed` puts the line in the document
  instead (`--file`, `--into`), so it loads wherever the document goes. `--token <VAR>` adds a private one: the token
  is read from that environment variable when it loads, never written down, and a GitHub release's file is fetched
  through GitHub's API.
- **`stof install`** resolves the dependencies of your dependencies (read as text: none of their code runs), one
  version of each package, the highest one needed. It pins the ones they bring in `pkg.stof` (`// indirect`), raises
  a direct pin that's lower than a dependency needs, and writes them to `stof/`. Incompatible versions are an error
  that names who needs each. A `.pkg` must be the version its `pkg.stof` says.
- **`stof remove <name>`** removes a dependency, its files, and what only it needed.
- **`stof update [name]`** moves dependencies pinned to GitHub releases to their newest compatible release (`--major`
  for the newest of all), and **`stof outdated`** lists them. `GITHUB_TOKEN` goes with these API requests when it's
  set; `STOF_GITHUB_API` sets the API's address (Ex. GitHub Enterprise).
- **`stof hash <url or file>`** prints a sha256 to pin, and **`stof imported`** lists what a document loaded.
- Fetched files are cached by sha256 in your user cache directory (or `STOF_CACHE_DIR`), so installs and runs work
  offline once they've run.

### Run and test

- **`stof run` and `stof test` install and load first:** a package's dependencies are written to `stof/`, then the
  document's `#[load]` functions run (a file's package's `pkg.stof` loads with it). `--no-load` skips both.
- **Without a `pkg.stof`,** `stof run` and `stof test` use the folder's `main.stof`, and a folder with neither is an
  error that says what to do.

### Packages

- **`stof pkg . dist/x.bstf`** makes a `.bstf`: the package parsed into one portable document, with its dependency
  lines, for hosts that load Stof themselves. A `.pkg` (the default) is its files, for `stof add` and installs. The
  README has a GitHub Actions workflow that builds both for each release and puts the `#[load]` lines in the notes.

### Help

- `stof --help` ends with examples of the common commands, and every command's path argument says what it takes.
