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

//! `stof keyring`: many API keys sealed into one string (Stof's `Keyring` library), opened by any one of its unlock
//! keys. Make unlock keys, seal keys to their public halves, and check what a keyring holds (names and hosts only).

use std::{collections::BTreeMap, fs, io::{BufRead, IsTerminal, Read}, path::PathBuf};
use clap::Subcommand;
use colored::Colorize;
use stof::model::keyring::{self, KeyringEntry, KEYRING_PREFIX};


#[derive(Subcommand, Debug)]
pub enum KeyringCommand {
    /// Make unlock keys (post-quantum age keys). Prints each secret unlock key, one per line: keep them apart from the
    /// keyring (Ex. in the policy that opens it). Their public halves (what `seal --to` takes) go to a file.
    Unlock {
        /// How many (Ex. 2: one to use and a spare, so you can replace one without sealing again).
        #[arg(short = 'n', long, default_value_t = 1)]
        count: usize,

        /// Where to write the public halves, one per line.
        #[arg(long, default_value = "unlock.pub")]
        public: PathBuf,
    },

    /// Print the public half (age1pq1...) of an unlock key: the argument, a file holding it, or stdin.
    Public {
        /// The unlock key (AGE-SECRET-KEY-PQ-1...), or a file with one. Default: stdin.
        unlock: Option<String>,
    },

    /// Seal keys into a keyring that any one of the unlock keys opens, and print it (or write it with --out). The keys
    /// are read here, so they never leave this machine: prompted for (hidden) in a terminal, else one line each from
    /// stdin, in the order of the --key options.
    Seal {
        /// An unlock key's public half (age1pq1...), or a file of them, one per line (Ex. unlock.pub). Repeatable.
        #[arg(long = "to", required = true)]
        to: Vec<String>,

        /// A key's name and the hosts it may go to: name=host[,host] (Ex. openai=api.openai.com). Repeatable.
        #[arg(long = "key")]
        keys: Vec<String>,

        /// A JSON file of keys instead (or as well): { "name": { "key": "...", "hosts": ["..."] } }.
        #[arg(long)]
        keys_file: Option<PathBuf>,

        /// Write the keyring to this file instead of printing it.
        #[arg(short, long)]
        out: Option<PathBuf>,
    },

    /// Open a keyring with an unlock key and list its keys' names and hosts (never the keys).
    Check {
        /// The keyring (stof-keyring-1:...), or a file with one. "-" reads stdin.
        keyring: String,

        /// An unlock key (AGE-SECRET-KEY-PQ-1...), or a file of them, one per line. Repeatable: any one may open it.
        #[arg(long = "unlock", required = true)]
        unlock: Vec<String>,
    },
}


/// Run a keyring command.
pub fn run(command: KeyringCommand) -> Result<(), String> {
    match command {
        KeyringCommand::Unlock { count, public } => {
            if count == 0 { return Err("--count must be at least 1".into()); }
            let unlock: Vec<String> = (0..count).map(|_| keyring::unlock_key()).collect();
            let publics = unlock.iter().map(|key| keyring::unlock_public(key).map_err(|error| error.to_string())).collect::<Result<Vec<_>, _>>()?;
            fs::write(&public, publics.join("\n") + "\n").map_err(|error| format!("couldn't write {}: {error}", public.display()))?;
            for key in &unlock { println!("{key}"); }
            eprintln!("{}", format!("public halves written to {} (seal with: stof keyring seal --to {} --key name=host)", public.display(), public.display()).dimmed());
            Ok(())
        },
        KeyringCommand::Public { unlock } => {
            let text = match unlock {
                Some(given) => value_or_file(&given, "AGE-SECRET-KEY-")?,
                None => read_stdin()?,
            };
            let lines = lines(&text);
            if lines.is_empty() { return Err("no unlock key given".into()); }
            for line in lines { println!("{}", keyring::unlock_public(&line).map_err(|error| error.to_string())?); }
            Ok(())
        },
        KeyringCommand::Seal { to, keys, keys_file, out } => {
            let mut recipients = Vec::new();
            for given in &to { recipients.extend(lines(&value_or_file(given, "age1")?)); }

            let mut entries: BTreeMap<String, KeyringEntry> = BTreeMap::new();
            if let Some(file) = keys_file {
                let text = fs::read_to_string(&file).map_err(|error| format!("couldn't read {}: {error}", file.display()))?;
                let from_file: BTreeMap<String, KeyringEntry> = serde_json::from_str(&text)
                    .map_err(|_| format!("{} isn't keys as JSON: {{ \"name\": {{ \"key\": \"...\", \"hosts\": [\"...\"] }} }}", file.display()))?;
                entries.extend(from_file);
            }
            let wanted = keys.iter().map(|spec| parse_key_spec(spec)).collect::<Result<Vec<_>, _>>()?;
            if !wanted.is_empty() {
                let values = read_keys(&wanted)?;
                for ((name, hosts), key) in wanted.into_iter().zip(values) {
                    entries.insert(name, KeyringEntry { key, hosts });
                }
            }
            if entries.is_empty() { return Err("no keys to seal: give --key name=host (repeatable) or --keys-file".into()); }

            let names: Vec<String> = entries.keys().cloned().collect();
            let sealed = keyring::seal_keyring(&recipients, entries).map_err(|error| error.to_string())?;
            match out {
                Some(out) => {
                    fs::write(&out, format!("{sealed}\n")).map_err(|error| format!("couldn't write {}: {error}", out.display()))?;
                    eprintln!("{}", format!("sealed {} to {} unlock key(s): {}", names.join(", "), recipients.len(), out.display()).dimmed());
                },
                None => {
                    println!("{sealed}");
                    eprintln!("{}", format!("sealed {} to {} unlock key(s)", names.join(", "), recipients.len()).dimmed());
                },
            }
            Ok(())
        },
        KeyringCommand::Check { keyring: given, unlock } => {
            let text = if given == "-" { read_stdin()? } else { value_or_file(&given, KEYRING_PREFIX)? };
            let mut keys = Vec::new();
            for given in &unlock { keys.extend(lines(&value_or_file(given, "AGE-SECRET-KEY-")?)); }
            let opened = keyring::open_keyring(text.trim(), &keys).map_err(|error| error.to_string())?;
            for (name, entry) in opened {
                println!("{}  {}", name.blue(), entry.hosts.join(", "));
            }
            Ok(())
        },
    }
}


/// The value itself when it starts with `prefix`, else the contents of the file it names.
fn value_or_file(given: &str, prefix: &str) -> Result<String, String> {
    if given.trim().starts_with(prefix) { return Ok(given.trim().to_string()); }
    fs::read_to_string(given).map_err(|error| format!("'{}' isn't a value that starts with {prefix}, or a file I can read ({error})", short(given)))
}

/// Non-empty, trimmed lines.
fn lines(text: &str) -> Vec<String> {
    text.lines().map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).collect()
}

/// The start of a value, for messages (never a whole secret).
fn short(value: &str) -> String {
    if value.len() > 24 { format!("{}...", &value[..24]) } else { value.to_string() }
}

fn read_stdin() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).map_err(|error| format!("couldn't read stdin: {error}"))?;
    Ok(text)
}

/// `name=host[,host]` -> (name, hosts).
fn parse_key_spec(spec: &str) -> Result<(String, Vec<String>), String> {
    let Some((name, hosts)) = spec.split_once('=') else {
        return Err(format!("--key {spec}: give the key's name and its hosts, Ex. --key openai=api.openai.com"));
    };
    let hosts: Vec<String> = hosts.split(',').map(|host| host.trim().to_string()).filter(|host| !host.is_empty()).collect();
    if hosts.is_empty() { return Err(format!("--key {spec}: the key needs the hosts it may go to (Ex. {name}=api.example.com)")); }
    Ok((name.trim().to_string(), hosts))
}

/// Each key's value: a hidden prompt in a terminal, else one line each from stdin.
fn read_keys(wanted: &[(String, Vec<String>)]) -> Result<Vec<String>, String> {
    let mut values = Vec::with_capacity(wanted.len());
    if std::io::stdin().is_terminal() {
        for (name, hosts) in wanted {
            let value = rpassword::prompt_password(format!("{} key (for {}): ", name, hosts.join(", ")))
                .map_err(|error| format!("couldn't read the {name} key: {error}"))?;
            values.push(value.trim().to_string());
        }
    } else {
        let stdin = std::io::stdin();
        let mut input = stdin.lock().lines();
        for (name, _) in wanted {
            let line = input.next().ok_or_else(|| format!("stdin ended before the {name} key (one line per --key, in order)"))?
                .map_err(|error| format!("couldn't read stdin: {error}"))?;
            values.push(line.trim().to_string());
        }
    }
    Ok(values)
}
