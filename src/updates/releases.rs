use super::*;
use serde::Serialize;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    digest: Option<String>,
}

pub(super) fn app(repository: &str, bytes: &[u8]) -> AppResult<AppUpdate> {
    let release: Release = serde_json::from_slice(bytes)?;
    let tag = &release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return Err("정식 릴리스가 아닙니다.".into());
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == "df-overlay.exe")
        .ok_or("릴리스에 df-overlay.exe가 없습니다.")?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .ok_or("릴리스에 EXE의 SHA-256이 없습니다.")?;
    let server = UpdateServer {
        repository: repository.to_owned(),
        asset_directory: format!("https://github.com/{repository}/releases/download/{tag}"),
    };
    Ok(AppUpdate {
        version,
        artifact: server.artifact(asset.name, sha256.to_owned(), "exe")?,
    })
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Entry {
    version: DataVersion,
    metadata: String,
    digest: Option<String>,
}

impl Entry {
    fn manifest(&self) -> AppResult<DataManifest> {
        let manifest: DataManifest = FailureKind::InvalidFile
            .result(serde_json::from_str(&self.metadata).map_err(Into::into))?;
        let digest = self
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"));
        if manifest.file != "translation.dfo"
            || digest.is_none_or(|sha| !sha.eq_ignore_ascii_case(&manifest.sha256))
        {
            return Err(FailureKind::InvalidFile.wrap("DFO release metadata mismatch".into()));
        }
        Ok(manifest)
    }
}

#[derive(Default, Deserialize, Serialize)]
struct ReleaseCache {
    repository: String,
    last_full_scan: u64,
    entries: Vec<Entry>,
    #[serde(skip)]
    dirty: bool,
}

const CACHE_LIMIT: u64 = 16 * 1024 * 1024;
const HISTORY_MAX_AGE: u64 = 600;

impl ReleaseCache {
    fn load(path: &Path, repository: &str) -> Self {
        if fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= CACHE_LIMIT)
            && let Ok(bytes) = fs::read(path)
            && let Ok(cache) = serde_json::from_slice::<Self>(&bytes)
            && cache.repository == repository
        {
            return cache;
        }
        Self {
            repository: repository.to_owned(),
            ..Self::default()
        }
    }

    fn save(&self, path: &Path) {
        if self.dirty
            && let Ok(bytes) = serde_json::to_vec(self)
            && bytes.len() as u64 <= CACHE_LIMIT
        {
            let _ = store::write_atomic(path, &bytes);
        }
    }

    fn refresh_index(
        &mut self,
        now: u64,
        fetch: &mut impl FnMut(&str, u64) -> AppResult<Vec<u8>>,
    ) -> AppResult<()> {
        let mut entries = Vec::new();
        let mut reused_history = false;
        for page in 1.. {
            let url = format!(
                "https://api.github.com/repos/{}/releases?per_page=100&page={page}",
                self.repository
            );
            let rows: Vec<Release> = FailureKind::InvalidFile.result(
                serde_json::from_slice(&fetch(&url, 8 * 1024 * 1024)?).map_err(Into::into),
            )?;
            let last = rows.len() < 100;
            for row in rows {
                if row.draft || row.prerelease {
                    continue;
                }
                let Ok(version) = row.tag_name.parse() else {
                    continue;
                };
                let Some(metadata) = row
                    .body
                    .as_deref()
                    .map(str::trim)
                    .and_then(|body| body.strip_prefix("<!-- dfo-data "))
                    .and_then(|body| body.strip_suffix(" -->"))
                    .filter(|body| body.len() as u64 <= MAX_MANIFEST_BYTES)
                else {
                    continue;
                };
                if let Some(asset) = row.assets.into_iter().find(|a| a.name == "translation.dfo") {
                    entries.push(Entry {
                        version,
                        metadata: metadata.to_owned(),
                        digest: asset.digest,
                    });
                }
            }
            if last {
                break;
            }
            if page == 1
                && now
                    .checked_sub(self.last_full_scan)
                    .is_some_and(|age| age < HISTORY_MAX_AGE)
                && let Some(head) = self.entries.first()
                && let Some(i) = entries.iter().position(|entry| entry == head)
                && self.entries.starts_with(&entries[i..])
            {
                let overlap = entries.len() - i;
                entries.extend_from_slice(&self.entries[overlap..]);
                reused_history = true;
                break;
            }
        }
        if self.entries != entries {
            self.dirty = true;
            self.entries = entries;
        }
        if !reused_history
            && now
                .checked_sub(self.last_full_scan)
                .is_none_or(|age| age >= HISTORY_MAX_AGE)
        {
            self.last_full_scan = now;
            self.dirty = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_exe_release() -> AppResult<()> {
        compatibility()?;
        let mut release = serde_json::json!({
            "tag_name":"v1.2.3", "draft":false, "prerelease":false,
            "assets":[{"name":"df-overlay.exe","digest":format!("sha256:{}", "ab".repeat(32))}]
        });
        let parse = |r: &serde_json::Value| app("example/overlay", r.to_string().as_bytes());
        let update = parse(&release)?;
        assert_eq!(update.version, Version::new(1, 2, 3));
        assert!(
            update
                .artifact
                .url
                .ends_with("/download/v1.2.3/df-overlay.exe")
        );
        release["prerelease"] = true.into();
        assert!(parse(&release).is_err());
        release["prerelease"] = false.into();
        release["assets"][0]["digest"] = serde_json::Value::Null;
        assert!(parse(&release).is_err());
        Ok(())
    }
    #[test]
    fn skip_broken_latest_release() -> AppResult<()> {
        let mut cache = ReleaseCache::default();
        let min = compatibility()?.min_data_version;
        let sha = "ba".repeat(32);
        let entry = Entry {
            version: min,
            metadata: serde_json::json!({
                "release": min, "file": "translation.dfo", "sha256": sha,
                "schemaVersion": 1, "minAppVersion": "0.1.0",
                "gameVersion": "1.2.3.4", "resourceVersion": "1.2.3.5"
            })
            .to_string(),
            digest: Some(format!("sha256:{sha}")),
        };
        let bad = Entry {
            version: format!(
                "{}-{}",
                min.to_string().split('-').next().unwrap(),
                u32::MAX
            )
            .parse()?,
            metadata: "{".to_owned(),
            digest: entry.digest.clone(),
        };
        cache.entries = vec![bad, entry];
        let target = || {
            Ok(GameTarget {
                game_version: "1.2.3.4".into(),
                resource_version: "1.2.3.5".into(),
            })
        };
        let selected = compatible(
            &cache,
            store::Installation {
                release: None,
                usable: false,
            },
            target,
        )?;
        assert_eq!(selected.release, min);
        assert!(selected.available());
        Ok(())
    }
    #[test]
    fn single_package_release_checks_asset_digest_without_fetching_json() -> AppResult<()> {
        let hash = "ab".repeat(32);
        let manifest = serde_json::json!({
            "release": "2026.12.14", "file": "translation.dfo", "sha256": hash,
            "schemaVersion": 1, "minAppVersion": "0.1.0", "gameVersion":"1.0.0.1","resourceVersion":"1.0.0.2"
        });
        let page = serde_json::json!([{
            "tag_name": "2026.12.14", "draft": false, "prerelease": false,
            "body": format!("<!-- dfo-data {manifest} -->"),
            "assets": [{"name": "translation.dfo", "digest": format!("sha256:{hash}")}]
        }, {
            "tag_name": "2026.12.13", "draft": false, "prerelease": false,
            "assets": [{"name": "data-manifest.json"}]
        }]);
        let mut cache = ReleaseCache::default();
        cache.refresh_index(1000, &mut |_, _| Ok(serde_json::to_vec(&page)?))?;
        assert_eq!(cache.entries.len(), 1);
        let entry = &mut cache.entries[0];
        assert_eq!(entry.manifest()?.sha256, hash);
        entry.digest = Some(format!("sha256:{}", "00".repeat(32)));
        assert!(entry.manifest().is_err());
        entry.digest = None;
        assert!(entry.manifest().is_err());
        Ok(())
    }
}

pub(super) fn select(
    root: &Path,
    repository: &str,
    state: store::Installation,
    local_build: impl FnOnce() -> AppResult<GameTarget>,
    mut fetch: impl FnMut(&str, u64) -> AppResult<Vec<u8>>,
) -> AppResult<DataUpdate> {
    let path = root.join("release-cache.json");
    let mut cache = ReleaseCache::load(&path, repository);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    cache.refresh_index(now, &mut fetch)?;
    let selected = compatible(&cache, state, local_build);
    cache.save(&path);
    selected
}

fn compatible(
    cache: &ReleaseCache,
    state: store::Installation,
    local_build: impl FnOnce() -> AppResult<GameTarget>,
) -> AppResult<DataUpdate> {
    let mut versions: Vec<_> = cache.entries.iter().collect();
    versions.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.version));
    let repository = &cache.repository;

    let range = compatibility()?;
    let build = std::cell::LazyCell::new(local_build);
    let mut first_error = None;
    let mut newer_requires_app = false;
    for entry in versions {
        let release = entry.version;
        let server = UpdateServer {
            repository: repository.to_owned(),
            asset_directory: format!("https://github.com/{repository}/releases/download/{release}"),
        };
        if release < range.min_data_version {
            continue;
        }
        let candidate = (|| -> AppResult<_> {
            let manifest = entry.manifest()?;
            let valid = |v: &str| {
                v.split('.')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            };
            if manifest.release != release
                || manifest.schema_version == 0
                || !valid(&manifest.game_version)
                || !valid(&manifest.resource_version)
            {
                return Err(FailureKind::InvalidFile.wrap("Invalid data release metadata".into()));
            }
            let artifact = FailureKind::InvalidFile.result(server.artifact(
                manifest.file.clone(),
                manifest.sha256.clone(),
                "dfo",
            ))?;
            let minimum = FailureKind::InvalidFile
                .result(Version::parse(&manifest.min_app_version).map_err(Into::into))?;
            Ok((manifest, artifact, minimum))
        })();
        let (manifest, artifact, minimum) = match candidate {
            Ok(value) => value,
            Err(err) => {
                first_error.get_or_insert(err);
                continue;
            }
        };
        let current = build
            .as_ref()
            .map_err(|err| FailureKind::Incompatible.wrap(err.to_string().into()))?;
        if manifest.game_version != current.game_version
            || manifest.resource_version != current.resource_version
        {
            continue;
        }
        let needs_app = current_app_version().cmp_precedence(&minimum).is_lt()
            || range.max_data_version.is_some_and(|max| release > max);
        if needs_app || manifest.schema_version != store::SCHEMA_VERSION {
            newer_requires_app |= needs_app || manifest.schema_version > store::SCHEMA_VERSION;
            continue;
        }
        return Ok(DataUpdate {
            release,
            installed: state.release,
            artifact,
            replace_incompatible: !state.usable,
            newer_requires_app,
            target: current.clone(),
            min_app_version: manifest.min_app_version,
        });
    }
    if !newer_requires_app && let Some(err) = first_error {
        return Err(err);
    }
    let kind = if newer_requires_app {
        FailureKind::AppRequired
    } else {
        FailureKind::Incompatible
    };
    Err(kind.wrap("설치할 수 있는 호환 데이터 릴리스가 없습니다.".into()))
}
