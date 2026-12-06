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

interface AssetCandidate {
  name: string;
  browser_download_url: string;
  size: number;
}

function pickMatchingAsset(
  assets: AssetCandidate[],
  arch: string,
  pattern: string,
): AssetCandidate | null {
  const aLower = arch.toLowerCase();
  const pLower = pattern.toLowerCase();
  return (
    assets.find((a) => {
      const n = a.name.toLowerCase();
      const extOk = n.endsWith('.zip') || n.endsWith('.apk');
      const archOk = !aLower || aLower === 'universal' || n.includes(aLower) || n.includes('x64');
      const patOk = !pLower || n.includes(pLower);
      return extOk && archOk && patOk;
    }) ??
    assets.find((a) => {
      const n = a.name.toLowerCase();
      return (
        (n.endsWith('.zip') || n.endsWith('.apk')) &&
        (!aLower || aLower === 'universal' || n.includes(aLower))
      );
    }) ??
    null
  );
}

async function resolveGithubRelease(repo: string, arch: string, pattern: string) {
  const headers = { 'User-Agent': 'LiteDroid-PackageResolver/0.2' };
  const latestResp = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers });

  if (latestResp.ok) {
    const data = (await latestResp.json()) as {
      tag_name?: string;
      html_url?: string;
      assets?: AssetCandidate[];
    };
    const matched = pickMatchingAsset(data.assets ?? [], arch, pattern);
    if (matched) {
      return {
        sourceKind: 'github_release',
        repo,
        resolved: true,
        tag: data.tag_name ?? 'latest',
        releaseUrl: data.html_url,
        asset: matched,
      };
    }
  }

  // Fallback to releases list (catches prereleases & tagged builds)
  const listResp = await fetch(`https://api.github.com/repos/${repo}/releases?per_page=5`, { headers });
  if (listResp.ok) {
    const releases = (await listResp.json()) as Array<{
      tag_name?: string;
      html_url?: string;
      assets?: AssetCandidate[];
    }>;
    for (const rel of releases) {
      const matched = pickMatchingAsset(rel.assets ?? [], arch, pattern);
      if (matched) {
        return {
          sourceKind: 'github_release',
          repo,
          resolved: true,
          tag: rel.tag_name ?? 'release',
          releaseUrl: rel.html_url,
          asset: matched,
        };
      }
    }
  }

  return {
    sourceKind: 'github_release',
    repo,
    resolved: false,
    status: latestResp.status,
    note: `GitHub API returned HTTP ${latestResp.status}. Paste a Custom Mirror URL or use Import Local (.zip / .apk).`,
  };
}

async function resolveGitlabRelease(repo: string, arch: string, pattern: string) {
  const encoded = encodeURIComponent(repo);
  const resp = await fetch(`https://gitlab.com/api/v4/projects/${encoded}/releases`, {
    headers: { 'User-Agent': 'LiteDroid-PackageResolver/0.2' },
  });
  if (!resp.ok) {
    return {
      sourceKind: 'gitlab_release',
      repo,
      resolved: false,
      status: resp.status,
      note: `GitLab API returned HTTP ${resp.status}. Use Custom Mirror URL or Import Local (.zip / .apk).`,
    };
  }
  const releases = (await resp.json()) as Array<{
    tag_name?: string;
    _links?: { self?: string };
    assets?: {
      links?: Array<{ name: string; direct_asset_url?: string; url: string }>;
      sources?: Array<{ format: string; url: string }>;
    };
  }>;

  for (const rel of releases) {
    const candidates: AssetCandidate[] = (rel.assets?.links ?? []).map((l) => ({
      name: l.name,
      browser_download_url: l.direct_asset_url ?? l.url,
      size: 0,
    }));
    for (const src of rel.assets?.sources ?? []) {
      if (src.format.toLowerCase() === 'zip') {
        candidates.push({
          name: `${repo.split('/').pop() ?? 'package'}-${rel.tag_name ?? 'src'}.zip`,
          browser_download_url: src.url,
          size: 0,
        });
      }
    }
    const matched = pickMatchingAsset(candidates, arch, pattern);
    if (matched) {
      return {
        sourceKind: 'gitlab_release',
        repo,
        resolved: true,
        tag: rel.tag_name ?? 'release',
        releaseUrl: rel._links?.self ?? `https://gitlab.com/${repo}/-/releases`,
        asset: matched,
      };
    }
  }

  return {
    sourceKind: 'gitlab_release',
    repo,
    resolved: false,
    note: `No matching archive found on GitLab ${repo}.`,
  };
}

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

  app.get('/api/packages/resolve', async (req, res) => {
    const sourceKind = typeof req.query.source_kind === 'string' ? req.query.source_kind : 'github_release';
    const repo = typeof req.query.repo === 'string' ? req.query.repo.trim() : '';
    const arch = typeof req.query.arch === 'string' ? req.query.arch.toLowerCase() : 'x86_64';
    const pattern = typeof req.query.pattern === 'string' ? req.query.pattern : '';
    const mirror = typeof req.query.mirror === 'string' ? req.query.mirror.trim() : '';

    if (mirror) {
      if (!/^https?:\/\/.+/i.test(mirror)) {
        res.status(400).json({ error: 'Mirror URL must start with http:// or https://' });
        return;
      }
      const fileName = mirror.split('?')[0].split('/').pop() || 'mirror-package.zip';
      res.json({
        sourceKind: 'custom_mirror',
        resolved: true,
        tag: 'mirror',
        asset: { name: fileName, browser_download_url: mirror, size: 0 },
      });
      return;
    }

    try {
      if (sourceKind === 'gitlab_release') {
        if (!/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/.test(repo)) {
          res.status(400).json({ error: 'Invalid GitLab project format' });
          return;
        }
        res.json(await resolveGitlabRelease(repo, arch, pattern));
        return;
      }

      if (sourceKind === 'github_release') {
        if (!/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/.test(repo)) {
          res.status(400).json({ error: 'Invalid GitHub owner/repo format' });
          return;
        }
        res.json(await resolveGithubRelease(repo, arch, pattern));
        return;
      }

      res.json({
        sourceKind,
        resolved: false,
        note: 'Requires direct URL, custom mirror URL, or local .zip/.apk import.',
      });
    } catch (err) {
      res.json({
        sourceKind,
        repo,
        resolved: false,
        note: err instanceof Error ? err.message : 'Network error',
      });
    }
  });

  app.get('/api/packages/resolve-github', async (req, res) => {
    const repo = typeof req.query.repo === 'string' ? req.query.repo.trim() : '';
    const arch = typeof req.query.arch === 'string' ? req.query.arch.toLowerCase() : 'x86_64';
    const pattern = typeof req.query.pattern === 'string' ? req.query.pattern : '';
    if (!/^[a-zA-Z0-9_.-]+\/[a-zA-Z0-9_.-]+$/.test(repo)) {
      res.status(400).json({ error: 'Invalid owner/repo format' });
      return;
    }
    try {
      res.json(await resolveGithubRelease(repo, arch, pattern));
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
