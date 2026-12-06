use crate::package_registry::SdkSourceConfig;
use crate::paths::AppPaths;
use anyhow::{Result, anyhow};
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Client;
use reqwest::header::RANGE;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tracing::info;

#[derive(Debug, Clone)]
pub struct SdkArchiveSpec {
    pub package_path: String,
    pub download_url: String,
    pub checksum: String,
    pub checksum_type: String,
    pub size_bytes: u64,
    pub channel: String,
    pub revision: (u32, u32, u32),
    pub host_arch: String,
}

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub component: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub stage: String,
}

/// Downloads and verifies Android SDK tools (repository2-3.xml) and
/// system images (sys-img2-3.xml) configured in `config/packages.json`,
/// with HTTP Range resume, SHA-1/SHA-256 verification, and proper SDK layout extraction.
pub struct SdkManager {
    client: Client,
}

impl SdkManager {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .user_agent("LiteDroid-SdkManager/0.1")
            .build()?;
        Ok(Self { client })
    }

    /// Fetches and merges both Google SDK XML repositories:
    /// 1. `tools_repository_xml_url` (`repository2-3.xml`) -> cmdline-tools, platform-tools, emulator
    /// 2. `sysimg_repository_xml_url` (`sys-img/android/sys-img2-3.xml`) -> android-28 & android-31 x86_64
    pub async fn fetch_repository_index(
        &self,
        sdk_cfg: &SdkSourceConfig,
    ) -> Result<Vec<SdkArchiveSpec>> {
        let mut all_specs = Vec::new();

        for xml_url in [
            sdk_cfg.tools_repository_xml_url.as_str(),
            sdk_cfg.sysimg_repository_xml_url.as_str(),
        ] {
            if xml_url.trim().is_empty() {
                continue;
            }
            let xml = self
                .client
                .get(xml_url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;

            let base_url = xml_url
                .rsplit_once('/')
                .map(|(b, _)| format!("{b}/"))
                .unwrap_or_default();

            let mut specs = parse_google_repository_xml(&xml, &base_url)?;
            all_specs.append(&mut specs);
        }

        Ok(all_specs)
    }

    /// Downloads an archive with automatic HTTP Range resume if interrupted,
    /// verifies its SHA-1 or SHA-256 checksum, and unpacks it into the exact SDK subfolder.
    pub async fn download_with_resume<F>(
        &self,
        paths: &AppPaths,
        spec: &SdkArchiveSpec,
        sdk_root: &Path,
        mut on_progress: F,
    ) -> Result<()>
    where
        F: FnMut(DownloadProgress),
    {
        let file_name = spec
            .download_url
            .rsplit('/')
            .next()
            .unwrap_or("archive.zip");
        let part_path = paths.cache_dir.join(format!("{file_name}.part"));
        let final_path = paths.cache_dir.join(file_name);

        if !final_path.exists() {
            let existing_len = if part_path.exists() {
                fs::metadata(&part_path)?.len()
            } else {
                0
            };

            let mut req = self.client.get(&spec.download_url);
            if existing_len > 0 {
                req = req.header(RANGE, format!("bytes={existing_len}-"));
            }

            let mut resp = req.send().await?.error_for_status()?;
            let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
            let mut out_file = if is_partial && existing_len > 0 {
                OpenOptions::new().append(true).open(&part_path)?
            } else {
                File::create(&part_path)?
            };

            let mut downloaded = if is_partial { existing_len } else { 0 };
            let total = if spec.size_bytes > 0 {
                spec.size_bytes
            } else {
                resp.content_length().unwrap_or(0) + downloaded
            };

            while let Some(chunk) = resp.chunk().await? {
                out_file.write_all(&chunk)?;
                downloaded += chunk.len() as u64;
                on_progress(DownloadProgress {
                    component: spec.package_path.clone(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    stage: "downloading".to_string(),
                });
            }
            out_file.flush()?;
            drop(out_file);

            if !spec.checksum.is_empty() {
                on_progress(DownloadProgress {
                    component: spec.package_path.clone(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    stage: "verifying_checksum".to_string(),
                });
                verify_file_checksum(&part_path, &spec.checksum, &spec.checksum_type)?;
            }

            fs::rename(&part_path, &final_path)?;
        }

        on_progress(DownloadProgress {
            component: spec.package_path.clone(),
            downloaded_bytes: spec.size_bytes,
            total_bytes: spec.size_bytes,
            stage: "extracting".to_string(),
        });
        extract_sdk_archive(&final_path, sdk_root, &spec.package_path)?;
        info!(
            "Installed SDK package {} into {}",
            spec.package_path,
            sdk_root.display()
        );
        Ok(())
    }
}

/// Selects the best matching Windows/neutral stable archive for `package_path`,
/// preferring stable channel (`channel-0`), `x64`/neutral host arch, and highest revision.
pub fn select_best_spec<'a>(
    specs: &'a [SdkArchiveSpec],
    package_path: &str,
) -> Option<&'a SdkArchiveSpec> {
    specs
        .iter()
        .filter(|s| s.package_path == package_path)
        .max_by_key(|s| {
            let is_stable = u8::from(s.channel.is_empty() || s.channel == "channel-0");
            let is_x64 = u8::from(s.host_arch.is_empty() || s.host_arch.eq_ignore_ascii_case("x64"));
            (is_stable, is_x64, s.revision)
        })
}

fn verify_file_checksum(path: &Path, expected_hex: &str, checksum_type: &str) -> Result<()> {
    let mut file = File::open(path)?;
    let use_sha1 = checksum_type.eq_ignore_ascii_case("sha1")
        || (checksum_type.is_empty() && expected_hex.trim().len() == 40);

    let actual = if use_sha1 {
        let mut hasher = Sha1::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        hex::encode(hasher.finalize())
    } else {
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        hex::encode(hasher.finalize())
    };

    if actual.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err(anyhow!(
            "Checksum ({}) mismatch for {}: expected {}, got {}",
            if use_sha1 { "sha1" } else { "sha256" },
            path.display(),
            expected_hex,
            actual
        ))
    }
}

/// Extracts Google SDK zip archives into their exact `ANDROID_SDK_ROOT` layout:
/// - `platform-tools` -> `<sdk_root>/platform-tools/...`
/// - `emulator` -> `<sdk_root>/emulator/...`
/// - `cmdline-tools;latest` -> `<sdk_root>/cmdline-tools/latest/...`
/// - `system-images;android-XX;default;x86_64` -> `<sdk_root>/system-images/android-XX/default/x86_64/...`
pub fn extract_sdk_archive(zip_path: &Path, sdk_root: &Path, package_path: &str) -> Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    let already_full_sysimg = package_path.starts_with("system-images;")
        && all_entries_start_with(&mut archive, "system-images");

    let (target_dir, wrapper_prefix) = if already_full_sysimg {
        (sdk_root.to_path_buf(), None)
    } else {
        (
            resolve_sdk_package_dest(sdk_root, package_path),
            detect_zip_wrapper_prefix(&mut archive, package_path),
        )
    };
    fs::create_dir_all(&target_dir)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };

        let rel_stripped = if let Some(prefix) = wrapper_prefix.as_deref() {
            match rel.strip_prefix(prefix) {
                Ok(rest) => rest.to_path_buf(),
                Err(_) => rel,
            }
        } else {
            rel
        };

        if rel_stripped.as_os_str().is_empty() {
            continue;
        }

        let target = target_dir.join(rel_stripped);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&target)?;
            io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

fn resolve_sdk_package_dest(sdk_root: &Path, package_path: &str) -> PathBuf {
    if package_path == "cmdline-tools;latest" {
        return sdk_root.join("cmdline-tools").join("latest");
    }
    let rel = package_path.replace(';', "/");
    sdk_root.join(rel)
}

fn all_entries_start_with(archive: &mut zip::ZipArchive<File>, prefix: &str) -> bool {
    if archive.is_empty() {
        return false;
    }
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if let Some(name) = entry.enclosed_name() {
                if !name.starts_with(prefix) {
                    return false;
                }
            }
        }
    }
    true
}

fn detect_zip_wrapper_prefix(archive: &mut zip::ZipArchive<File>, package_path: &str) -> Option<PathBuf> {
    let candidate = if package_path == "platform-tools" {
        "platform-tools"
    } else if package_path == "emulator" {
        "emulator"
    } else if package_path == "cmdline-tools;latest" {
        "cmdline-tools"
    } else if package_path.starts_with("system-images;") {
        package_path.rsplit(';').next().unwrap_or("x86_64")
    } else {
        return None;
    };

    if all_entries_start_with(archive, candidate) {
        Some(PathBuf::from(candidate))
    } else {
        None
    }
}

/// Parses Google Android SDK repository2-3.xml and sys-img2-3.xml for Windows host
/// tools and architecture-neutral device system images.
pub fn parse_google_repository_xml(xml: &str, base_url: &str) -> Result<Vec<SdkArchiveSpec>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut specs = Vec::new();
    let mut current_pkg = String::new();
    let mut current_tag = String::new();
    let mut current_channel = String::new();
    let mut rev_major: u32 = 0;
    let mut rev_minor: u32 = 0;
    let mut rev_micro: u32 = 0;
    let mut in_revision = false;
    let mut in_complete = false;
    let mut in_windows_archive = false;
    let mut host_os = String::new();
    let mut host_arch = String::new();
    let mut checksum = String::new();
    let mut checksum_type = String::new();
    let mut size: u64 = 0;
    let mut url_rel = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                current_tag = name.clone();
                if name == "remotePackage" {
                    current_pkg.clear();
                    current_channel.clear();
                    rev_major = 0;
                    rev_minor = 0;
                    rev_micro = 0;
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"path" {
                            current_pkg = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                } else if name == "revision" {
                    in_revision = true;
                } else if name == "archive" {
                    host_os.clear();
                    host_arch.clear();
                    checksum.clear();
                    checksum_type.clear();
                    size = 0;
                    url_rel.clear();
                    in_windows_archive = false;
                    in_complete = false;
                } else if name == "complete" {
                    in_complete = true;
                } else if name == "checksum" && in_complete {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"type" {
                            checksum_type = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                } else if name == "channelRef" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"ref" {
                            current_channel = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "channelRef" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"ref" {
                            current_channel = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                let text = e.unescape().unwrap_or_default().to_string();
                match current_tag.as_str() {
                    "major" if in_revision => rev_major = text.parse().unwrap_or(0),
                    "minor" if in_revision => rev_minor = text.parse().unwrap_or(0),
                    "micro" if in_revision => rev_micro = text.parse().unwrap_or(0),
                    "host-os" => {
                        host_os = text;
                        if host_os == "windows" {
                            in_windows_archive = true;
                        }
                    }
                    "host-arch" => host_arch = text,
                    "checksum" if in_complete => checksum = text,
                    "size" if in_complete => size = text.parse().unwrap_or(0),
                    "url" if in_complete => url_rel = text,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "revision" {
                    in_revision = false;
                } else if name == "complete" {
                    in_complete = false;
                } else if name == "archive"
                    && (in_windows_archive || host_os.is_empty())
                    && !url_rel.is_empty()
                    && !current_pkg.is_empty()
                {
                    let full_url = if url_rel.starts_with("http") {
                        url_rel.clone()
                    } else {
                        format!("{base_url}{url_rel}")
                    };
                    specs.push(SdkArchiveSpec {
                        package_path: current_pkg.clone(),
                        download_url: full_url,
                        checksum: checksum.clone(),
                        checksum_type: if checksum_type.is_empty() {
                            if checksum.len() == 40 {
                                "sha1".to_string()
                            } else {
                                "sha256".to_string()
                            }
                        } else {
                            checksum_type.clone()
                        },
                        size_bytes: size,
                        channel: current_channel.clone(),
                        revision: (rev_major, rev_minor, rev_micro),
                        host_arch: host_arch.clone(),
                    });
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow!("Failed parsing repository XML: {e}")),
            _ => {}
        }
    }

    Ok(specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_sha1_channel_revision_and_selects_latest_stable_windows_archive() {
        let tools_xml = r#"
        <sdk:sdk-repository>
          <remotePackage path="cmdline-tools;latest">
            <revision><major>2</major><minor>0</minor></revision>
            <channelRef ref="channel-0"/>
            <archives>
              <archive>
                <complete>
                  <size>86517250</size>
                  <checksum type="sha1">e2e19c2ff584efa87ef0cfdd1987f92881323208</checksum>
                  <url>commandlinetools-win-6609375_latest.zip</url>
                </complete>
                <host-os>windows</host-os>
              </archive>
            </archives>
          </remotePackage>
          <remotePackage path="cmdline-tools;latest">
            <revision><major>24</major><minor>0</minor></revision>
            <channelRef ref="channel-0"/>
            <archives>
              <archive>
                <complete>
                  <size>149016571</size>
                  <checksum type="sha1">004febf4fc1c08a429c3a8bb9811ce5b48c69652</checksum>
                  <url>commandlinetools-win-17093898_latest.zip</url>
                </complete>
                <host-os>windows</host-os>
                <host-arch>x64</host-arch>
              </archive>
            </archives>
          </remotePackage>
        </sdk:sdk-repository>"#;

        let specs = parse_google_repository_xml(
            tools_xml,
            "https://dl.google.com/android/repository/",
        )
        .unwrap();
        let best = select_best_spec(&specs, "cmdline-tools;latest").unwrap();
        assert_eq!(best.checksum_type, "sha1");
        assert_eq!(best.revision, (24, 0, 0));
        assert!(best.download_url.ends_with("commandlinetools-win-17093898_latest.zip"));
    }

    #[test]
    fn extracts_system_image_x86_64_wrapper_into_standard_android_sdk_path() {
        let tmp = std::env::temp_dir().join("litedroid_sdk_extract_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let zip_path = tmp.join("x86_64-31_r05.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("x86_64/system.img", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"dummy-img").unwrap();
            zip.finish().unwrap();
        }

        let sdk_root = tmp.join("sdk");
        extract_sdk_archive(
            &zip_path,
            &sdk_root,
            "system-images;android-31;default;x86_64",
        )
        .unwrap();

        assert!(
            sdk_root
                .join("system-images")
                .join("android-31")
                .join("default")
                .join("x86_64")
                .join("system.img")
                .exists()
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
