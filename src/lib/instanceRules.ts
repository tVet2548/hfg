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
  createdAt: string;
}

export interface PackageManifestItem {
  id: string;
  name: string;
  description: string;
  target_android: string;
  source_kind: string;
  github_repo: string | null;
  asset_pattern: string | null;
  arch_filter: string;
  install_target: string;
  system_dest_dir: string | null;
  chmod_file: string;
  chmod_dir: string;
  requires_reboot: boolean;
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
  const trimmed = opts.name.trim() || (opts.androidVersion === 'android12' ? 'Pixel 8' : 'Pixel 2 XL');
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
    installedPackages: opts.androidVersion === 'android12' ? ['Monet Material You'] : ['Pixel 2 XL Wallpapers'],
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
      return (name.endsWith('.zip') || name.endsWith('.apk')) && (!arch || name.includes(arch));
    }) ??
    null
  );
}

export function validateLocalPackageFileName(fileName: string): { valid: boolean; kind: 'zip' | 'apk' | null } {
  const lower = fileName.trim().toLowerCase();
  if (lower.endsWith('.zip')) return { valid: true, kind: 'zip' };
  if (lower.endsWith('.apk')) return { valid: true, kind: 'apk' };
  return { valid: false, kind: null };
}
