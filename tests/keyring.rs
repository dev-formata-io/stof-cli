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

//! `stof keyring`: unlock keys, sealing keys to their public halves, and checking a keyring, run as the `stof` binary in
//! a temporary directory.

use std::{fs, io::Write, path::PathBuf, process::{Command, Stdio}, sync::atomic::{AtomicUsize, Ordering}};
use stof::model::keyring;


fn temp_dir() -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("stofkeyring{}x{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run the stof binary in `dir` with `input` on stdin (not a terminal, so keys are read from it). Returns
/// (success, stdout, stderr).
fn stof(dir: &PathBuf, args: &[&str], input: &str) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stof"))
        .args(args).current_dir(dir).env("NO_COLOR", "1")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string())
}


#[test]
fn unlock_seal_and_check() {
    let dir = temp_dir();
    let (ok, unlock, _) = stof(&dir, &["keyring", "unlock", "-n", "2"], "");
    assert!(ok);
    let unlock: Vec<&str> = unlock.lines().collect();
    assert_eq!(unlock.len(), 2);
    assert!(unlock.iter().all(|key| key.starts_with("AGE-SECRET-KEY-PQ-1")));
    let public = fs::read_to_string(dir.join("unlock.pub")).unwrap();
    assert_eq!(public.lines().collect::<Vec<_>>(), unlock.iter().map(|key| keyring::unlock_public(key).unwrap()).collect::<Vec<_>>());

    // the keys come from stdin (one line per --key, in order), and never show up in what it prints
    let (ok, sealed, err) = stof(&dir, &["keyring", "seal", "--to", "unlock.pub", "--key", "openai=api.openai.com", "--key", "anthropic=api.anthropic.com,console.anthropic.com"], "sk-one\nsk-two\n");
    assert!(ok, "{err}");
    assert!(sealed.starts_with(keyring::KEYRING_PREFIX));
    assert!(!sealed.contains("sk-one") && !err.contains("sk-one"));
    let opened = keyring::open_keyring(sealed.trim(), &[unlock[1]]).unwrap();
    assert_eq!(opened["openai"].key, "sk-one");
    assert_eq!(opened["anthropic"].key, "sk-two");
    assert_eq!(opened["anthropic"].hosts, vec!["api.anthropic.com".to_string(), "console.anthropic.com".to_string()]);

    // check lists names and hosts only, with either unlock key
    fs::write(dir.join("ring.txt"), &sealed).unwrap();
    let (ok, listed, _) = stof(&dir, &["keyring", "check", "ring.txt", "--unlock", unlock[0]], "");
    assert!(ok);
    assert_eq!(listed, "anthropic  api.anthropic.com, console.anthropic.com\nopenai  api.openai.com\n");
    assert!(!listed.contains("sk-"));

    // another unlock key opens nothing, and the command fails
    let (ok, _, err) = stof(&dir, &["keyring", "check", "ring.txt", "--unlock", &keyring::unlock_key()], "");
    assert!(!ok);
    assert!(err.contains("none of the unlock keys opens this keyring"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn keys_file_and_public() {
    let dir = temp_dir();
    let unlock = keyring::unlock_key();
    fs::write(dir.join("keys.json"), r#"{ "mistral": { "key": "sk-file", "hosts": ["api.mistral.ai"] } }"#).unwrap();
    let (ok, public, _) = stof(&dir, &["keyring", "public"], &unlock);
    assert!(ok);
    assert_eq!(public.trim(), keyring::unlock_public(&unlock).unwrap());

    let (ok, _, err) = stof(&dir, &["keyring", "seal", "--to", public.trim(), "--keys-file", "keys.json", "-o", "ring.txt"], "");
    assert!(ok, "{err}");
    let sealed = fs::read_to_string(dir.join("ring.txt")).unwrap();
    assert_eq!(keyring::open_keyring(sealed.trim(), &[&unlock]).unwrap()["mistral"].key, "sk-file");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn refuses_what_it_cant_seal() {
    let dir = temp_dir();
    let public = keyring::unlock_public(&keyring::unlock_key()).unwrap();
    let (ok, _, err) = stof(&dir, &["keyring", "seal", "--to", &public, "--key", "openai"], "sk\n");
    assert!(!ok && err.contains("give the key's name and its hosts"), "{err}");
    let (ok, _, err) = stof(&dir, &["keyring", "seal", "--to", &public, "--key", "openai=api.openai.com"], "");
    assert!(!ok && err.contains("stdin ended before the openai key"), "{err}");
    let (ok, _, err) = stof(&dir, &["keyring", "seal", "--to", &public], "");
    assert!(!ok && err.contains("no keys to seal"), "{err}");
    let (ok, _, err) = stof(&dir, &["keyring", "seal", "--to", "missing.pub", "--key", "a=x.com"], "sk\n");
    assert!(!ok && err.contains("a file I can read"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}
