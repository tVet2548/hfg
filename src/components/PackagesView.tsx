import { useEffect, useRef, useState } from 'react';
import { RefreshCw, Upload, DownloadCloud, Terminal } from 'lucide-react';
import {
  EmulatorInstance,
  PackageManifestItem,
  validateLocalPackageFileName,
} from '../lib/instanceRules';

interface PackagesViewProps {
  instances: EmulatorInstance[];
  onInstallToInstance: (instanceId: string, packageLabel: string) => void;
}

export function PackagesView({ instances, onInstallToInstance }: PackagesViewProps) {
  const [packages, setPackages] = useState<PackageManifestItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [selectedInstanceId, setSelectedInstanceId] = useState<string>(instances[0]?.id ?? '');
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
        const data = (await resp.json()) as { packages: PackageManifestItem[] };
        setPackages(data.packages);
      }
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadManifest();
  }, []);

  const appendLog = (line: string) => {
    setAdbLog((prev) => [...prev.slice(-8), line]);
  };

  const handleResolveAndInstall = async (pkg: PackageManifestItem) => {
    const targetInst = instances.find((i) => i.id === selectedInstanceId) ?? instances[0];
    if (!targetInst) {
      appendLog('Error: Create an instance first before installing packages.');
      return;
    }

    setResolvingId(pkg.id);
    appendLog(`Reading ${pkg.id} from config/packages.json (repo: ${pkg.github_repo ?? 'local'})...`);

    try {
      if (pkg.github_repo) {
        const resp = await fetch(
          `/api/packages/resolve-github?repo=${encodeURIComponent(pkg.github_repo)}&arch=${encodeURIComponent(pkg.arch_filter)}`,
        );
        const data = (await resp.json()) as {
          resolved: boolean;
          tag?: string;
          asset?: { name: string; browser_download_url: string } | null;
          note?: string;
        };

        if (data.resolved && data.asset) {
          appendLog(`GitHub Releases API resolved ${data.tag}: ${data.asset.name}`);
        } else {
          appendLog(
            `GitHub API notice: ${data.note ?? 'No direct asset matched'}; ready for local .zip/.apk fallback.`,
          );
        }
      }

      const dest = pkg.system_dest_dir ?? '/data/local/tmp';
      appendLog(
        `adb -s emulator-${targetInst.adbPort} root && remount && push -> ${dest} && chmod ${pkg.chmod_file}/${pkg.chmod_dir}`,
      );
      if (pkg.requires_reboot) {
        appendLog(`adb -s emulator-${targetInst.adbPort} reboot`);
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

    if (validation.kind === 'apk') {
      appendLog(`adb -s emulator-${targetInst.adbPort} install -r -g "${file.name}"`);
    } else {
      appendLog(
        `Extracting "${file.name}" -> adb push to /system -> find /system -type f -exec chmod 0644 {} + -> chmod 0755 bins -> reboot`,
      );
    }
    onInstallToInstance(targetInst.id, file.name);
    e.target.value = '';
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold text-slate-900">Additional Packages</h1>
          <p className="text-sm text-slate-600 mt-0.5">
            Loaded dynamically from <span className="font-mono text-slate-800">config/packages.json</span> with GitHub Releases API resolution and local .zip/.apk ADB installation.
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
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
            className="px-3.5 py-2 text-sm font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 flex items-center gap-1.5 whitespace-nowrap"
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
            className="px-4 py-2 text-sm font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 flex items-center gap-1.5 whitespace-nowrap"
          >
            <Upload className="w-4 h-4" />
            Install Local (.zip / .apk)
          </button>
        </div>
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
                  <span>Arch: {pkg.arch_filter}</span>
                  <span aria-hidden="true">·</span>
                  <span>Repo: {pkg.github_repo ?? 'local'}</span>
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
                {resolvingId === pkg.id ? 'Resolving GitHub Release...' : 'Fetch & Install'}
              </button>
            </div>
          ))}
        </div>
      )}

      {adbLog.length > 0 && (
        <div className="bg-slate-900 text-slate-100 rounded-xl p-4 space-y-2">
          <div className="flex items-center gap-2 text-xs font-medium text-slate-400">
            <Terminal className="w-4 h-4" />
            ADB Package Installer Output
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
