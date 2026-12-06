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
    RepositoryManifest,
    LocalOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallTarget {
    SystemOverlay,
    ApkInstall,
    LauncherReplace,
    ArmTranslation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub target_android: String,
    pub source_kind: PackageSourceKind,
    pub github_repo: Option<String>,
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
    pub repository_xml_url: String,
    pub cmdline_tools_path_prefix: String,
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
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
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

    /// Resolves the latest x86_64 .zip / .apk asset via GitHub Releases API
    /// (with fallback redirect parsing on github.com/<owner>/<repo>/releases/latest).
    pub async fn resolve_github_latest(&self, pkg: &PackageDefinition) -> Result<ResolvedAsset> {
        let repo = pkg
            .github_repo
            .as_deref()
            .ok_or_else(|| anyhow!("Package {} has no github_repo configured", pkg.id))?;

        let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let api_res = self.client.get(&api_url).send().await;

        if let Ok(resp) = api_res {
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
                warn!("GitHub API returned {} for {}; trying web redirect fallback", resp.status(), repo);
            }
        }

        // Fallback: follow https://github.com/<owner>/<repo>/releases/latest redirect to resolve tag
        let web_latest = format!("https://github.com/{repo}/releases/latest");
        let web_resp = self.client.get(&web_latest).send().await?.error_for_status()?;
        let final_url = web_resp.url().to_string();
        let tag = final_url
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Could not determine latest release tag from {final_url}"))?
            .to_string();

        let expanded_url = format!(
            "https://github.com/{repo}/releases/expanded_assets/{tag}"
        );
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
    /// extracts archives, pushes overlays to /system via ADB, sets 0644/0755 permissions, and reboots.
    pub fn install_local_package(
        paths: &AppPaths,
        adb: &AdbClient,
        serial: &str,
        local_file: &Path,
        system_dest: Option<&str>,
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
                // Restore executable bit on native binaries
                let _ = adb.shell(
                    serial,
                    &format!("find {target_root}/bin {target_root}/xbin -type f -exec chmod 0755 {{}} + 2>/dev/null || true"),
                );

                adb.reboot(serial)?;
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
    assets: &'a [GithubAsset],
    pkg: &PackageDefinition,
) -> Option<&'a GithubAsset> {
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
                (n.ends_with(".zip") || n.ends_with(".apk")) && (arch.is_empty() || n.contains(&arch))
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
