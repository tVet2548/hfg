import { useState, useEffect } from 'react';
import { CheckCircle2, ShieldCheck, HardDrive, Download } from 'lucide-react';
import { SimulatedHardwareInput, evaluateHardware } from '../lib/hardwareRules';

interface FirstRunWizardProps {
  hardware: SimulatedHardwareInput;
  onComplete: () => void;
  onSkip: () => void;
}

const SDK_STEPS = [
  { id: 'cmdline', label: 'cmdline-tools;latest', sizeMb: 142 },
  { id: 'platform', label: 'platform-tools (adb)', sizeMb: 18 },
  { id: 'emulator', label: 'AOSP emulator engine', sizeMb: 310 },
  { id: 'img31', label: 'system-images;android-31;default;x86_64', sizeMb: 1180 },
];

export function FirstRunWizard({ hardware, onComplete, onSkip }: FirstRunWizardProps) {
  const [downloading, setDownloading] = useState(false);
  const [stepIndex, setStepIndex] = useState(-1);
  const [progress, setProgress] = useState(0);
  const [done, setDone] = useState(false);

  const evalRes = evaluateHardware(hardware);

  useEffect(() => {
    if (!downloading || done) return;
    const timer = window.setInterval(() => {
      setProgress((prev) => {
        if (prev >= 100) {
          setDownloading(false);
          setDone(true);
          setStepIndex(SDK_STEPS.length - 1);
          return 100;
        }
        const next = Math.min(100, prev + 8);
        setStepIndex(Math.min(SDK_STEPS.length - 1, Math.floor((next / 100) * SDK_STEPS.length)));
        return next;
      });
    }, 120);
    return () => window.clearInterval(timer);
  }, [downloading, done]);

  return (
    <div className="fixed inset-0 z-50 bg-slate-900/50 backdrop-blur-xs flex items-center justify-center p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="wizard-title"
        className="w-full max-w-2xl bg-white border border-slate-200 rounded-xl shadow-xl p-6 space-y-6"
      >
        <div className="flex items-start justify-between gap-4">
          <div>
            <h2 id="wizard-title" className="text-xl font-bold text-slate-900">
              First-Time Setup &amp; Hardware Initialization
            </h2>
            <p className="text-sm text-slate-600 mt-1">
              Missing config, logs, and SDK folders were automatically created in Portable mode (./data) without errors.
            </p>
          </div>
          <span className="text-xs font-mono text-emerald-700 flex items-center gap-1.5 shrink-0">
            <ShieldCheck className="w-4 h-4" />
            Zero-Crash Init
          </span>
        </div>

        <div className="border-t border-b border-slate-200 py-4 grid grid-cols-1 sm:grid-cols-2 gap-4 text-sm">
          <div>
            <div className="text-xs font-medium text-slate-500">Detected Hardware</div>
            <div className="font-medium text-slate-900 mt-1">{hardware.cpuBrand}</div>
            <div className="text-xs text-slate-600 font-mono tabular-nums mt-0.5">
              {hardware.physicalCores}C/{hardware.logicalThreads}T · {(hardware.totalRamMb / 1024).toFixed(0)} GB RAM · {hardware.gpuName}
            </div>
          </div>
          <div>
            <div className="text-xs font-medium text-slate-500">Auto-Adapted Backend</div>
            <div className="font-medium text-blue-700 mt-1 font-mono">
              {evalRes.recommendedHypervisor} · {evalRes.recommendedGpuBackend}
            </div>
            <div className="text-xs text-slate-600 mt-0.5">
              Preset: {evalRes.recommendedProfile}
              {evalRes.legacyIvyBridgeMode ? ' · Non-AVX2 safe flags' : ''}
            </div>
          </div>
        </div>

        <div className="space-y-3">
          <div className="flex items-center justify-between text-xs text-slate-600">
            <span className="font-medium text-slate-900 flex items-center gap-1.5">
              <HardDrive className="w-4 h-4 text-slate-500" />
              Google SDK &amp; System Image Bootstrap (SHA-256 + Resume)
            </span>
            <span className="font-mono tabular-nums">{progress}%</span>
          </div>

          <div className="h-2 w-full bg-slate-100 rounded-full overflow-hidden">
            <div
              className={`h-full transition-all duration-150 ${done ? 'bg-emerald-600' : 'bg-blue-600'}`}
              style={{ width: `${progress}%` }}
            />
          </div>

          <div className="grid grid-cols-2 gap-2 pt-1">
            {SDK_STEPS.map((s, idx) => {
              const completed = done || idx < stepIndex;
              const active = downloading && idx === stepIndex;
              return (
                <div
                  key={s.id}
                  className="text-xs font-mono flex items-center justify-between border border-slate-200 rounded-md px-2.5 py-1.5 text-slate-700"
                >
                  <span className="truncate">{s.label}</span>
                  <span className="ml-2 shrink-0 text-slate-500 tabular-nums">
                    {completed ? 'SHA-256 OK' : active ? 'Fetching' : `${s.sizeMb} MB`}
                  </span>
                </div>
              );
            })}
          </div>
        </div>

        <div className="flex items-center justify-end gap-3 pt-2">
          <button
            type="button"
            onClick={onSkip}
            className="px-4 py-2 text-sm font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 whitespace-nowrap"
          >
            Open Manager
          </button>
          {done ? (
            <button
              type="button"
              onClick={onComplete}
              className="px-4 py-2 text-sm font-medium text-white bg-emerald-600 rounded-lg hover:bg-emerald-700 flex items-center gap-2 whitespace-nowrap"
            >
              <CheckCircle2 className="w-4 h-4" />
              Enter LiteDroid Manager
            </button>
          ) : (
            <button
              type="button"
              disabled={downloading}
              onClick={() => setDownloading(true)}
              className="px-4 py-2 text-sm font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 disabled:opacity-60 flex items-center gap-2 whitespace-nowrap"
            >
              <Download className="w-4 h-4" />
              {downloading ? 'Downloading SDK...' : 'Download SDK & Initialize'}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
