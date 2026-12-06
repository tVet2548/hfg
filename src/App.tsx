import { useEffect, useState } from 'react';
import {
  AndroidVersion,
  EmulatorInstance,
  createInstanceRecord,
  createLinkedCloneRecord,
} from './lib/instanceRules';
import {
  HARDWARE_PROFILES,
  HardwareProfile,
  SimulatedHardwareInput,
  evaluateHardware,
  profileSpecs,
} from './lib/hardwareRules';
import { FirstRunWizard } from './components/FirstRunWizard';
import { InstancesView } from './components/InstancesView';
import { PackagesView } from './components/PackagesView';
import { HardwareView } from './components/HardwareView';
import { PlayerWindow } from './components/PlayerWindow';
import { RepoInspectorView } from './components/RepoInspectorView';

type TabKey = 'instances' | 'packages' | 'hardware' | 'repository';

const STORAGE_KEY_INSTANCES = 'litedroid.instances.v1';
const STORAGE_KEY_WIZARD = 'litedroid.wizard_done.v1';

const DEFAULT_INSTANCES: EmulatorInstance[] = [
  {
    id: 'ld_pixel8_main',
    name: 'Pixel 8 Main',
    androidVersion: 'android12',
    cpuCores: 4,
    ramMb: 4096,
    resolution: '1600x900',
    dpi: 320,
    adbPort: 5554,
    isLinkedClone: false,
    parentId: null,
    diskUsageMb: 2450,
    installedPackages: ['Material You Monet', 'pixel_8.jpg'],
    writableSystemMod: false,
    susfsEnabled: false,
    createdAt: '2026-12-06T00:00:00.000Z',
  },
  {
    id: 'ld_pixel2_lite',
    name: 'Pixel 2 XL Lite',
    androidVersion: 'android9',
    cpuCores: 2,
    ramMb: 2048,
    resolution: '1280x720',
    dpi: 320,
    adbPort: 5556,
    isLinkedClone: false,
    parentId: null,
    diskUsageMb: 1680,
    installedPackages: ['pixel_2_xl.jpg', 'libhoudini'],
    writableSystemMod: false,
    susfsEnabled: false,
    createdAt: '2026-12-06T00:05:00.000Z',
  },
];

export default function App() {
  const autostart =
    typeof window !== 'undefined' &&
    new URLSearchParams(window.location.search).get('autostart') === '1';

  const [wizardOpen, setWizardOpen] = useState<boolean>(() => {
    if (autostart) return false;
    return localStorage.getItem(STORAGE_KEY_WIZARD) !== 'true';
  });

  const [activeTab, setActiveTab] = useState<TabKey>('instances');
  const [instances, setInstances] = useState<EmulatorInstance[]>(() => {
    try {
      const saved = localStorage.getItem(STORAGE_KEY_INSTANCES);
      if (saved) {
        const parsed = JSON.parse(saved) as EmulatorInstance[];
        if (Array.isArray(parsed) && parsed.length > 0) {
          return parsed.map((item) => ({
            ...item,
            writableSystemMod: Boolean(item.writableSystemMod),
            susfsEnabled: Boolean(item.susfsEnabled),
          }));
        }
      }
    } catch {
      // Zero-crash fallback to default seed instances
    }
    return DEFAULT_INSTANCES;
  });

  const [runningIds, setRunningIds] = useState<string[]>([]);
  const [focusedPlayerId, setFocusedPlayerId] = useState<string | null>(null);
  const [hardware, setHardware] = useState<SimulatedHardwareInput>(HARDWARE_PROFILES[2]);
  const [profile, setProfile] = useState<HardwareProfile>('balanced');
  const [portableMode, setPortableMode] = useState<boolean>(true);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY_INSTANCES, JSON.stringify(instances));
  }, [instances]);

  const finishWizard = () => {
    localStorage.setItem(STORAGE_KEY_WIZARD, 'true');
    setWizardOpen(false);
  };

  const handleCreate = (name: string, version: AndroidVersion) => {
    const spec = profileSpecs(profile);
    const created = createInstanceRecord(instances, {
      name,
      androidVersion: version,
      cpuCores: spec.cores,
      ramMb: spec.ramMb,
      resolution: spec.resolution,
    });
    setInstances((prev) => [...prev, created]);
    setNotice(`Created ${created.name} (ADB :${created.adbPort}).`);
  };

  const handleStart = (id: string) => {
    setRunningIds((prev) => (prev.includes(id) ? prev : [...prev, id]));
    setFocusedPlayerId(id);
  };

  const handleStopOrFocus = (id: string) => {
    if (focusedPlayerId === id) {
      setRunningIds((prev) => prev.filter((x) => x !== id));
      setFocusedPlayerId(null);
    } else {
      setFocusedPlayerId(id);
    }
  };

  const handleStartAll = () => {
    const allIds = instances.map((i) => i.id);
    setRunningIds(allIds);
    if (allIds[0]) setFocusedPlayerId(allIds[0]);
    setNotice(`Launched ${allIds.length} independent LiteDroidPlayer.exe processes.`);
  };

  const handleClone = (id: string) => {
    const source = instances.find((i) => i.id === id);
    if (!source) return;
    const cloned = createLinkedCloneRecord(instances, source);
    setInstances((prev) => [...prev, cloned]);
    setNotice(`Linked Clone "${cloned.name}" created (18 MB QCOW2 delta).`);
  };

  const handleRename = (id: string, name: string) => {
    setInstances((prev) => prev.map((i) => (i.id === id ? { ...i, name } : i)));
  };

  const handleBackup = (id: string) => {
    const target = instances.find((i) => i.id === id);
    if (!target) return;
    setNotice(`Exported backup archive backups/${target.id}.ldbak (${target.diskUsageMb} MB).`);
  };

  const handleDelete = (id: string) => {
    setInstances((prev) => prev.filter((i) => i.id !== id));
    setRunningIds((prev) => prev.filter((x) => x !== id));
    if (focusedPlayerId === id) setFocusedPlayerId(null);
  };

  const handleToggleWritableSystem = (id: string) => {
    const target = instances.find((i) => i.id === id);
    if (!target) return;
    const next = !target.writableSystemMod;
    setInstances((prev) =>
      prev.map((i) => (i.id === id ? { ...i, writableSystemMod: next } : i)),
    );
    setNotice(
      `${target.name}: -writable-system ROM Mod ${next ? 'ENABLED' : 'DISABLED'}.`,
    );
  };

  const handleApplyPixelRom = (id: string) => {
    const target = instances.find((i) => i.id === id);
    if (!target) return;
    const wp = target.androidVersion === 'android9' ? 'pixel_2_xl.jpg' : 'pixel_8.jpg';
    setNotice(
      `Pushed assets/wallpapers/${wp} -> /sdcard/Pictures/LiteDroid/, ran MEDIA_SCANNER_SCAN_FILE, and applied Pixel ROM preset on emulator-${target.adbPort}.`,
    );
  };

  const handleInstallPackage = (instanceId: string, packageLabel: string) => {
    setInstances((prev) =>
      prev.map((i) =>
        i.id === instanceId && !i.installedPackages.includes(packageLabel)
          ? {
              ...i,
              installedPackages: [...i.installedPackages, packageLabel],
              susfsEnabled:
                packageLabel.toLowerCase().includes('susfs') || i.susfsEnabled,
            }
          : i,
      ),
    );
    setNotice(`Installed "${packageLabel}" via ADB with 0644/0755 permissions.`);
  };

  const evalRes = evaluateHardware(hardware);
  const activePlayerInstance = instances.find((i) => i.id === focusedPlayerId) ?? null;

  return (
    <div className="min-h-screen bg-slate-50 text-slate-900 flex flex-col">
      {wizardOpen && (
        <FirstRunWizard
          hardware={hardware}
          onComplete={finishWizard}
          onSkip={finishWizard}
        />
      )}

      {/* Top Bar Contract: 3 zones separated by gap-8 */}
      <header className="bg-white border-b border-slate-200 px-6 py-3.5">
        <div className="max-w-6xl mx-auto flex items-center justify-between gap-8">
          <a
            href="#top"
            onClick={(e) => {
              e.preventDefault();
              setActiveTab('instances');
            }}
            className="text-lg font-bold tracking-tight text-slate-900 whitespace-nowrap shrink-0"
          >
            LiteDroid
          </a>

          <nav aria-label="Primary" className="flex items-center gap-6 text-sm font-medium">
            {(
              [
                ['instances', 'Instances'],
                ['packages', 'Packages'],
                ['hardware', 'Hardware'],
                ['repository', 'Source & CI'],
              ] as Array<[TabKey, string]>
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setActiveTab(key)}
                className={`py-1 border-b-2 transition-colors whitespace-nowrap shrink-0 ${
                  activeTab === key
                    ? 'border-blue-600 text-slate-900'
                    : 'border-transparent text-slate-600 hover:text-slate-900'
                }`}
              >
                {label}
              </button>
            ))}
          </nav>

          <div className="shrink-0">
            <button
              type="button"
              onClick={() => {
                if (instances[0]) handleStart(instances[0].id);
              }}
              className="px-4 py-2 text-xs font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 whitespace-nowrap shrink-0"
            >
              Launch Player
            </button>
          </div>
        </div>
      </header>

      <main className="flex-1 max-w-6xl w-full mx-auto px-6 py-8 space-y-6">
        {/* Clean Context Strip (No pills, typographic separators) */}
        <div className="flex flex-wrap items-center justify-between gap-3 text-xs text-slate-600 pb-4 border-b border-slate-200">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 font-mono tabular-nums">
            <span className="font-sans font-medium text-slate-800">
              {portableMode ? 'Portable Mode (./data)' : 'Installed Mode (%LOCALAPPDATA%)'}
            </span>
            <span aria-hidden="true">·</span>
            <span>{hardware.cpuBrand}</span>
            <span aria-hidden="true">·</span>
            <span>{evalRes.recommendedHypervisor}</span>
            <span aria-hidden="true">·</span>
            <span>{evalRes.recommendedGpuBackend}</span>
          </div>
          <button
            type="button"
            onClick={() => setWizardOpen(true)}
            className="text-xs font-medium text-blue-700 hover:underline whitespace-nowrap"
          >
            Run First-Time Setup Wizard
          </button>
        </div>

        {notice && (
          <div className="bg-white border border-slate-200 rounded-lg px-4 py-2.5 flex items-center justify-between gap-4 text-xs text-slate-800">
            <span>{notice}</span>
            <button
              type="button"
              onClick={() => setNotice(null)}
              className="text-slate-500 hover:text-slate-900 font-medium"
            >
              Dismiss
            </button>
          </div>
        )}

        {activePlayerInstance && (
          <PlayerWindow
            instance={activePlayerInstance}
            hardware={hardware}
            onClose={() => setFocusedPlayerId(null)}
          />
        )}

        {activeTab === 'instances' && (
          <InstancesView
            instances={instances}
            runningIds={runningIds}
            onCreate={handleCreate}
            onStart={handleStart}
            onStop={handleStopOrFocus}
            onStartAll={handleStartAll}
            onClone={handleClone}
            onRename={handleRename}
            onBackup={handleBackup}
            onDelete={handleDelete}
            onToggleWritableSystem={handleToggleWritableSystem}
            onApplyPixelRom={handleApplyPixelRom}
          />
        )}

        {activeTab === 'packages' && (
          <PackagesView
            instances={instances}
            onInstallToInstance={handleInstallPackage}
          />
        )}

        {activeTab === 'hardware' && (
          <HardwareView
            selectedHardware={hardware}
            selectedProfile={profile}
            portableMode={portableMode}
            onSelectHardware={(hw) => {
              setHardware(hw);
              setProfile(evaluateHardware(hw).recommendedProfile);
            }}
            onSelectProfile={setProfile}
            onTogglePortable={setPortableMode}
          />
        )}

        {activeTab === 'repository' && <RepoInspectorView />}
      </main>
    </div>
  );
}
