import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  HARDWARE_PROFILES,
  evaluateHardware,
  simulateMultiLayerBoot,
} from './hardwareRules';
import {
  buildArmBuildPropEntries,
  createInstanceRecord,
  createLinkedCloneRecord,
  selectGithubReleaseAsset,
  validateCustomMirrorUrl,
  validateLocalPackageFileName,
} from './instanceRules';

test('Ivy Bridge i5-3475S enables non-AVX2 compatibility and AEHD fallback', () => {
  const ivy = HARDWARE_PROFILES.find((p) => p.id === 'intel_ivy_bridge')!;
  const evalRes = evaluateHardware(ivy);
  assert.equal(evalRes.legacyIvyBridgeMode, true);
  assert.deepEqual(evalRes.qemuExtraFlags, ['-qemu', '-cpu', 'IvyBridge,-avx2']);
  assert.equal(evalRes.recommendedHypervisor, 'aehd');
  assert.equal(evalRes.recommendedProfile, 'balanced');
});

test('Multi-layer boot fallback recovers from first-boot GPU crash into swangle_indirect', () => {
  const ivy = HARDWARE_PROFILES.find((p) => p.id === 'intel_ivy_bridge')!;
  const evalRes = evaluateHardware(ivy);
  const boot = simulateMultiLayerBoot(evalRes, true);
  assert.equal(boot.booted, true);
  assert.equal(boot.fallbackTriggered, true);
  assert.equal(boot.finalGpu, 'swangle_indirect');
  assert.equal(boot.attempts.length, 2);
});

test('Linked Clone allocates sequential ADB port and saves disk via QCOW2 delta', () => {
  const base = createInstanceRecord([], {
    name: 'Pixel 8 Main',
    androidVersion: 'android12',
    cpuCores: 4,
    ramMb: 4096,
    resolution: '1600x900',
  });
  const clone = createLinkedCloneRecord([base], base);
  assert.equal(clone.isLinkedClone, true);
  assert.equal(clone.parentId, base.id);
  assert.equal(clone.adbPort, base.adbPort + 2);
  assert.ok(clone.diskUsageMb < 50);
});

test('Multi-source asset matcher picks x86_64 MindTheGapps and universal KernelSU-Next APK', () => {
  const gapps = selectGithubReleaseAsset(
    [
      { name: 'MindTheGapps-12.1.0-arm64.zip', browser_download_url: 'https://example/arm64.zip', size: 100 },
      { name: 'MindTheGapps-12.1.0-x86_64.zip', browser_download_url: 'https://example/x86_64.zip', size: 120 },
    ],
    'x86_64',
    'MindTheGapps-12.1.0-x86_64',
  );
  assert.equal(gapps?.name, 'MindTheGapps-12.1.0-x86_64.zip');

  const ksu = selectGithubReleaseAsset(
    [{ name: 'KernelSU_Next_v1.0.5_12400-release.apk', browser_download_url: 'https://example/ksu.apk', size: 320 }],
    'universal',
    'KernelSU_Next',
  );
  assert.equal(ksu?.name, 'KernelSU_Next_v1.0.5_12400-release.apk');

  assert.deepEqual(validateLocalPackageFileName('pixel-launcher.apk'), { valid: true, kind: 'apk' });
  assert.deepEqual(validateLocalPackageFileName('notes.txt'), { valid: false, kind: null });
});

test('Permanent ARM translation writes build.prop entries and validates custom mirror URLs', () => {
  const a9 = buildArmBuildPropEntries('android9');
  assert.deepEqual(a9.find(([k]) => k === 'ro.dalvik.vm.native.bridge'), [
    'ro.dalvik.vm.native.bridge',
    'libhoudini.so',
  ]);

  const a12 = buildArmBuildPropEntries('android12');
  assert.deepEqual(a12.find(([k]) => k === 'ro.dalvik.vm.native.bridge'), [
    'ro.dalvik.vm.native.bridge',
    'libndk_translation.so',
  ]);

  assert.equal(validateCustomMirrorUrl('https://mirror.example.org/libhoudini-x86_64.zip').valid, true);
  assert.equal(validateCustomMirrorUrl('ftp://invalid.example.org/file.zip').valid, false);
});

test('config/packages.json splits Google XML sources and replaces Magisk with KernelSU/SUSFS', () => {
  const manifestPath = path.resolve(process.cwd(), 'config', 'packages.json');
  const raw = JSON.parse(fs.readFileSync(manifestPath, 'utf8')) as {
    schema_version: number;
    sdk_sources: {
      tools_repository_xml_url: string;
      sysimg_repository_xml_url: string;
    };
    packages: Array<{ id: string; repo: string | null }>;
  };

  assert.equal(raw.schema_version, 2);
  assert.equal(
    raw.sdk_sources.tools_repository_xml_url,
    'https://dl.google.com/android/repository/repository2-3.xml',
  );
  assert.equal(
    raw.sdk_sources.sysimg_repository_xml_url,
    'https://dl.google.com/android/repository/sys-img/android/sys-img2-3.xml',
  );
  assert.ok(!JSON.stringify(raw).toLowerCase().includes('magisk'));
  assert.ok(raw.packages.some((p) => p.repo === 'KernelSU-Next/KernelSU-Next'));
  assert.ok(raw.packages.some((p) => p.repo === 'MindTheGapps/12.1.0-x86_64'));
});
