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

//! GitHub releases: dependencies pinned to a release's file, found and updated through GitHub's API.
//!
//! - A public file: `https://github.com/<owner>/<repo>/releases/download/<tag>/<file>`.
//! - A private file (`stof add --token`): the API's asset URL, `https://api.github.com/repos/<owner>/<repo>/releases/assets/<id>`,
//!   fetched with the token (and `Accept: application/octet-stream`).
//!
//! STOF_GITHUB_API sets the API's address (Ex. GitHub Enterprise's `https://<host>/api/v3`).

use serde_json::Value;
use stof::runtime::semver::Version;
use crate::deps::{self, DepLine};


#[derive(Debug, Clone, PartialEq)]
/// A file in a GitHub release.
pub struct ReleaseFile {
    /// The API's address (Ex. "https://api.github.com").
    pub api: String,
    pub owner: String,
    pub repo: String,
    pub tag: String,
    /// The file's name (Ex. "intent.pkg").
    pub name: String,
}
impl ReleaseFile {
    /// The release's version: its tag (Ex. "v1.4.0" is 1.4.0), if it's one.
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.tag).ok()
    }
}


/// The API's address for a file on this host: STOF_GITHUB_API, or api.github.com for github.com.
fn api_for(origin: &str) -> Option<String> {
    if let Ok(api) = std::env::var("STOF_GITHUB_API") {
        if !api.trim().is_empty() { return Some(api.trim().trim_end_matches('/').to_string()); }
    }
    if origin == "https://github.com" { Some("https://api.github.com".into()) } else { None }
}


/// Split a URL into its origin ("https://github.com") and path parts.
fn split_url(url: &str) -> Option<(String, Vec<String>)> {
    let url = url.split(['?', '#']).next()?;
    let (scheme, rest) = url.split_once("://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    Some((format!("{scheme}://{host}"), path.split('/').filter(|part| !part.is_empty()).map(|part| part.to_string()).collect()))
}


/// A public release file's URL (".../<owner>/<repo>/releases/download/<tag>/<file>"), if this is one.
pub fn download_url(url: &str) -> Option<ReleaseFile> {
    let (origin, parts) = split_url(url)?;
    if parts.len() != 6 || parts[2] != "releases" || parts[3] != "download" { return None; }
    let api = api_for(&origin)?;
    Some(ReleaseFile { api, owner: parts[0].clone(), repo: parts[1].clone(), tag: parts[4].clone(), name: parts[5].clone() })
}


/// A private release file's URL (the API's ".../repos/<owner>/<repo>/releases/assets/<id>"): (api, owner, repo, id).
pub fn asset_url(url: &str) -> Option<(String, String, String, u64)> {
    let url = url.split(['?', '#']).next()?;
    let (api, rest) = url.split_once("/repos/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 5 || parts[2] != "releases" || parts[3] != "assets" { return None; }
    let id = parts[4].parse().ok()?;
    Some((api.to_string(), parts[0].to_string(), parts[1].to_string(), id))
}


/// GET a JSON document from the API: with the dependency's token (a private one), else GITHUB_TOKEN when it's set
/// (GitHub allows far more requests with one, Ex. in CI).
fn get_json(url: &str, token: Option<&str>) -> Result<Value, String> {
    let mut headers = vec![("Accept".to_string(), "application/vnd.github+json".to_string())];
    match token {
        Some(token) => {
            let value = std::env::var(token).map_err(|_| format!("{token} isn't set (the token for a private dependency)"))?;
            headers.push(("Authorization".into(), format!("Bearer {value}")));
        },
        None => {
            if let Ok(value) = std::env::var("GITHUB_TOKEN") {
                if !value.trim().is_empty() { headers.push(("Authorization".into(), format!("Bearer {}", value.trim()))); }
            }
        },
    }
    let bytes = deps::fetch(url, &headers).map_err(|error| format!("{url}: {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{url}: not JSON ({error})"))
}


#[derive(Debug, Clone)]
/// A release: its tag, version, and files (name, id, download URL).
pub struct Release {
    pub tag: String,
    pub version: Option<Version>,
    pub prerelease: bool,
    pub files: Vec<(String, u64, String)>,
}

fn release_from(json: &Value) -> Option<Release> {
    if json.get("draft").and_then(Value::as_bool).unwrap_or(false) { return None; }
    let tag = json.get("tag_name")?.as_str()?.to_string();
    let files = json.get("assets").and_then(Value::as_array).map(|assets| assets.iter().filter_map(|asset| {
        Some((asset.get("name")?.as_str()?.to_string(), asset.get("id")?.as_u64()?, asset.get("browser_download_url")?.as_str()?.to_string()))
    }).collect()).unwrap_or_default();
    Some(Release { version: Version::parse(&tag).ok(), tag, prerelease: json.get("prerelease").and_then(Value::as_bool).unwrap_or(false), files })
}


/// A repository's releases, newest first (up to 1,000; drafts left out).
pub fn releases(api: &str, owner: &str, repo: &str, token: Option<&str>) -> Result<Vec<Release>, String> {
    let mut found = Vec::new();
    for page in 1..=10 {
        let json = get_json(&format!("{api}/repos/{owner}/{repo}/releases?per_page=100&page={page}"), token)?;
        let list = json.as_array().ok_or_else(|| format!("{owner}/{repo}: no releases list"))?;
        found.extend(list.iter().filter_map(release_from));
        if list.len() < 100 { break; }
    }
    Ok(found)
}


/// The release file a dependency pins (for a private one, asked of the API).
pub fn pinned_file(line: &DepLine) -> Result<Option<ReleaseFile>, String> {
    if let Some(file) = download_url(&line.url) { return Ok(Some(file)); }
    let Some((api, owner, repo, id)) = asset_url(&line.url) else { return Ok(None) };
    let json = get_json(&format!("{api}/repos/{owner}/{repo}/releases/assets/{id}"), line.token.as_deref())?;
    let download = json.get("browser_download_url").and_then(Value::as_str).ok_or_else(|| format!("{}: no download URL for asset {id}", line.url))?;
    let parts: Vec<&str> = download.split('/').collect();
    let (Some(name), Some(tag)) = (parts.last(), parts.get(parts.len().saturating_sub(2))) else { return Ok(None) };
    Ok(Some(ReleaseFile { api, owner, repo, tag: tag.to_string(), name: name.to_string() }))
}


/// The API's URL for a release's file, to fetch it with a token (a private file): (url, format).
pub fn private_url(file: &ReleaseFile, token: &str) -> Result<(String, Option<String>), String> {
    let json = get_json(&format!("{}/repos/{}/{}/releases/tags/{}", file.api, file.owner, file.repo, file.tag), Some(token))?;
    let release = release_from(&json).ok_or_else(|| format!("{}/{}: no release {}", file.owner, file.repo, file.tag))?;
    let (_, id, _) = release.files.iter().find(|(name, _, _)| *name == file.name).ok_or_else(|| format!("{}/{} {}: no file {}", file.owner, file.repo, file.tag, file.name))?;
    let format = file.name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
    Ok((format!("{}/repos/{}/{}/releases/assets/{id}", file.api, file.owner, file.repo), format))
}


#[derive(Debug, Clone)]
/// What a dependency could update to.
pub struct Newer {
    /// The version it pins now (from its destination, or its release's tag).
    pub current: Option<Version>,
    /// The newest compatible release with the same file, and the newest of all.
    pub compatible: Option<(Version, Release)>,
    pub latest: Option<(Version, Release)>,
    pub file: ReleaseFile,
}


/// The newer releases of a dependency's file (None: it isn't a GitHub release file). Pre-releases count only when it
/// pins one.
pub fn newer(line: &DepLine) -> Result<Option<Newer>, String> {
    let Some(file) = pinned_file(line)? else { return Ok(None) };
    let current = line.package().and_then(|(_, version)| version).or_else(|| file.version());
    let pre = current.as_ref().is_some_and(|current| current.is_pre());
    let mut compatible: Option<(Version, Release)> = None;
    let mut latest: Option<(Version, Release)> = None;
    for release in releases(&file.api, &file.owner, &file.repo, line.token.as_deref())? {
        let Some(version) = release.version.clone() else { continue };
        if release.prerelease && !pre { continue; }
        if matching_file(&release, &file, &version).is_none() { continue; }
        if let Some(current) = &current {
            if &version <= current { continue; }
            if version.compatible(current) && compatible.as_ref().is_none_or(|(best, _)| &version > best) { compatible = Some((version.clone(), release.clone())); }
        }
        if latest.as_ref().is_none_or(|(best, _)| &version > best) { latest = Some((version, release)); }
    }
    Ok(Some(Newer { current, compatible, latest, file }))
}


/// The file in a release that matches the one pinned: the same name, or the name with the version changed (Ex.
/// "intent-1.2.0.pkg" is "intent-1.4.0.pkg" in 1.4.0).
pub fn matching_file<'a>(release: &'a Release, pinned: &ReleaseFile, version: &Version) -> Option<&'a (String, u64, String)> {
    if let Some(same) = release.files.iter().find(|(name, _, _)| *name == pinned.name) { return Some(same); }
    let old = pinned.version()?.to_string();
    if !pinned.name.contains(&old) { return None; }
    let renamed = pinned.name.replace(&old, &version.to_string());
    release.files.iter().find(|(name, _, _)| *name == renamed)
}


/// The line for a dependency at a newer release: the release's file (the API's URL for a private one), its hash, and
/// the release's version in its destination.
pub fn updated_line(line: &DepLine, newer: &Newer, version: &Version, release: &Release) -> Result<DepLine, String> {
    let (_, id, download) = matching_file(release, &newer.file, version).ok_or_else(|| format!("{}: no matching file in {}", line.label(), release.tag))?;
    let url = if line.token.is_some() {
        format!("{}/repos/{}/{}/releases/assets/{id}", newer.file.api, newer.file.owner, newer.file.repo)
    } else {
        download.clone()
    };
    let mut updated = line.clone();
    updated.url = url;
    let bytes = deps::fetch(&updated.url, &updated.headers()?).map_err(|error| format!("{}: {error}", updated.url))?;
    updated.sha256 = deps::sha256(&bytes);
    deps::keep(&updated.sha256, &bytes);
    if let Some((name, _)) = line.package() {
        updated.into = format!("@{name}@{version}");
    }
    Ok(updated)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let file = download_url("https://github.com/formata/intent/releases/download/v1.4.0/intent.pkg").unwrap();
        assert_eq!(file, ReleaseFile { api: "https://api.github.com".into(), owner: "formata".into(), repo: "intent".into(), tag: "v1.4.0".into(), name: "intent.pkg".into() });
        assert_eq!(file.version().unwrap().to_string(), "1.4.0");
        assert!(download_url("https://github.com/formata/intent/releases/latest/download/intent.pkg").is_none(), "not a pin");
        assert!(download_url("https://github.com/formata/intent/blob/main/intent.stof").is_none());
        assert_eq!(asset_url("https://api.github.com/repos/formata/intent/releases/assets/42").unwrap(), ("https://api.github.com".into(), "formata".into(), "intent".into(), 42));
        assert_eq!(asset_url("https://ghe.example.com/api/v3/repos/o/r/releases/assets/7").unwrap().0, "https://ghe.example.com/api/v3");
        assert!(asset_url("https://api.github.com/repos/o/r/releases/assets/x").is_none());
    }

    #[test]
    fn renamed_files() {
        let pinned = ReleaseFile { api: String::new(), owner: "o".into(), repo: "r".into(), tag: "v1.2.0".into(), name: "intent-1.2.0.pkg".into() };
        let release = Release { tag: "v1.4.0".into(), version: Version::parse("1.4.0").ok(), prerelease: false, files: vec![("intent-1.4.0.pkg".into(), 9, "url".into())] };
        assert_eq!(matching_file(&release, &pinned, &Version::parse("1.4.0").unwrap()).unwrap().1, 9);
        let other = Release { files: vec![("other.pkg".into(), 1, "u".into())], ..release };
        assert!(matching_file(&other, &pinned, &Version::parse("1.4.0").unwrap()).is_none());
    }
}
