export type AndroidVersion = 'android9' | 'android12';

export interface EmulatorInstance {
  id: string;
  name: string;
  androidVersion: AndroidVersion;
  cpuCores: number;
  ramMb: number;
  resolution: string;
  dpi: number;
  adbPort: number;
  isLinkedClone: boolean;
  parentId: string | null;
  diskUsageMb: number;
  installedPackages: string[];
  writableSystemMod: boolean;
  susfsEnabled: boolean;
  createdAt: string;
}

export type PackageSourceKind =
  | 'github_release'
  | 'gitlab_release'
  | 'direct_url'
  | 'local_only';

export type InstallTargetKind =
  | 'system_overlay'
  | 'apk_install'
  | 'launcher_replace'
  | 'arm_translation'
  | 'kernelsu_manager'
  | 'kernelsu_module'
  | 'kernelsu_kernel_patch';

export interface PackageManifestItem {
  id: string;
  name: string;
  description: string;
  target_android: string;
  source_kind: PackageSourceKind;
  repo: string | null;
  direct_url: string | null;
  asset_pattern: string | null;
  arch_filter: string;
  install_target: InstallTargetKind;
  system_dest_dir: string | null;
  chmod_file: string;
  chmod_dir: string;
  requires_reboot: boolean;
}

export interface SdkSourcesManifest {
  tools_repository_xml_url: string;
  sysimg_repository_xml_url: string;
  cmdline_tools_pkg: string;
  platform_tools_pkg: string;
  emulator_pkg: string;
  android_28_image_pkg: string;
  android_31_image_pkg: string;
}

export interface GithubAssetCandidate {
  name: string;
  browser_download_url: string;
  size: number;
}

export function nextAdbPort(existing: EmulatorInstance[]): number {
  if (existing.length === 0) return 5554;
  const maxPort = existing.reduce((acc, item) => Math.max(acc, item.adbPort), 5552);
  return maxPort + 2;
}

export function createInstanceRecord(
  existing: EmulatorInstance[],
  opts: {
    name: string;
    androidVersion: AndroidVersion;
    cpuCores: number;
    ramMb: number;
    resolution: string;
  },
): EmulatorInstance {
  const trimmed =
    opts.name.trim() || (opts.androidVersion === 'android12' ? 'Pixel 8' : 'Pixel 2 XL');
  const suffix = Math.random().toString(16).slice(2, 8);
  return {
    id: `ld_${suffix}`,
    name: trimmed,
    androidVersion: opts.androidVersion,
    cpuCores: opts.cpuCores,
    ramMb: opts.ramMb,
    resolution: opts.resolution,
    dpi: 320,
    adbPort: nextAdbPort(existing),
    isLinkedClone: false,
    parentId: null,
    diskUsageMb: opts.androidVersion === 'android12' ? 2450 : 1680,
    installedPackages:
      opts.androidVersion === 'android12'
        ? ['Monet Material You', 'pixel_8.jpg']
        : ['pixel_2_xl.jpg'],
    writableSystemMod: false,
    susfsEnabled: false,
    createdAt: new Date().toISOString(),
  };
}

export function createLinkedCloneRecord(
  existing: EmulatorInstance[],
  source: EmulatorInstance,
): EmulatorInstance {
  const suffix = Math.random().toString(16).slice(2, 8);
  return {
    id: `ld_${suffix}`,
    name: `${source.name} (Clone)`,
    androidVersion: source.androidVersion,
    cpuCores: source.cpuCores,
    ramMb: source.ramMb,
    resolution: source.resolution,
    dpi: source.dpi,
    adbPort: nextAdbPort(existing),
    isLinkedClone: true,
    parentId: source.id,
    // QCOW2 delta clone consumes only ~18 MB initially instead of duplicating gigabytes
    diskUsageMb: 18,
    installedPackages: [...source.installedPackages],
    writableSystemMod: source.writableSystemMod,
    susfsEnabled: source.susfsEnabled,
    createdAt: new Date().toISOString(),
  };
}

export function selectGithubReleaseAsset(
  assets: GithubAssetCandidate[],
  archFilter: string,
  assetPattern: string | null,
): GithubAssetCandidate | null {
  const arch = archFilter.toLowerCase();
  const pat = (assetPattern ?? '').toLowerCase();

  return (
    assets.find((a) => {
      const name = a.name.toLowerCase();
      const extOk = name.endsWith('.zip') || name.endsWith('.apk');
      const archOk = !arch || arch === 'universal' || name.includes(arch) || name.includes('x64');
      const patOk = !pat || name.includes(pat);
      return extOk && archOk && patOk;
    }) ??
    assets.find((a) => {
      const name = a.name.toLowerCase();
      return (
        (name.endsWith('.zip') || name.endsWith('.apk')) &&
        (!arch || arch === 'universal' || name.includes(arch))
      );
    }) ??
    null
  );
}

export function buildArmBuildPropEntries(version: AndroidVersion): Array<[string, string]> {
  const bridge = version === 'android9' ? 'libhoudini.so' : 'libndk_translation.so';
  return [
    ['ro.product.cpu.abilist', 'x86_64,x86,arm64-v8a,armeabi-v7a,armeabi'],
    ['ro.product.cpu.abilist64', 'x86_64,arm64-v8a'],
    ['ro.product.cpu.abilist32', 'x86,armeabi-v7a,armeabi'],
    ['ro.enable.native.bridge.exec', '1'],
    ['ro.dalvik.vm.native.bridge', bridge],
  ];
}

export function validateCustomMirrorUrl(rawUrl: string): { valid: boolean; normalized: string } {
  const trimmed = rawUrl.trim();
  if (!trimmed) return { valid: false, normalized: '' };
  try {
    const parsed = new URL(trimmed);
    const valid = parsed.protocol === 'https:' || parsed.protocol === 'http:';
    return { valid, normalized: valid ? parsed.toString() : '' };
  } catch {
    return { valid: false, normalized: '' };
  }
}

export function validateLocalPackageFileName(
  fileName: string,
): { valid: boolean; kind: 'zip' | 'apk' | null } {
  const lower = fileName.trim().toLowerCase();
  if (lower.endsWith('.zip')) return { valid: true, kind: 'zip' };
  if (lower.endsWith('.apk')) return { valid: true, kind: 'apk' };
  return { valid: false, kind: null };
}
