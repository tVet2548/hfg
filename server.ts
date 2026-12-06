import express from 'express';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = __dirname;

const REPO_ALLOWLIST = [
  'Cargo.toml',
  'README.md',
  'config/packages.json',
  'crates/litedroid-core/Cargo.toml',
  'crates/litedroid-core/src/lib.rs',
  'crates/litedroid-core/src/paths.rs',
  'crates/litedroid-core/src/config.rs',
  'crates/litedroid-core/src/hardware_probe.rs',
  'crates/litedroid-core/src/package_registry.rs',
  'crates/litedroid-core/src/sdk_manager.rs',
  'crates/litedroid-core/src/instance.rs',
  'crates/litedroid-core/src/adb.rs',
  'crates/litedroid-core/src/emulator_engine.rs',
  'crates/litedroid-core/src/rom_patcher.rs',
  'crates/litedroid-manager/Cargo.toml',
  'crates/litedroid-manager/build.rs',
  'crates/litedroid-manager/src/main.rs',
  'crates/litedroid-player/Cargo.toml',
  'crates/litedroid-player/build.rs',
  'crates/litedroid-player/src/main.rs',
  'ui/theme.slint',
  'ui/wizard.slint',
  'ui/manager.slint',
  'ui/keymapper.slint',
  'ui/player.slint',
  'installer/litedroid.iss',
  'installer/litedroid.nsi',
  'scripts/bootstrap-build.ps1',
  '.github/workflows/build.yml',
];

async function startServer() {
  const app = express();
  app.use(express.json());

  app.get('/api/repo/tree', (_req, res) => {
    const files = REPO_ALLOWLIST.filter((rel) =>
      fs.existsSync(path.join(ROOT_DIR, rel)),
    ).map((rel) => {
      const stat = fs.statSync(path.join(ROOT_DIR, rel));
      return { path: rel, bytes: stat.size };
    });
    res.json({ files });
  });

  app.get('/api/repo/file', (req, res) => {
    const rel = typeof req.query.path === 'string' ? req.query.path : '';
    if (!REPO_ALLOWLIST.includes(rel)) {
      res.status(404).json({ error: 'File not found in workspace tree' });
      return;
    }
    const full = path.join(ROOT_DIR, rel);
    const content = fs.readFileSync(full, 'utf8');
    res.json({ path: rel, content });
  });

  app.get('/api/packages', (_req, res) => {
    const pkgPath = path.join(ROOT_DIR, 'config', 'packages.json');
    if (!fs.existsSync(pkgPath)) {
      res.status(404).json({ error: 'config/packages.json missing' });
      return;
    }
    const raw = fs.readFileSync(pkgPath, 'utf8');
    res.json(JSON.parse(raw));
  });

  app.get('/api/packages/resolve-github', async (req, res) => {
    const repo = typeof req.query.repo === 'string' ? req.query.repo.trim() : '';
    const arch = typeof req.query.arch === 'string' ? req.query.arch.toLowerCase() : 'x86_64';
    if (!/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/.test(repo)) {
      res.status(400).json({ error: 'Invalid owner/repo format' });
      return;
    }

    try {
      const apiResp = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
        headers: { 'User-Agent': 'LiteDroid-PackageResolver/0.1' },
      });
      if (!apiResp.ok) {
        res.json({
          repo,
          resolved: false,
          status: apiResp.status,
          note: `GitHub API returned HTTP ${apiResp.status}. Local .zip/.apk installer remains available.`,
        });
        return;
      }
      const data = (await apiResp.json()) as {
        tag_name?: string;
        html_url?: string;
        assets?: Array<{ name: string; browser_download_url: string; size: number }>;
      };
      const assets = data.assets ?? [];
      const matched =
        assets.find((a) => {
          const n = a.name.toLowerCase();
          return (
            (n.endsWith('.zip') || n.endsWith('.apk')) &&
            (arch === 'universal' || n.includes(arch) || n.includes('x64'))
          );
        }) ?? assets.find((a) => a.name.endsWith('.zip') || a.name.endsWith('.apk'));

      res.json({
        repo,
        resolved: Boolean(matched),
        tag: data.tag_name ?? 'latest',
        releaseUrl: data.html_url,
        asset: matched ?? null,
      });
    } catch (err) {
      res.json({
        repo,
        resolved: false,
        note: err instanceof Error ? err.message : 'Network error',
      });
    }
  });

  if (process.env.NODE_ENV === 'production') {
    const distDir = path.join(ROOT_DIR, 'dist');
    app.use(express.static(distDir));
    app.get('*', (_req, res) => {
      res.sendFile(path.join(distDir, 'index.html'));
    });
  } else {
    const { createServer: createViteServer } = await import('vite');
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  }

  app.listen(3000, '0.0.0.0', () => {
    console.log('LiteDroid workbench listening on http://localhost:3000');
  });
}

startServer();
