import { useEffect, useState } from 'react';
import { FileCode2, Copy, Check } from 'lucide-react';

interface RepoFileEntry {
  path: string;
  bytes: number;
}

export function RepoInspectorView() {
  const [files, setFiles] = useState<RepoFileEntry[]>([]);
  const [selectedPath, setSelectedPath] = useState<string>('Cargo.toml');
  const [content, setContent] = useState<string>('');
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    fetch('/api/repo/tree')
      .then((r) => r.json())
      .then((data: { files: RepoFileEntry[] }) => {
        setFiles(data.files);
      });
  }, []);

  useEffect(() => {
    if (!selectedPath) return;
    fetch(`/api/repo/file?path=${encodeURIComponent(selectedPath)}`)
      .then((r) => r.json())
      .then((data: { content?: string }) => {
        setContent(data.content ?? '');
      });
  }, [selectedPath]);

  const handleCopy = async () => {
    await navigator.clipboard.writeText(content);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-xl font-bold text-slate-900">Rust, Slint UI &amp; Windows Installer Sources</h1>
        <p className="text-sm text-slate-600 mt-0.5">
          Live view of the Cargo workspace, standalone <span className="font-mono">.slint</span> UI files, <span className="font-mono">config/packages.json</span>, Inno Setup/NSIS scripts, and GitHub Actions workflow on disk.
        </p>
      </div>

      <div className="bg-white border border-slate-200 rounded-xl overflow-hidden grid grid-cols-1 lg:grid-cols-12 min-h-[540px]">
        <div className="lg:col-span-5 border-b lg:border-b-0 lg:border-r border-slate-200 p-2 max-h-[540px] overflow-y-auto">
          {files.map((f) => {
            const active = f.path === selectedPath;
            const sizeText = f.bytes >= 1024 ? `${(f.bytes / 1024).toFixed(1)} KB` : `${f.bytes} B`;
            return (
              <button
                key={f.path}
                type="button"
                onClick={() => setSelectedPath(f.path)}
                className={`w-full text-left px-3 py-2 rounded-lg text-[11px] font-mono flex items-center justify-between gap-2 ${
                  active ? 'bg-blue-50 text-blue-800 font-semibold' : 'text-slate-700 hover:bg-slate-50'
                }`}
              >
                <span className="truncate flex items-center gap-2">
                  <FileCode2 className="w-3.5 h-3.5 shrink-0" />
                  {f.path}
                </span>
                <span className="text-slate-400 tabular-nums shrink-0">{sizeText}</span>
              </button>
            );
          })}
        </div>

        <div className="lg:col-span-7 flex flex-col bg-slate-950 text-slate-100">
          <div className="px-4 py-2.5 border-b border-slate-800 flex items-center justify-between">
            <span className="text-xs font-mono text-slate-300">{selectedPath}</span>
            <button
              type="button"
              onClick={handleCopy}
              className="px-2.5 py-1 text-xs font-medium text-slate-200 bg-slate-800 rounded hover:bg-slate-700 flex items-center gap-1.5"
            >
              {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
              {copied ? 'Copied' : 'Copy'}
            </button>
          </div>
          <pre className="p-4 text-xs font-mono leading-relaxed overflow-auto max-h-[490px] text-slate-200">
            <code>{content}</code>
          </pre>
        </div>
      </div>
    </div>
  );
}
