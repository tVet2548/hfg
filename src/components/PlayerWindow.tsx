import { useState } from 'react';
import {
  Home,
  ArrowLeft,
  Square,
  Volume2,
  VolumeX,
  RotateCw,
  Camera,
  Video,
  Keyboard,
  RefreshCw,
  Leaf,
  EyeOff,
  X,
  Settings,
  Terminal,
  Sparkles,
  ShoppingBag,
} from 'lucide-react';
import { EmulatorInstance } from '../lib/instanceRules';
import { SimulatedHardwareInput, evaluateHardware } from '../lib/hardwareRules';

interface PlayerWindowProps {
  instance: EmulatorInstance;
  hardware: SimulatedHardwareInput;
  onClose: () => void;
}

interface KeyNode {
  id: string;
  label: string;
  x: number;
  y: number;
}

const PIXEL_2_XL_WALLPAPER = '/src/assets/images/pixel_two_wallpaper_1796561578549.jpg';
const PIXEL_8_WALLPAPER = '/src/assets/images/pixel_eight_wallpaper_1796561578599.jpg';

export function PlayerWindow({ instance, hardware, onClose }: PlayerWindowProps) {
  const [landscape, setLandscape] = useState(true);
  const [volume, setVolume] = useState(75);
  const [recording, setRecording] = useState(false);
  const [keymapVisible, setKeymapVisible] = useState(false);
  const [syncMode, setSyncMode] = useState(false);
  const [ecoMode, setEcoMode] = useState(false);
  const [bossHidden, setBossHidden] = useState(false);
  const [activeApp, setActiveApp] = useState<'home' | 'settings' | 'setup' | 'adb'>('home');
  const [shotFlash, setShotFlash] = useState(false);
  const [keyNodes, setKeyNodes] = useState<KeyNode[]>([
    { id: 'wasd', label: 'WASD', x: 20, y: 72 },
    { id: 'fire', label: 'LMB', x: 82, y: 68 },
  ]);

  const evalRes = evaluateHardware(hardware);
  const isAndroid12 = instance.androidVersion === 'android12';
  const wallpaper = isAndroid12 ? PIXEL_8_WALLPAPER : PIXEL_2_XL_WALLPAPER;

  const triggerScreenshot = () => {
    setShotFlash(true);
    window.setTimeout(() => setShotFlash(false), 260);
  };

  const handleViewportClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!keymapVisible) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = Math.round(((e.clientX - rect.left) / rect.width) * 100);
    const y = Math.round(((e.clientY - rect.top) / rect.height) * 100);
    setKeyNodes((prev) => [
      ...prev,
      { id: `k_${Date.now()}`, label: `K${prev.length + 1}`, x, y },
    ]);
  };

  if (bossHidden) {
    return (
      <div className="bg-white border border-slate-200 rounded-xl p-8 text-center space-y-4">
        <p className="text-sm font-medium text-slate-900">
          Boss Key Active (Ctrl+Alt+H) — {instance.name} is hidden and audio muted.
        </p>
        <button
          type="button"
          onClick={() => setBossHidden(false)}
          className="px-4 py-2 text-sm font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700"
        >
          Restore LiteDroidPlayer Window
        </button>
      </div>
    );
  }

  return (
    <div
      data-testid="litedroid-player-window"
      className="bg-slate-950 border border-slate-800 rounded-xl overflow-hidden shadow-2xl text-slate-100"
    >
      {/* Window Titlebar */}
      <div className="h-10 px-4 bg-slate-900 border-b border-slate-800 flex items-center justify-between gap-4">
        <div className="text-xs font-medium text-slate-200 flex items-center gap-2 truncate">
          <span>LiteDroidPlayer.exe</span>
          <span className="text-slate-500">·</span>
          <span>{instance.name}</span>
          <span className="text-slate-500">·</span>
          <span className="font-mono text-slate-400">
            {evalRes.recommendedHypervisor} / {evalRes.recommendedGpuBackend}
          </span>
          {ecoMode && <span className="font-mono text-emerald-400">· ECO 15 FPS</span>}
          {syncMode && <span className="font-mono text-blue-400">· MULTI-SYNC ON</span>}
        </div>
        <button
          type="button"
          aria-label="Close LiteDroidPlayer"
          onClick={onClose}
          className="p-1 text-slate-400 hover:text-white rounded"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Embedded HWND Surface + Right Slint Toolbar */}
      <div className="flex flex-col md:flex-row">
        <div className="flex-1 p-3 flex items-center justify-center bg-black min-h-[420px]">
          <div
            onClick={handleViewportClick}
            className={`relative overflow-hidden rounded-xl border border-slate-800 transition-all duration-200 select-none ${
              landscape ? 'w-full max-w-[920px] aspect-video' : 'w-[270px] aspect-[9/16]'
            } ${keymapVisible ? 'cursor-crosshair' : ''}`}
          >
            <img
              src={wallpaper}
              alt={isAndroid12 ? 'Pixel 8 Material You wallpaper' : 'Pixel 2 XL wallpaper'}
              referrerPolicy="no-referrer"
              className="absolute inset-0 w-full h-full object-cover"
            />
            <div className="absolute inset-0 bg-gradient-to-t from-black/70 via-black/20 to-black/30" />

            {/* Android Status Bar */}
            <div className="relative z-10 px-4 py-2 flex items-center justify-between text-[11px] font-mono text-white/90">
              <span>{isAndroid12 ? 'Pixel 8 · Android 12' : 'Pixel 2 XL · Android 9'}</span>
              <span>Vol {volume}% · ADB :{instance.adbPort}</span>
            </div>

            {/* Interactive Android Screen Content */}
            <div className="relative z-10 h-[calc(100%-36px)] p-5 flex flex-col justify-between">
              {activeApp === 'home' && (
                <>
                  <div className="space-y-1">
                    <div className="text-3xl font-bold text-white font-mono tabular-nums">12:00</div>
                    <div className="text-xs text-white/80">
                      {isAndroid12
                        ? 'Material You Monet Active · Bloatware Stripped'
                        : 'Lightweight AOSP Pie · Pixel 2 XL Preset'}
                    </div>
                  </div>

                  <div className="grid grid-cols-4 gap-3 max-w-sm">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveApp('setup');
                      }}
                      className="flex flex-col items-center gap-1 text-white text-xs hover:opacity-90"
                    >
                      <span className="w-11 h-11 rounded-2xl bg-blue-600/90 flex items-center justify-center">
                        <Sparkles className="w-5 h-5" />
                      </span>
                      <span>Pixel Setup</span>
                    </button>

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveApp('settings');
                      }}
                      className="flex flex-col items-center gap-1 text-white text-xs hover:opacity-90"
                    >
                      <span className="w-11 h-11 rounded-2xl bg-slate-800/90 flex items-center justify-center">
                        <Settings className="w-5 h-5" />
                      </span>
                      <span>Settings</span>
                    </button>

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveApp('adb');
                      }}
                      className="flex flex-col items-center gap-1 text-white text-xs hover:opacity-90"
                    >
                      <span className="w-11 h-11 rounded-2xl bg-emerald-700/90 flex items-center justify-center">
                        <Terminal className="w-5 h-5" />
                      </span>
                      <span>Packages</span>
                    </button>

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveApp('setup');
                      }}
                      className="flex flex-col items-center gap-1 text-white text-xs hover:opacity-90"
                    >
                      <span className="w-11 h-11 rounded-2xl bg-amber-600/90 flex items-center justify-center">
                        <ShoppingBag className="w-5 h-5" />
                      </span>
                      <span>Play Store</span>
                    </button>
                  </div>
                </>
              )}

              {activeApp === 'setup' && (
                <div className="my-auto bg-white/95 text-slate-900 rounded-xl p-5 max-w-sm space-y-3">
                  {isAndroid12 && (
                    <div className="flex items-center gap-2 py-1" aria-hidden="true">
                      <span className="w-4 h-4 rounded bg-blue-600 animate-bounce" />
                      <span className="w-4 h-4 rounded-full bg-emerald-500 animate-bounce [animation-delay:120ms]" />
                      <span className="w-4 h-4 rounded bg-amber-500 animate-bounce [animation-delay:240ms]" />
                    </div>
                  )}
                  <div className="font-bold text-sm">
                    {isAndroid12 ? 'Google Pixel Experience (MindTheGapps)' : 'Android 9 Setup'}
                  </div>
                  <p className="text-xs text-slate-600">
                    {isAndroid12
                      ? 'Lawnchair Pixel Launcher, Material You Monet, and Pixel SetupWizard overlay ready.'
                      : 'Lightweight Pixel 2 XL home with libhoudini ARM translation support.'}
                  </p>
                  <button
                    type="button"
                    onClick={() => setActiveApp('home')}
                    className="px-3 py-1.5 text-xs font-medium text-white bg-blue-600 rounded-lg"
                  >
                    Return Home
                  </button>
                </div>
              )}

              {activeApp === 'settings' && (
                <div className="my-auto bg-slate-900/95 text-slate-100 border border-slate-700 rounded-xl p-4 max-w-md space-y-2 text-xs font-mono">
                  <div className="font-sans font-bold text-sm">About Emulated Pixel</div>
                  <div>Model: {isAndroid12 ? 'Pixel 8 (Monet)' : 'Pixel 2 XL'}</div>
                  <div>ABI: x86_64, arm64-v8a, armeabi-v7a</div>
                  <div>GPU: {evalRes.recommendedGpuBackend}</div>
                  <div>RAM: {instance.ramMb} MB · Cores: {instance.cpuCores}</div>
                </div>
              )}

              {activeApp === 'adb' && (
                <div className="my-auto bg-slate-900/95 text-slate-100 border border-slate-700 rounded-xl p-4 max-w-md space-y-1.5 text-xs font-mono">
                  <div className="font-sans font-bold text-sm">Installed System Overlays</div>
                  {instance.installedPackages.map((p, idx) => (
                    <div key={idx} className="text-emerald-400">
                      [0644/0755] {p}
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Keymapper Interactive Overlay */}
            {keymapVisible && (
              <div className="absolute inset-0 z-20 bg-slate-950/40">
                <div className="absolute top-2 left-3 text-[11px] font-mono text-white bg-slate-900/80 px-2 py-1 rounded">
                  Keymapper Active — Click anywhere to bind key
                </div>
                {keyNodes.map((node) => (
                  <div
                    key={node.id}
                    style={{ left: `${node.x}%`, top: `${node.y}%` }}
                    className="absolute -translate-x-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-blue-600/90 border-2 border-white text-white text-[11px] font-bold flex items-center justify-center shadow"
                  >
                    {node.label}
                  </div>
                ))}
              </div>
            )}

            {shotFlash && <div className="absolute inset-0 z-30 bg-white/80 pointer-events-none" />}
          </div>
        </div>

        {/* Slint Side Toolbar */}
        <aside
          aria-label="Emulator Player Controls"
          className="w-full md:w-28 bg-slate-900 border-t md:border-t-0 md:border-l border-slate-800 p-2 grid grid-cols-6 md:grid-cols-2 gap-1 content-start"
        >
          <button
            type="button"
            onClick={() => setActiveApp('home')}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <Home className="w-3.5 h-3.5" />
            <span>Home</span>
          </button>
          <button
            type="button"
            onClick={() => setActiveApp('home')}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <ArrowLeft className="w-3.5 h-3.5" />
            <span>Back</span>
          </button>
          <button
            type="button"
            onClick={() => setActiveApp('settings')}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <Square className="w-3.5 h-3.5" />
            <span>Recents</span>
          </button>
          <button
            type="button"
            onClick={() => setVolume((v) => Math.min(100, v + 15))}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <Volume2 className="w-3.5 h-3.5" />
            <span>Vol +</span>
          </button>
          <button
            type="button"
            onClick={() => setVolume((v) => Math.max(0, v - 15))}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <VolumeX className="w-3.5 h-3.5" />
            <span>Vol -</span>
          </button>
          <button
            type="button"
            onClick={() => setLandscape((l) => !l)}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <RotateCw className="w-3.5 h-3.5" />
            <span>Rotate</span>
          </button>
          <button
            type="button"
            onClick={triggerScreenshot}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <Camera className="w-3.5 h-3.5" />
            <span>Shot</span>
          </button>
          <button
            type="button"
            onClick={() => setRecording((r) => !r)}
            className={`p-2 rounded-lg flex flex-col items-center gap-1 text-[10px] ${
              recording ? 'bg-red-600 text-white' : 'hover:bg-slate-800 text-slate-200'
            }`}
          >
            <Video className="w-3.5 h-3.5" />
            <span>{recording ? 'Stop' : 'Rec'}</span>
          </button>
          <button
            type="button"
            onClick={() => setKeymapVisible((k) => !k)}
            className={`p-2 rounded-lg flex flex-col items-center gap-1 text-[10px] ${
              keymapVisible ? 'bg-blue-600 text-white' : 'hover:bg-slate-800 text-slate-200'
            }`}
          >
            <Keyboard className="w-3.5 h-3.5" />
            <span>Keymap</span>
          </button>
          <button
            type="button"
            onClick={() => setSyncMode((s) => !s)}
            className={`p-2 rounded-lg flex flex-col items-center gap-1 text-[10px] ${
              syncMode ? 'bg-blue-600 text-white' : 'hover:bg-slate-800 text-slate-200'
            }`}
          >
            <RefreshCw className="w-3.5 h-3.5" />
            <span>Sync</span>
          </button>
          <button
            type="button"
            onClick={() => setEcoMode((e) => !e)}
            className={`p-2 rounded-lg flex flex-col items-center gap-1 text-[10px] ${
              ecoMode ? 'bg-emerald-600 text-white' : 'hover:bg-slate-800 text-slate-200'
            }`}
          >
            <Leaf className="w-3.5 h-3.5" />
            <span>Eco</span>
          </button>
          <button
            type="button"
            onClick={() => setBossHidden(true)}
            className="p-2 rounded-lg hover:bg-slate-800 flex flex-col items-center gap-1 text-[10px] text-slate-200"
          >
            <EyeOff className="w-3.5 h-3.5" />
            <span>Boss</span>
          </button>
        </aside>
      </div>
    </div>
  );
}
