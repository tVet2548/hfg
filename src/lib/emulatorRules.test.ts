import test from 'node:test';
import assert from 'node:assert/strict';
import {
  HARDWARE_PROFILES,
  evaluateHardware,
  simulateMultiLayerBoot,
} from './hardwareRules';
import {
  createInstanceRecord,
  createLinkedCloneRecord,
  selectGithubReleaseAsset,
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

test('GitHub Release asset matcher picks x86_64 zip/apk and validates local extensions', () => {
  const picked = selectGithubReleaseAsset(
    [
      { name: 'MindTheGapps-12.1.0-arm64.zip', browser_download_url: 'https://example/arm64.zip', size: 100 },
      { name: 'MindTheGapps-12.1.0-x86_64.zip', browser_download_url: 'https://example/x86_64.zip', size: 120 },
    ],
    'x86_64',
    'MindTheGapps-12',
  );
  assert.equal(picked?.name, 'MindTheGapps-12.1.0-x86_64.zip');
  assert.deepEqual(validateLocalPackageFileName('pixel-launcher.apk'), { valid: true, kind: 'apk' });
  assert.deepEqual(validateLocalPackageFileName('notes.txt'), { valid: false, kind: null });
});
