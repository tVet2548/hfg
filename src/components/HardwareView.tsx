import { useState } from 'react';
import { Cpu, ShieldAlert, CheckCircle2, Play } from 'lucide-react';
import {
  FallbackBootResult,
  HARDWARE_PROFILES,
  HardwareProfile,
  SimulatedHardwareInput,
  evaluateHardware,
  profileSpecs,
  simulateMultiLayerBoot,
} from '../lib/hardwareRules';

interface HardwareViewProps {
  selectedHardware: SimulatedHardwareInput;
  selectedProfile: HardwareProfile;
  portableMode: boolean;
  onSelectHardware: (hw: SimulatedHardwareInput) => void;
  onSelectProfile: (profile: HardwareProfile) => void;
  onTogglePortable: (portable: boolean) => void;
}

export function HardwareView({
  selectedHardware,
  selectedProfile,
  portableMode,
  onSelectHardware,
  onSelectProfile,
  onTogglePortable,
}: HardwareViewProps) {
  const [bootTest, setBootTest] = useState<FallbackBootResult | null>(null);
  const evalRes = evaluateHardware(selectedHardware);

  const runFallbackTest = () => {
    const res = simulateMultiLayerBoot(
      evalRes,
      Boolean(selectedHardware.simulateDriverCrashOnFirstBoot),
    );
    setBootTest(res);
  };

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-bold text-slate-900">Hardware Auto-Adapt &amp; Fallback</h1>
        <p className="text-sm text-slate-600 mt-0.5">
          Supports Intel (including Ivy Bridge Core i5-3475S without AVX2) and AMD Ryzen/FX with automatic WHPX → AEHD → swiftshader_indirect boot recovery.
        </p>
      </div>

      {/* Hardware Profile Simulator */}
      <div className="bg-white border border-slate-200 rounded-xl p-5 space-y-4">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-900 flex items-center gap-2">
              <Cpu className="w-4 h-4 text-blue-600" />
              Host Hardware Probe Target
            </h2>
            <p className="text-xs text-slate-500 mt-0.5">
              Switch host machine profiles to verify non-AVX2 Intel, AMD WHPX, and driver-crash fallback behavior.
            </p>
          </div>
          <select
            aria-label="Select Host Hardware Profile"
            value={selectedHardware.id}
            onChange={(e) => {
              const found = HARDWARE_PROFILES.find((p) => p.id === e.target.value);
              if (found) {
                onSelectHardware(found);
                setBootTest(null);
              }
            }}
            className="px-3 py-2 text-sm bg-white border border-slate-300 rounded-lg"
          >
            {HARDWARE_PROFILES.map((p) => (
              <option key={p.id} value={p.id}>
                {p.label}
              </option>
            ))}
          </select>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-3 gap-4 pt-2 border-t border-slate-200 text-sm">
          <div>
            <div className="text-xs text-slate-500">Processor &amp; Instruction Set</div>
            <div className="font-medium text-slate-900 mt-1">{selectedHardware.cpuBrand}</div>
            <div className="text-xs font-mono text-slate-600 mt-0.5 tabular-nums">
              AVX2: {selectedHardware.supportsAvx2 ? 'Supported' : 'Not Present (Ivy Bridge Safe)'}
            </div>
          </div>

          <div>
            <div className="text-xs text-slate-500">Hypervisor &amp; GPU Adapter</div>
            <div className="font-medium text-slate-900 mt-1">{selectedHardware.gpuName}</div>
            <div className="text-xs font-mono text-blue-700 mt-0.5">
              {evalRes.recommendedHypervisor} · {evalRes.recommendedGpuBackend}
            </div>
          </div>

          <div>
            <div className="text-xs text-slate-500">QEMU Engine Flags</div>
            <div className="font-mono text-xs text-slate-800 mt-1">
              {evalRes.qemuExtraFlags.length > 0
                ? evalRes.qemuExtraFlags.join(' ')
                : '-accel ' + evalRes.recommendedHypervisor + ' -gpu ' + evalRes.recommendedGpuBackend}
            </div>
          </div>
        </div>

        {evalRes.notes.length > 0 && (
          <div className="text-xs text-slate-700 bg-slate-50 border border-slate-200 rounded-lg p-3 space-y-1">
            {evalRes.notes.map((n, idx) => (
              <div key={idx}>{n}</div>
            ))}
          </div>
        )}
      </div>

      {/* 3 Performance Presets */}
      <div className="bg-white border border-slate-200 rounded-xl p-5 space-y-4">
        <h2 className="text-sm font-semibold text-slate-900">Recommended Performance Tiers</h2>
        <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
          {(['light', 'balanced', 'performance'] as HardwareProfile[]).map((tier) => {
            const spec = profileSpecs(tier);
            const active = selectedProfile === tier;
            return (
              <button
                key={tier}
                type="button"
                onClick={() => onSelectProfile(tier)}
                className={`text-left p-4 rounded-lg border transition-colors ${
                  active
                    ? 'border-blue-600 bg-blue-50/50'
                    : 'border-slate-200 bg-white hover:bg-slate-50'
                }`}
              >
                <div className="font-semibold text-sm text-slate-900 capitalize">{tier}</div>
                <div className="text-xs font-mono text-slate-600 mt-1 tabular-nums">
                  {spec.cores} Cores · {spec.ramMb} MB · {spec.resolution}
                </div>
              </button>
            );
          })}
        </div>
      </div>

      {/* Multi-Layer Boot Fallback Test & Portable Mode */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        <div className="bg-white border border-slate-200 rounded-xl p-5 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-sm font-semibold text-slate-900">Multi-Layer Boot Fallback</h2>
            <button
              type="button"
              onClick={runFallbackTest}
              className="px-3 py-1.5 text-xs font-medium text-white bg-slate-900 rounded-lg hover:bg-slate-800 flex items-center gap-1.5"
            >
              <Play className="w-3.5 h-3.5" />
              Test Boot Resilience
            </button>
          </div>
          <p className="text-xs text-slate-600">
            Simulates first-boot hardware acceleration failure and verifies automatic downgrade to <span className="font-mono">swiftshader_indirect</span> so Android still boots cleanly.
          </p>

          {bootTest && (
            <div className="space-y-2 pt-2 border-t border-slate-200 text-xs">
              {bootTest.attempts.map((att) => (
                <div key={att.layer} className="flex items-center justify-between font-mono">
                  <span>
                    Layer {att.layer}: {att.hypervisor} + {att.gpu}
                  </span>
                  <span className={att.outcome === 'ok' ? 'text-emerald-700 font-semibold' : 'text-amber-700'}>
                    {att.outcome === 'ok' ? 'Booted' : 'Driver Error -> Fallback'}
                  </span>
                </div>
              ))}
              {bootTest.optimizationHint && (
                <div className="flex items-start gap-2 text-amber-800 bg-amber-50 border border-amber-200 rounded-lg p-2.5 mt-2">
                  <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
                  <span>{bootTest.optimizationHint}</span>
                </div>
              )}
              {!bootTest.fallbackTriggered && (
                <div className="flex items-center gap-2 text-emerald-700 font-medium">
                  <CheckCircle2 className="w-4 h-4" />
                  Hardware acceleration booted cleanly on Layer 1.
                </div>
              )}
            </div>
          )}
        </div>

        <div className="bg-white border border-slate-200 rounded-xl p-5 space-y-3">
          <h2 className="text-sm font-semibold text-slate-900">Storage &amp; Installer Mode</h2>
          <p className="text-xs text-slate-600">
            Portable mode stores config, logs, SDK, and instances inside <span className="font-mono">./data</span> next to the executables. Installed mode uses <span className="font-mono">%LOCALAPPDATA%\LiteDroid</span>.
          </p>
          <div className="flex items-center gap-2 pt-1">
            <button
              type="button"
              onClick={() => onTogglePortable(true)}
              className={`px-3 py-1.5 text-xs font-medium rounded-lg border ${
                portableMode ? 'border-blue-600 bg-blue-50 text-blue-800' : 'border-slate-300 text-slate-700'
              }`}
            >
              Portable (./data)
            </button>
            <button
              type="button"
              onClick={() => onTogglePortable(false)}
              className={`px-3 py-1.5 text-xs font-medium rounded-lg border ${
                !portableMode ? 'border-blue-600 bg-blue-50 text-blue-800' : 'border-slate-300 text-slate-700'
              }`}
            >
              Installed (%LOCALAPPDATA%)
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
