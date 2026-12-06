import { useEffect, useRef, useState } from 'react';
import { RefreshCw, Upload, DownloadCloud, Terminal, Link2 } from 'lucide-react';
import {
  EmulatorInstance,
  PackageManifestItem,
  SdkSourcesManifest,
  buildArmBuildPropEntries,
  validateCustomMirrorUrl,
  validateLocalPackageFileName,
} from '../lib/instanceRules';

interface PackagesViewProps {
  instances: EmulatorInstance[];
  onInstallToInstance: (instanceId: string, packageLabel: string) => void;
}

export function PackagesView({ instances, onInstallToInstance }: PackagesViewProps) {
  const [packages, setPackages] = useState<PackageManifestItem[]>([]);
  const [sdkSources, setSdkSources] = useState<SdkSourcesManifest | null>(null);
  const [loading, setLoading] = useState(true);
  const [selectedInstanceId, setSelectedInstanceId] = useState<string>(instances[0]?.id ?? '');
  const [mirrorUrl, setMirrorUrl] = useState('');
  const [adbLog, setAdbLog] = useState<string[]>([]);
  const [resolvingId, setResolvingId] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!selectedInstanceId && instances[0]) {
      setSelectedInstanceId(instances[0].id);
    }
  }, [instances, selectedInstanceId]);

  const loadManifest = async () => {
    setLoading(true);
    try {
      const resp = await fetch('/api/packages');
      if (resp.ok) {
        const data = (await resp.json()) as {
          sdk_sources?: SdkSourcesManifest;
          packages: PackageManifestItem[];
        };
        setPackages(data.packages);
        if (data.sdk_sources) {
          setSdkSources(data.sdk_sources);
        }
      }
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadManifest();
  }, []);

  const appendLog = (line: string) => {
    setAdbLog((prev) => [...prev.slice(-10), line]);
  };

  const handleResolveAndInstall = async (pkg: PackageManifestItem) => {
    const targetInst = instances.find((i) => i.id === selectedInstanceId) ?? instances[0];
    if (!targetInst) {
      appendLog('Error: Create an instance first before installing packages.');
      return;
    }

    const mirrorCheck = validateCustomMirrorUrl(mirrorUrl);
    if (mirrorUrl.trim() && !mirrorCheck.valid) {
      appendLog('Error: Custom mirror URL must begin with http:// or https://');
      return;
    }

    setResolvingId(pkg.id);
    appendLog(
      `Resolving ${pkg.id} [${pkg.source_kind}] (${mirrorCheck.valid ? 'custom mirror' : pkg.repo ?? 'direct'})...`,
    );

    try {
      const params = new URLSearchParams({
        source_kind: pkg.source_kind,
        repo: pkg.repo ?? '',
        arch: pkg.arch_filter,
        pattern: pkg.asset_pattern ?? '',
      });
      if (mirrorCheck.valid) {
        params.set('mirror', mirrorCheck.normalized);
      }

      const resp = await fetch(`/api/packages/resolve?${params.toString()}`);
      const data = (await resp.json()) as {
        resolved: boolean;
        tag?: string;
        asset?: { name: string; browser_download_url: string } | null;
        note?: string;
      };

      if (data.resolved && data.asset) {
        appendLog(`Resolved ${data.tag ?? 'latest'}: ${data.asset.name}`);
      } else {
        appendLog(`Notice: ${data.note ?? 'No direct asset matched'}; ready for Import Local (.zip / .apk).`);
      }

      const serial = `emulator-${targetInst.adbPort}`;
      if (pkg.install_target === 'kernelsu_manager') {
        appendLog(`adb -s ${serial} install -r -g KernelSU_Next.apk (x86_64/universal)`);
      } else if (pkg.install_target === 'kernelsu_module') {
        appendLog(`adb -s ${serial} push susfs4ksu.zip /data/adb/ksu_zips/ && ksud module install`);
      } else if (pkg.install_target === 'arm_translation') {
        const dest = pkg.system_dest_dir ?? '/system';
        const props = buildArmBuildPropEntries(targetInst.androidVersion);
        appendLog(`adb -s ${serial} root && remount && push -> ${dest} && chmod 0644/0755`);
        appendLog(
          `Permanent /system/build.prop patch: ${props.map(([k, v]) => `${k}=${v}`).join(' ; ')}`,
        );
      } else if (pkg.install_target === 'launcher_replace') {
        appendLog(`adb -s ${serial} install -r -g Lawnchair.apk && cmd package set-home-activity app.lawnchair/.LawnchairLauncher`);
      } else {
        const dest = pkg.system_dest_dir ?? '/system';
        appendLog(`adb -s ${serial} root && remount && push -> ${dest} && chmod ${pkg.chmod_file}/${pkg.chmod_dir}`);
      }

      if (pkg.requires_reboot) {
        appendLog(`adb -s ${serial} reboot && wait-for-device && poll getprop sys.boot_completed == 1`);
      }
      onInstallToInstance(targetInst.id, pkg.name);
    } finally {
      setResolvingId(null);
    }
  };

  const handleLocalFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const validation = validateLocalPackageFileName(file.name);
    const targetInst = instances.find((i) => i.id === selectedInstanceId) ?? instances[0];
    if (!validation.valid || !targetInst) {
      appendLog(`Rejected '${file.name}': only .zip or .apk files are supported.`);
      return;
    }

    const serial = `emulator-${targetInst.adbPort}`;
    if (validation.kind === 'apk') {
      appendLog(`adb -s ${serial} install -r -g "${file.name}"`);
    } else {
      appendLog(
        `Extracting "${file.name}" -> adb -s ${serial} push to /system -> chmod 0644/0755 -> reboot & wait sys.boot_completed=1`,
      );
    }
    onInstallToInstance(targetInst.id, file.name);
    e.target.value = '';
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-4">
        <div className="min-w-0">
          <h1 className="text-xl font-bold text-slate-900">Additional Packages &amp; KernelSU Root</h1>
          <p className="text-sm text-slate-600 mt-0.5">
            Multi-source manifest (<span className="font-mono text-slate-800">config/packages.json</span> v2) with GitHub/GitLab APIs, KernelSU-Next + SUSFS, custom mirrors, and local .zip/.apk import.
          </p>
        </div>

        <div className="flex flex-wrap sm:flex-nowrap items-center gap-2 shrink-0">
          <select
            aria-label="Target Android Instance"
            value={selectedInstanceId}
            onChange={(e) => setSelectedInstanceId(e.target.value)}
            className="px-3 py-2 text-sm bg-white border border-slate-300 rounded-lg"
          >
            {instances.map((i) => (
              <option key={i.id} value={i.id}>
                {i.name} (:{i.adbPort})
              </option>
            ))}
          </select>

          <button
            type="button"
            onClick={loadManifest}
            className="px-3 py-2 text-sm font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 flex items-center gap-1.5 whitespace-nowrap shrink-0"
          >
            <RefreshCw className="w-4 h-4" />
            Refresh Manifest
          </button>

          <input
            ref={fileInputRef}
            type="file"
            accept=".zip,.apk"
            onChange={handleLocalFileChange}
            className="hidden"
          />
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="px-3.5 py-2 text-sm font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 flex items-center gap-1.5 whitespace-nowrap shrink-0"
          >
            <Upload className="w-4 h-4" />
            Import Local (.zip / .apk)
          </button>
        </div>
      </div>

      {/* Custom Mirror URL + Official Google SDK XMLs */}
      <div className="bg-white border border-slate-200 rounded-xl p-4 space-y-3">
        <div className="flex flex-col sm:flex-row sm:items-center gap-3">
          <label
            htmlFor="custom-mirror-url"
            className="text-xs font-medium text-slate-700 flex items-center gap-1.5 shrink-0"
          >
            <Link2 className="w-3.5 h-3.5 text-slate-500" />
            Custom Mirror URL Override:
          </label>
          <input
            id="custom-mirror-url"
            type="url"
            value={mirrorUrl}
            onChange={(e) => setMirrorUrl(e.target.value)}
            placeholder="Optional mirror URL (.zip / .apk) e.g. for libhoudini or custom KernelSU builds"
            className="flex-1 px-3 py-1.5 text-sm bg-white border border-slate-300 rounded-lg focus:outline-none focus:ring-2 focus:ring-blue-600"
          />
        </div>
        {sdkSources && (
          <div className="text-xs font-mono text-slate-500 flex flex-col sm:flex-row sm:items-center gap-x-4 gap-y-1 pt-1 border-t border-slate-100">
            <span className="truncate">Tools XML: {sdkSources.tools_repository_xml_url}</span>
            <span className="truncate">SysImg XML: {sdkSources.sysimg_repository_xml_url}</span>
          </div>
        )}
      </div>

      {loading ? (
        <div className="bg-white border border-slate-200 rounded-xl p-8 text-sm text-slate-500">
          Loading packages from config/packages.json...
        </div>
      ) : (
        <div className="bg-white border border-slate-200 rounded-xl divide-y divide-slate-200">
          {packages.map((pkg) => (
            <div
              key={pkg.id}
              className="px-5 py-4 flex flex-col md:flex-row md:items-center justify-between gap-4"
            >
              <div className="space-y-1">
                <div className="font-semibold text-slate-900">{pkg.name}</div>
                <div className="text-xs text-slate-600">{pkg.description}</div>
                <div className="text-xs font-mono text-slate-500 flex flex-wrap items-center gap-x-2">
                  <span>Target: {pkg.target_android}</span>
                  <span aria-hidden="true">·</span>
                  <span>Source: {pkg.source_kind}</span>
                  <span aria-hidden="true">·</span>
                  <span>Arch: {pkg.arch_filter}</span>
                  <span aria-hidden="true">·</span>
                  <span>Repo: {pkg.repo ?? pkg.direct_url ?? 'local'}</span>
                  <span aria-hidden="true">·</span>
                  <span>chmod {pkg.chmod_file}/{pkg.chmod_dir}</span>
                </div>
              </div>

              <button
                type="button"
                disabled={resolvingId === pkg.id}
                onClick={() => handleResolveAndInstall(pkg)}
                className="px-3.5 py-2 text-xs font-medium text-white bg-slate-900 rounded-lg hover:bg-slate-800 disabled:opacity-60 flex items-center gap-1.5 whitespace-nowrap shrink-0"
              >
                <DownloadCloud className="w-3.5 h-3.5" />
                {resolvingId === pkg.id ? 'Resolving Release...' : 'Fetch & Install'}
              </button>
            </div>
          ))}
        </div>
      )}

      {adbLog.length > 0 && (
        <div className="bg-slate-900 text-slate-100 rounded-xl p-4 space-y-2">
          <div className="flex items-center gap-2 text-xs font-medium text-slate-400">
            <Terminal className="w-4 h-4" />
            ADB Package &amp; KernelSU Installer Output
          </div>
          <div className="font-mono text-xs space-y-1">
            {adbLog.map((line, i) => (
              <div key={i} className="text-slate-200 break-all">
                {line}
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
