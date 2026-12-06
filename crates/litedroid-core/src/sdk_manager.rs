use crate::package_registry::SdkSourceConfig;
use crate::paths::AppPaths;
use anyhow::{Result, anyhow};
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Client;
use reqwest::header::RANGE;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use tracing::info;

#[derive(Debug, Clone)]
pub struct SdkArchiveSpec {
    pub package_path: String,
    pub download_url: String,
    pub sha256: String,
    pub size_bytes: u64,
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
/// with HTTP Range resume and SHA-256 verification.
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
    /// verifies its SHA-256 checksum, and unpacks it into `dest_dir`.
    pub async fn download_with_resume<F>(
        &self,
        paths: &AppPaths,
        spec: &SdkArchiveSpec,
        dest_dir: &Path,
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

        if !spec.sha256.is_empty() {
            on_progress(DownloadProgress {
                component: spec.package_path.clone(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                stage: "verifying_sha256".to_string(),
            });
            verify_file_sha256(&part_path, &spec.sha256)?;
        }

        fs::rename(&part_path, &final_path)?;

        on_progress(DownloadProgress {
            component: spec.package_path.clone(),
            downloaded_bytes: downloaded,
            total_bytes: total,
            stage: "extracting".to_string(),
        });
        extract_zip_to(&final_path, dest_dir)?;
        info!("Installed SDK package {} into {}", spec.package_path, dest_dir.display());
        Ok(())
    }
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<()> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(())
    } else {
        Err(anyhow!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            path.display(),
            expected_hex,
            actual
        ))
    }
}

fn extract_zip_to(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    fs::create_dir_all(dest_dir)?;
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let target = dest_dir.join(rel);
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

/// Parses Google Android SDK repository2-3.xml and sys-img2-3.xml for Windows host
/// tools and architecture-neutral device system images.
pub fn parse_google_repository_xml(xml: &str, base_url: &str) -> Result<Vec<SdkArchiveSpec>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut specs = Vec::new();
    let mut current_pkg = String::new();
    let mut current_tag = String::new();
    let mut in_complete = false;
    let mut in_windows_archive = false;
    let mut host_os = String::new();
    let mut checksum = String::new();
    let mut size: u64 = 0;
    let mut url_rel = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                current_tag = name.clone();
                if name == "remotePackage" {
                    current_pkg.clear();
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"path" {
                            current_pkg = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                } else if name == "archive" {
                    host_os.clear();
                    checksum.clear();
                    size = 0;
                    url_rel.clear();
                    in_windows_archive = false;
                    in_complete = false;
                } else if name == "complete" {
                    in_complete = true;
                }
            }
            Ok(Event::Text(e)) => {
                let text = e.unescape().unwrap_or_default().to_string();
                match current_tag.as_str() {
                    "host-os" => {
                        host_os = text;
                        if host_os == "windows" {
                            in_windows_archive = true;
                        }
                    }
                    "checksum" if in_complete => checksum = text,
                    "size" if in_complete => size = text.parse().unwrap_or(0),
                    "url" if in_complete => url_rel = text,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "complete" {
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
                        sha256: checksum.clone(),
                        size_bytes: size,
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

    #[test]
    fn parses_tools_and_sysimg_xml_separately() {
        let tools_xml = r#"
        <sdk:sdk-repository>
          <remotePackage path="platform-tools">
            <archives>
              <archive>
                <complete>
                  <size>18000000</size>
                  <checksum>abc123</checksum>
                  <url>platform-tools_r35.0.2-windows.zip</url>
                </complete>
                <host-os>windows</host-os>
              </archive>
              <archive>
                <complete>
                  <size>17000000</size>
                  <checksum>def456</checksum>
                  <url>platform-tools_r35.0.2-linux.zip</url>
                </complete>
                <host-os>linux</host-os>
              </archive>
            </archives>
          </remotePackage>
        </sdk:sdk-repository>"#;

        let sysimg_xml = r#"
        <sdk:sdk-sys-img>
          <remotePackage path="system-images;android-31;default;x86_64">
            <archives>
              <archive>
                <complete>
                  <size>1200000000</size>
                  <checksum>fff999</checksum>
                  <url>x86_64-31_r08.zip</url>
                </complete>
              </archive>
            </archives>
          </remotePackage>
        </sdk:sdk-sys-img>"#;

        let tools = parse_google_repository_xml(tools_xml, "https://dl.google.com/android/repository/").unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].package_path, "platform-tools");
        assert_eq!(
            tools[0].download_url,
            "https://dl.google.com/android/repository/platform-tools_r35.0.2-windows.zip"
        );

        let imgs = parse_google_repository_xml(sysimg_xml, "https://dl.google.com/android/repository/sys-img/android/").unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].package_path, "system-images;android-31;default;x86_64");
        assert_eq!(
            imgs[0].download_url,
            "https://dl.google.com/android/repository/sys-img/android/x86_64-31_r08.zip"
        );
    }
}
