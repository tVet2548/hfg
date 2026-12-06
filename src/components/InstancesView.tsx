import { useState } from 'react';
import {
  Play,
  Square,
  Copy,
  Archive,
  Trash2,
  Pencil,
  Check,
  Plus,
  PlaySquare,
} from 'lucide-react';
import { AndroidVersion, EmulatorInstance } from '../lib/instanceRules';

interface InstancesViewProps {
  instances: EmulatorInstance[];
  runningIds: string[];
  onCreate: (name: string, version: AndroidVersion) => void;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onStartAll: () => void;
  onClone: (id: string) => void;
  onRename: (id: string, name: string) => void;
  onBackup: (id: string) => void;
  onDelete: (id: string) => void;
  onToggleWritableSystem: (id: string) => void;
  onApplyPixelRom: (id: string) => void;
}

export function InstancesView({
  instances,
  runningIds,
  onCreate,
  onStart,
  onStop,
  onStartAll,
  onClone,
  onRename,
  onBackup,
  onDelete,
  onToggleWritableSystem,
  onApplyPixelRom,
}: InstancesViewProps) {
  const [newName, setNewName] = useState('');
  const [newVersion, setNewVersion] = useState<AndroidVersion>('android12');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingName, setEditingName] = useState('');

  const handleCreateSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const fallback = newVersion === 'android12' ? `Pixel 8 #${instances.length + 1}` : `Pixel 2 XL #${instances.length + 1}`;
    onCreate(newName.trim() || fallback, newVersion);
    setNewName('');
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold text-slate-900">Multi-Instance Manager</h1>
          <p className="text-sm text-slate-600 mt-0.5">
            Launch each Android virtual device in an isolated <span className="font-mono text-slate-800">LiteDroidPlayer.exe</span> process or clone via QCOW2 delta disks.
          </p>
        </div>
        <button
          type="button"
          onClick={onStartAll}
          className="px-4 py-2 text-sm font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 flex items-center gap-2 whitespace-nowrap shrink-0"
        >
          <PlaySquare className="w-4 h-4 text-blue-600" />
          Start All Instances
        </button>
      </div>

      {/* Create Instance Bar */}
      <form
        onSubmit={handleCreateSubmit}
        className="bg-white border border-slate-200 rounded-xl p-4 flex flex-col md:flex-row items-stretch md:items-end gap-3"
      >
        <div className="flex-1">
          <label htmlFor="new-instance-name" className="block text-xs font-medium text-slate-600 mb-1">
            Instance Name
          </label>
          <input
            id="new-instance-name"
            type="text"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            placeholder="e.g. Pixel 8 Gaming or Pixel 2 XL Light"
            className="w-full px-3 py-2 text-sm bg-white border border-slate-300 rounded-lg focus:outline-none focus:ring-2 focus:ring-blue-600"
          />
        </div>
        <div className="w-full md:w-72">
          <label htmlFor="new-instance-os" className="block text-xs font-medium text-slate-600 mb-1">
            Android System Image (Google AOSP x86_64)
          </label>
          <select
            id="new-instance-os"
            value={newVersion}
            onChange={(e) => setNewVersion(e.target.value as AndroidVersion)}
            className="w-full px-3 py-2 text-sm bg-white border border-slate-300 rounded-lg focus:outline-none focus:ring-2 focus:ring-blue-600"
          >
            <option value="android12">Android 12 (API 31 · Pixel 8 Material You)</option>
            <option value="android9">Android 9 (API 28 · Pixel 2 XL Lightweight)</option>
          </select>
        </div>
        <button
          type="submit"
          className="px-4 py-2 text-sm font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 flex items-center justify-center gap-2 whitespace-nowrap shrink-0"
        >
          <Plus className="w-4 h-4" />
          Create Instance
        </button>
      </form>

      {/* Instance Table */}
      {instances.length === 0 ? (
        <div className="bg-white border border-slate-200 rounded-xl p-10 text-center space-y-3">
          <p className="text-sm font-medium text-slate-900">No Android instances configured yet</p>
          <p className="text-xs text-slate-600">
            Create an Android 9 (Pixel 2 XL) or Android 12 (Pixel 8) instance above to get started.
          </p>
        </div>
      ) : (
        <div className="bg-white border border-slate-200 rounded-xl overflow-hidden">
          <div className="divide-y divide-slate-200">
            {instances.map((inst) => {
              const isRunning = runningIds.includes(inst.id);
              const isEditing = editingId === inst.id;

              return (
                <div
                  key={inst.id}
                  data-testid={`instance-row-${inst.id}`}
                  className="px-5 py-4 flex flex-col lg:flex-row lg:items-center justify-between gap-4 hover:bg-slate-50/70 transition-colors"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex items-center gap-2.5">
                      {isEditing ? (
                        <div className="flex items-center gap-2">
                          <input
                            type="text"
                            aria-label={`Rename ${inst.name}`}
                            value={editingName}
                            onChange={(e) => setEditingName(e.target.value)}
                            className="px-2.5 py-1 text-sm border border-blue-500 rounded-md focus:outline-none"
                          />
                          <button
                            type="button"
                            aria-label={`Save name for ${inst.name}`}
                            onClick={() => {
                              if (editingName.trim()) {
                                onRename(inst.id, editingName.trim());
                              }
                              setEditingId(null);
                            }}
                            className="p-1.5 text-emerald-700 hover:bg-emerald-50 rounded-md"
                          >
                            <Check className="w-4 h-4" />
                          </button>
                        </div>
                      ) : (
                        <>
                          <span className="font-semibold text-slate-900 truncate">{inst.name}</span>
                          <button
                            type="button"
                            aria-label={`Rename ${inst.name}`}
                            onClick={() => {
                              setEditingId(inst.id);
                              setEditingName(inst.name);
                            }}
                            className="p-1 text-slate-400 hover:text-slate-700 rounded"
                          >
                            <Pencil className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                    </div>

                    <div className="text-xs text-slate-600 flex flex-wrap items-center gap-x-2 gap-y-1 font-mono tabular-nums">
                      <span className="font-sans font-medium text-slate-700">
                        {inst.androidVersion === 'android12' ? 'Android 12 (API 31)' : 'Android 9 (API 28)'}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span>{inst.cpuCores} Cores</span>
                      <span aria-hidden="true">·</span>
                      <span>{inst.ramMb} MB RAM</span>
                      <span aria-hidden="true">·</span>
                      <span>{inst.resolution}</span>
                      <span aria-hidden="true">·</span>
                      <span>ADB :{inst.adbPort}</span>
                      <span aria-hidden="true">·</span>
                      <span>
                        {inst.diskUsageMb} MB {inst.isLinkedClone ? '(QCOW2 Linked Clone)' : ''}
                      </span>
                      {inst.writableSystemMod && (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="font-sans font-medium text-blue-700">-writable-system</span>
                        </>
                      )}
                      {isRunning && (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="font-sans font-semibold text-emerald-700">Running</span>
                        </>
                      )}
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-2 shrink-0">
                    {isRunning ? (
                      <button
                        type="button"
                        onClick={() => onStop(inst.id)}
                        className="px-3.5 py-2 text-xs font-medium text-amber-800 bg-amber-50 border border-amber-200 rounded-lg hover:bg-amber-100 flex items-center gap-1.5 whitespace-nowrap"
                      >
                        <Square className="w-3.5 h-3.5" />
                        Focus / Stop
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={() => onStart(inst.id)}
                        className="px-3.5 py-2 text-xs font-medium text-white bg-blue-600 rounded-lg hover:bg-blue-700 flex items-center gap-1.5 whitespace-nowrap"
                      >
                        <Play className="w-3.5 h-3.5" />
                        Start
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={() => onToggleWritableSystem(inst.id)}
                      className={`px-3 py-2 text-xs font-medium rounded-lg border whitespace-nowrap ${
                        inst.writableSystemMod
                          ? 'text-blue-700 bg-blue-50 border-blue-200'
                          : 'text-slate-700 bg-white border-slate-300 hover:bg-slate-50'
                      }`}
                    >
                      {inst.writableSystemMod ? 'ROM Mod: ON' : 'ROM Mod: OFF'}
                    </button>

                    <button
                      type="button"
                      onClick={() => onApplyPixelRom(inst.id)}
                      className="px-3 py-2 text-xs font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 whitespace-nowrap"
                    >
                      Pixel ROM
                    </button>

                    <button
                      type="button"
                      onClick={() => onClone(inst.id)}
                      className="px-3 py-2 text-xs font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 flex items-center gap-1.5 whitespace-nowrap"
                    >
                      <Copy className="w-3.5 h-3.5" />
                      Linked Clone
                    </button>

                    <button
                      type="button"
                      onClick={() => onBackup(inst.id)}
                      className="px-3 py-2 text-xs font-medium text-slate-700 bg-white border border-slate-300 rounded-lg hover:bg-slate-50 flex items-center gap-1.5 whitespace-nowrap"
                    >
                      <Archive className="w-3.5 h-3.5" />
                      Backup
                    </button>

                    <button
                      type="button"
                      aria-label={`Delete ${inst.name}`}
                      onClick={() => onDelete(inst.id)}
                      className="px-3 py-2 text-xs font-medium text-red-700 bg-white border border-slate-300 rounded-lg hover:bg-red-50 flex items-center gap-1.5 whitespace-nowrap"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                      Delete
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
