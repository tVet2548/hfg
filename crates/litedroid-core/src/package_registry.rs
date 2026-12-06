use crate::adb::AdbClient;
use crate::instance::AndroidVersion;
use crate::paths::AppPaths;
use anyhow::{Context, Result, anyhow};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageSourceKind {
    GithubRelease,
    GitlabRelease,
    DirectUrl,
    LocalOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallTarget {
    SystemOverlay,
    ApkInstall,
    LauncherReplace,
    ArmTranslation,
    KernelsuManager,
    KernelsuModule,
    KernelsuKernelPatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub target_android: String,
    pub source_kind: PackageSourceKind,
    #[serde(default, alias = "github_repo")]
    pub repo: Option<String>,
    #[serde(default)]
    pub direct_url: Option<String>,
    pub asset_pattern: Option<String>,
    pub arch_filter: String,
    pub install_target: InstallTarget,
    pub system_dest_dir: Option<String>,
    pub chmod_file: String,
    pub chmod_dir: String,
    pub requires_reboot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdkSourceConfig {
    pub tools_repository_xml_url: String,
    pub sysimg_repository_xml_url: String,
    pub cmdline_tools_pkg: String,
    pub platform_tools_pkg: String,
    pub emulator_pkg: String,
    pub android_28_image_pkg: String,
    pub android_31_image_pkg: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageManifest {
    pub schema_version: u32,
    pub manifest_update_endpoint: String,
    pub sdk_sources: SdkSourceConfig,
    pub packages: Vec<PackageDefinition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedAsset {
    pub package_id: String,
    pub version_tag: String,
    pub file_name: String,
    pub download_url: String,
    pub size_bytes: u64,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseResponse {
    tag_name: String,
    assets: Vec<ReleaseAssetCandidate>,
}

#[derive(Debug, Clone, Deserialize)]
struct ReleaseAssetCandidate {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct GitlabReleaseResponse {
    tag_name: String,
    assets: GitlabAssets,
}

#[derive(Debug, Deserialize)]
struct GitlabAssets {
    links: Vec<GitlabLink>,
    sources: Vec<GitlabSource>,
}

#[derive(Debug, Deserialize)]
struct GitlabLink {
    name: String,
    direct_asset_url: Option<String>,
    url: String,
}

#[derive(Debug, Deserialize)]
struct GitlabSource {
    format: String,
    url: String,
}

pub struct PackageRegistry {
    client: Client,
    pub manifest: PackageManifest,
}

impl PackageRegistry {
    /// Loads packages exclusively from config/packages.json (never hardcoding URLs in Rust).
    pub fn load(paths: &AppPaths) -> Result<Self> {
        let client = Client::builder()
            .user_agent("LiteDroid-PackageManager/0.1")
            .build()?;

        let raw = fs::read_to_string(&paths.packages_file).with_context(|| {
            format!(
                "Missing {}. Run build/fetch script or place config/packages.json in data/config/",
                paths.packages_file.display()
            )
        })?;
        let manifest: PackageManifest = serde_json::from_str(&raw)?;
        Ok(Self { client, manifest })
    }

    /// Refreshes config/packages.json from the GitHub repository's raw manifest endpoint.
    pub async fn refresh_manifest_from_remote(&mut self, paths: &AppPaths) -> Result<usize> {
        let url = self.manifest.manifest_update_endpoint.trim();
        if url.is_empty() {
            return Err(anyhow!("manifest_update_endpoint is empty in packages.json"));
        }

        let resp = self.client.get(url).send().await?.error_for_status()?;
        let text = resp.text().await?;
        let updated: PackageManifest = serde_json::from_str(&text)
            .context("Remote packages.json did not match expected schema")?;

        fs::write(&paths.packages_file, serde_json::to_string_pretty(&updated)?)?;
        let count = updated.packages.len();
        self.manifest = updated;
        Ok(count)
    }

    pub fn packages_for_android(&self, version: AndroidVersion) -> Vec<&PackageDefinition> {
        let api_tag = match version {
            AndroidVersion::Android9 => "android-28",
            AndroidVersion::Android12 => "android-31",
        };
        self.manifest
            .packages
            .iter()
            .filter(|p| p.target_android == api_tag || p.target_android == "all")
            .collect()
    }

    /// Multi-source package asset resolver supporting:
    /// - Optional user-supplied custom mirror URL override
    /// - `github_release` (GitHub API latest + releases list + web redirect fallback)
    /// - `gitlab_release` (GitLab API v4 releases permalink/list)
    /// - `direct_url` (direct `.zip` / `.apk` URL configured in packages.json)
    pub async fn resolve_package_asset(
        &self,
        pkg: &PackageDefinition,
        custom_mirror_url: Option<&str>,
    ) -> Result<ResolvedAsset> {
        if let Some(mirror) = custom_mirror_url.map(str::trim).filter(|s| !s.is_empty()) {
            return self.resolve_direct_url(&pkg.id, mirror).await;
        }

        match pkg.source_kind {
            PackageSourceKind::GithubRelease => self.resolve_github_latest(pkg).await,
            PackageSourceKind::GitlabRelease => self.resolve_gitlab_latest(pkg).await,
            PackageSourceKind::DirectUrl => {
                let url = pkg
                    .direct_url
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| anyhow!("Package {} has direct_url source but empty URL", pkg.id))?;
                self.resolve_direct_url(&pkg.id, url).await
            }
            PackageSourceKind::LocalOnly => Err(anyhow!(
                "Package {} requires local .zip/.apk import or custom mirror URL",
                pkg.name
            )),
        }
    }

    async fn resolve_direct_url(&self, pkg_id: &str, url: &str) -> Result<ResolvedAsset> {
        let file_name = url
            .split('?')
            .next()
            .and_then(|s| s.rsplit('/').next())
            .filter(|s| !s.is_empty())
            .unwrap_or("package.zip")
            .to_string();

        let size_bytes = match self.client.head(url).send().await {
            Ok(resp) if resp.status().is_success() => resp.content_length().unwrap_or(0),
            _ => 0,
        };

        Ok(ResolvedAsset {
            package_id: pkg_id.to_string(),
            version_tag: "mirror".to_string(),
            file_name,
            download_url: url.to_string(),
            size_bytes,
        })
    }

    /// Resolves the latest x86_64 .zip / .apk asset via GitHub Releases API
    /// (with pre-release list & web redirect fallback).
    pub async fn resolve_github_latest(&self, pkg: &PackageDefinition) -> Result<ResolvedAsset> {
        let repo = pkg
            .repo
            .as_deref()
            .ok_or_else(|| anyhow!("Package {} has no repo configured", pkg.id))?;

        let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
        if let Ok(resp) = self.client.get(&api_url).send().await {
            if resp.status().is_success() {
                if let Ok(release) = resp.json::<GithubReleaseResponse>().await {
                    if let Some(asset) = select_matching_asset(&release.assets, pkg) {
                        return Ok(ResolvedAsset {
                            package_id: pkg.id.clone(),
                            version_tag: release.tag_name,
                            file_name: asset.name.clone(),
                            download_url: asset.browser_download_url.clone(),
                            size_bytes: asset.size,
                        });
                    }
                }
            } else {
                warn!("GitHub latest API returned {} for {}; checking releases list", resp.status(), repo);
            }
        }

        // Some repositories publish only prereleases/tagged releases without marking `latest`
        let list_url = format!("https://api.github.com/repos/{repo}/releases?per_page=5");
        if let Ok(resp) = self.client.get(&list_url).send().await {
            if resp.status().is_success() {
                if let Ok(releases) = resp.json::<Vec<GithubReleaseResponse>>().await {
                    for rel in releases {
                        if let Some(asset) = select_matching_asset(&rel.assets, pkg) {
                            return Ok(ResolvedAsset {
                                package_id: pkg.id.clone(),
                                version_tag: rel.tag_name,
                                file_name: asset.name.clone(),
                                download_url: asset.browser_download_url.clone(),
                                size_bytes: asset.size,
                            });
                        }
                    }
                }
            }
        }

        // Web redirect fallback
        let web_latest = format!("https://github.com/{repo}/releases/latest");
        let web_resp = self.client.get(&web_latest).send().await?.error_for_status()?;
        let final_url = web_resp.url().to_string();
        let tag = final_url
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Could not determine latest release tag from {final_url}"))?
            .to_string();

        let expanded_url = format!("https://github.com/{repo}/releases/expanded_assets/{tag}");
        let html = self.client.get(&expanded_url).send().await?.text().await?;
        let candidate_href = extract_matching_href(&html, pkg).ok_or_else(|| {
            anyhow!("No matching {} (.zip/.apk) asset found in {}", pkg.arch_filter, repo)
        })?;
        let full_url = if candidate_href.starts_with("http") {
            candidate_href
        } else {
            format!("https://github.com{candidate_href}")
        };
        let file_name = full_url.rsplit('/').next().unwrap_or("package.zip").to_string();

        Ok(ResolvedAsset {
            package_id: pkg.id.clone(),
            version_tag: tag,
            file_name,
            download_url: full_url,
            size_bytes: 0,
        })
    }

    /// Resolves releases from GitLab API v4 (`gitlab.com/api/v4/projects/<encoded>/releases`).
    pub async fn resolve_gitlab_latest(&self, pkg: &PackageDefinition) -> Result<ResolvedAsset> {
        let repo = pkg
            .repo
            .as_deref()
            .ok_or_else(|| anyhow!("Package {} has no GitLab project configured", pkg.id))?;
        let encoded = repo.replace('/', "%2F");
        let api_url = format!("https://gitlab.com/api/v4/projects/{encoded}/releases");
        let releases: Vec<GitlabReleaseResponse> = self
            .client
            .get(&api_url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        for rel in releases {
            let mut candidates: Vec<ReleaseAssetCandidate> = rel
                .assets
                .links
                .into_iter()
                .map(|l| ReleaseAssetCandidate {
                    name: l.name,
                    browser_download_url: l.direct_asset_url.unwrap_or(l.url),
                    size: 0,
                })
                .collect();

            for src in rel.assets.sources {
                if src.format.eq_ignore_ascii_case("zip") {
                    let fname = format!("{}-{}.zip", pkg.id, rel.tag_name);
                    candidates.push(ReleaseAssetCandidate {
                        name: fname,
                        browser_download_url: src.url,
                        size: 0,
                    });
                }
            }

            if let Some(asset) = select_matching_asset(&candidates, pkg) {
                return Ok(ResolvedAsset {
                    package_id: pkg.id.clone(),
                    version_tag: rel.tag_name,
                    file_name: asset.name.clone(),
                    download_url: asset.browser_download_url.clone(),
                    size_bytes: asset.size,
                });
            }
        }

        Err(anyhow!("No matching GitLab release asset found for {repo}"))
    }

    pub async fn download_resolved_asset(
        &self,
        paths: &AppPaths,
        asset: &ResolvedAsset,
    ) -> Result<PathBuf> {
        let dest = paths.cache_dir.join(&asset.file_name);
        let resp = self
            .client
            .get(&asset.download_url)
            .send()
            .await?
            .error_for_status()?;
        let bytes = resp.bytes().await?;
        fs::write(&dest, &bytes)?;

        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        info!(
            "Downloaded {} ({} bytes, sha256={})",
            asset.file_name,
            bytes.len(),
            hex::encode(hasher.finalize())
        );
        Ok(dest)
    }

    /// Installs a user-supplied local .zip or .apk package into the running Android instance:
    /// extracts archives, pushes overlays to /system via ADB, sets 0644/0755 permissions,
    /// and reboots + waits for sys.boot_completed=1.
    pub fn install_local_package(
        paths: &AppPaths,
        adb: &AdbClient,
        serial: &str,
        local_file: &Path,
        system_dest: Option<&str>,
        reboot_after: bool,
    ) -> Result<()> {
        if !local_file.exists() {
            return Err(anyhow!("Local package not found: {}", local_file.display()));
        }

        let ext = local_file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        adb.wait_for_device(serial)?;

        match ext.as_str() {
            "apk" => {
                adb.install_apk(serial, local_file)?;
                Ok(())
            }
            "zip" => {
                let stage_dir = paths.cache_dir.join(format!(
                    "pkg_stage_{}",
                    local_file.file_stem().and_then(|s| s.to_str()).unwrap_or("local")
                ));
                if stage_dir.exists() {
                    fs::remove_dir_all(&stage_dir)?;
                }
                fs::create_dir_all(&stage_dir)?;

                let file = File::open(local_file)?;
                let mut archive = zip::ZipArchive::new(file)?;
                for i in 0..archive.len() {
                    let mut entry = archive.by_index(i)?;
                    let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                        continue;
                    };
                    let out_path = stage_dir.join(enclosed);
                    if entry.is_dir() {
                        fs::create_dir_all(&out_path)?;
                    } else {
                        if let Some(parent) = out_path.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        let mut outfile = File::create(&out_path)?;
                        io::copy(&mut entry, &mut outfile)?;
                    }
                }

                // Remount /system writable and push extracted payload
                adb.root_and_remount(serial)?;
                let target_root = system_dest.unwrap_or("/system");
                let system_subdir = stage_dir.join("system");
                let push_src = if system_subdir.exists() {
                    system_subdir
                } else {
                    stage_dir.clone()
                };

                adb.push(serial, &push_src, target_root)?;
                adb.shell(
                    serial,
                    &format!("find {target_root} -type d -exec chmod 0755 {{}} +"),
                )?;
                adb.shell(
                    serial,
                    &format!("find {target_root} -type f -exec chmod 0644 {{}} +"),
                )?;
                let _ = adb.shell(
                    serial,
                    &format!("find {target_root}/bin {target_root}/xbin -type f -exec chmod 0755 {{}} + 2>/dev/null || true"),
                );

                if reboot_after {
                    adb.reboot_and_wait(serial)?;
                }
                Ok(())
            }
            _ => Err(anyhow!(
                "Unsupported package extension '.{}' (expected .zip or .apk)",
                ext
            )),
        }
    }
}

fn select_matching_asset<'a>(
    assets: &'a [ReleaseAssetCandidate],
    pkg: &PackageDefinition,
) -> Option<&'a ReleaseAssetCandidate> {
    let arch = pkg.arch_filter.to_ascii_lowercase();
    let pat = pkg.asset_pattern.as_deref().unwrap_or("").to_ascii_lowercase();

    assets
        .iter()
        .find(|a| {
            let n = a.name.to_ascii_lowercase();
            let valid_ext = n.ends_with(".zip") || n.ends_with(".apk");
            let arch_ok = arch.is_empty() || arch == "universal" || n.contains(&arch) || n.contains("x64");
            let pat_ok = pat.is_empty() || n.contains(&pat);
            valid_ext && arch_ok && pat_ok
        })
        .or_else(|| {
            assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                (n.ends_with(".zip") || n.ends_with(".apk")) && (arch.is_empty() || arch == "universal" || n.contains(&arch))
            })
        })
}

fn extract_matching_href(html: &str, pkg: &PackageDefinition) -> Option<String> {
    let arch = pkg.arch_filter.to_ascii_lowercase();
    for segment in html.split("href=\"") {
        if let Some((href, _)) = segment.split_once('"') {
            let lower = href.to_ascii_lowercase();
            if lower.contains("/releases/download/")
                && (lower.ends_with(".zip") || lower.ends_with(".apk"))
                && (arch.is_empty() || arch == "universal" || lower.contains(&arch))
            {
                return Some(href.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_x86_64_release_asset_over_arm64() {
        let pkg = PackageDefinition {
            id: "pixel_experience_android12".to_string(),
            name: "Pixel Experience".to_string(),
            description: "MindTheGapps".to_string(),
            target_android: "android-31".to_string(),
            source_kind: PackageSourceKind::GithubRelease,
            repo: Some("MindTheGapps/12.1.0-x86_64".to_string()),
            direct_url: None,
            asset_pattern: Some("MindTheGapps-12.1.0-x86_64".to_string()),
            arch_filter: "x86_64".to_string(),
            install_target: InstallTarget::SystemOverlay,
            system_dest_dir: Some("/system".to_string()),
            chmod_file: "0644".to_string(),
            chmod_dir: "0755".to_string(),
            requires_reboot: true,
        };
        let assets = vec![
            ReleaseAssetCandidate {
                name: "MindTheGapps-12.1.0-arm64.zip".to_string(),
                browser_download_url: "https://example.com/arm64.zip".to_string(),
                size: 100,
            },
            ReleaseAssetCandidate {
                name: "MindTheGapps-12.1.0-x86_64-20231025_201056.zip".to_string(),
                browser_download_url: "https://example.com/x86_64.zip".to_string(),
                size: 200,
            },
        ];

        let picked = select_matching_asset(&assets, &pkg).expect("should match x86_64");
        assert_eq!(picked.name, "MindTheGapps-12.1.0-x86_64-20231025_201056.zip");
    }

    #[test]
    fn matches_universal_kernelsu_next_apk() {
        let pkg = PackageDefinition {
            id: "kernelsu_next_manager".to_string(),
            name: "KernelSU-Next".to_string(),
            description: "KernelSU-Next".to_string(),
            target_android: "android-31".to_string(),
            source_kind: PackageSourceKind::GithubRelease,
            repo: Some("KernelSU-Next/KernelSU-Next".to_string()),
            direct_url: None,
            asset_pattern: Some("KernelSU_Next".to_string()),
            arch_filter: "universal".to_string(),
            install_target: InstallTarget::KernelsuManager,
            system_dest_dir: None,
            chmod_file: "0644".to_string(),
            chmod_dir: "0755".to_string(),
            requires_reboot: false,
        };
        let assets = vec![ReleaseAssetCandidate {
            name: "KernelSU_Next_v1.0.5_12400-release.apk".to_string(),
            browser_download_url: "https://example.com/ksu.apk".to_string(),
            size: 3200000,
        }];
        let picked = select_matching_asset(&assets, &pkg).expect("should match universal apk");
        assert!(picked.name.ends_with(".apk"));
    }
}
