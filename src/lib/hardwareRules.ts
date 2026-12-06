export type CpuVendor = 'intel' | 'amd';
export type GpuVendor = 'nvidia' | 'amd_radeon' | 'intel_integrated' | 'basic';
export type HypervisorType = 'whpx' | 'aehd' | 'software_fallback';
export type GpuBackend = 'angle_indirect' | 'host' | 'swangle_indirect' | 'swiftshader_indirect';
export type HardwareProfile = 'light' | 'balanced' | 'performance';

export interface SimulatedHardwareInput {
  id: string;
  label: string;
  cpuBrand: string;
  cpuVendor: CpuVendor;
  physicalCores: number;
  logicalThreads: number;
  totalRamMb: number;
  supportsAvx2: boolean;
  whpxAvailable: boolean;
  aehdAvailable: boolean;
  gpuName: string;
  gpuVendor: GpuVendor;
  simulateDriverCrashOnFirstBoot?: boolean;
}

export interface HardwareEvaluation {
  legacyIvyBridgeMode: boolean;
  recommendedHypervisor: HypervisorType;
  recommendedGpuBackend: GpuBackend;
  recommendedProfile: HardwareProfile;
  qemuExtraFlags: string[];
  notes: string[];
}

export interface FallbackBootResult {
  booted: boolean;
  attempts: Array<{
    layer: number;
    hypervisor: HypervisorType;
    gpu: GpuBackend;
    safeFlags: boolean;
    outcome: 'ok' | 'driver_error';
  }>;
  finalHypervisor: HypervisorType;
  finalGpu: GpuBackend;
  fallbackTriggered: boolean;
  optimizationHint: string | null;
}

export const HARDWARE_PROFILES: SimulatedHardwareInput[] = [
  {
    id: 'intel_ivy_bridge',
    label: 'Intel Core i5-3475S (Ivy Bridge · Non-AVX2)',
    cpuBrand: 'Intel(R) Core(TM) i5-3475S CPU @ 2.90GHz',
    cpuVendor: 'intel',
    physicalCores: 4,
    logicalThreads: 4,
    totalRamMb: 8192,
    supportsAvx2: false,
    whpxAvailable: false,
    aehdAvailable: true,
    gpuName: 'Intel(R) HD Graphics 2500',
    gpuVendor: 'intel_integrated',
    simulateDriverCrashOnFirstBoot: true,
  },
  {
    id: 'amd_ryzen_whpx',
    label: 'AMD Ryzen 7 5800X + Radeon RX 6700 XT',
    cpuBrand: 'AMD Ryzen 7 5800X 8-Core Processor',
    cpuVendor: 'amd',
    physicalCores: 8,
    logicalThreads: 16,
    totalRamMb: 32768,
    supportsAvx2: true,
    whpxAvailable: true,
    aehdAvailable: true,
    gpuName: 'AMD Radeon RX 6700 XT',
    gpuVendor: 'amd_radeon',
    simulateDriverCrashOnFirstBoot: false,
  },
  {
    id: 'intel_modern_nvidia',
    label: 'Intel Core i5-12400F + NVIDIA RTX 3060',
    cpuBrand: '12th Gen Intel(R) Core(TM) i5-12400F',
    cpuVendor: 'intel',
    physicalCores: 6,
    logicalThreads: 12,
    totalRamMb: 16384,
    supportsAvx2: true,
    whpxAvailable: true,
    aehdAvailable: false,
    gpuName: 'NVIDIA GeForce RTX 3060',
    gpuVendor: 'nvidia',
    simulateDriverCrashOnFirstBoot: false,
  },
];

export function evaluateHardware(input: SimulatedHardwareInput): HardwareEvaluation {
  const legacyIvyBridgeMode = input.cpuVendor === 'intel' && !input.supportsAvx2;
  const notes: string[] = [];

  if (legacyIvyBridgeMode) {
    notes.push('Phát hiện CPU Intel không AVX2 (Ivy Bridge): tắt Vulkan (-feature -Vulkan) và dùng chế độ tương thích IvyBridge khi chạy phần mềm.');
  }

  let recommendedHypervisor: HypervisorType = 'software_fallback';
  if (input.whpxAvailable) {
    recommendedHypervisor = 'whpx';
  } else if (input.aehdAvailable) {
    recommendedHypervisor = 'aehd';
    notes.push('WHPX chưa bật: tự động chuyển sang AEHD.');
  } else {
    notes.push('Không phát hiện WHPX/AEHD: dùng Software Fallback để đảm bảo boot được.');
  }

  let recommendedGpuBackend: GpuBackend = 'swiftshader_indirect';
  if (input.gpuVendor === 'nvidia' || input.gpuVendor === 'amd_radeon' || input.gpuVendor === 'intel_integrated') {
    recommendedGpuBackend = 'angle_indirect';
  } else {
    notes.push('Adapter cơ bản: dùng swiftshader_indirect.');
  }

  let recommendedProfile: HardwareProfile = 'light';
  if (input.totalRamMb >= 16000 && input.physicalCores >= 6) {
    recommendedProfile = 'performance';
  } else if (input.totalRamMb >= 8000 && input.physicalCores >= 4) {
    recommendedProfile = 'balanced';
  }

  const qemuExtraFlags = legacyIvyBridgeMode ? ['-feature', '-Vulkan'] : [];

  return {
    legacyIvyBridgeMode,
    recommendedHypervisor,
    recommendedGpuBackend,
    recommendedProfile,
    qemuExtraFlags,
    notes,
  };
}

export function profileSpecs(profile: HardwareProfile): { cores: number; ramMb: number; resolution: string } {
  switch (profile) {
    case 'light':
      return { cores: 2, ramMb: 2048, resolution: '1280x720' };
    case 'balanced':
      return { cores: 4, ramMb: 4096, resolution: '1600x900' };
    case 'performance':
      return { cores: 6, ramMb: 6144, resolution: '1920x1080' };
  }
}

export function simulateMultiLayerBoot(
  evalResult: HardwareEvaluation,
  simulateDriverCrashOnFirstBoot: boolean,
): FallbackBootResult {
  const attempts: FallbackBootResult['attempts'] = [];

  if (!simulateDriverCrashOnFirstBoot) {
    attempts.push({
      layer: 1,
      hypervisor: evalResult.recommendedHypervisor,
      gpu: evalResult.recommendedGpuBackend,
      safeFlags: false,
      outcome: 'ok',
    });
    return {
      booted: true,
      attempts,
      finalHypervisor: evalResult.recommendedHypervisor,
      finalGpu: evalResult.recommendedGpuBackend,
      fallbackTriggered: false,
      optimizationHint: null,
    };
  }

  // Layer 1 fails with driver crash -> Layer 2 downgrades GPU to swiftshader_indirect
  attempts.push({
    layer: 1,
    hypervisor: evalResult.recommendedHypervisor,
    gpu: evalResult.recommendedGpuBackend,
    safeFlags: false,
    outcome: 'driver_error',
  });

  if (evalResult.recommendedGpuBackend !== 'swiftshader_indirect') {
    attempts.push({
      layer: 2,
      hypervisor: evalResult.recommendedHypervisor,
      gpu: 'swiftshader_indirect',
      safeFlags: false,
      outcome: 'ok',
    });
    return {
      booted: true,
      attempts,
      finalHypervisor: evalResult.recommendedHypervisor,
      finalGpu: 'swiftshader_indirect',
      fallbackTriggered: true,
      optimizationHint:
        'GPU tăng tốc ban đầu gặp lỗi driver; LiteDroid đã tự hạ cấp an toàn sang swiftshader_indirect để vào màn hình Android. Bạn có thể cập nhật driver GPU hoặc bật lại WHPX sau.',
    };
  }

  attempts.push({
    layer: 3,
    hypervisor: 'software_fallback',
    gpu: 'swiftshader_indirect',
    safeFlags: true,
    outcome: 'ok',
  });

  return {
    booted: true,
    attempts,
    finalHypervisor: 'software_fallback',
    finalGpu: 'swiftshader_indirect',
    fallbackTriggered: true,
    optimizationHint: 'Đã kích hoạt chế độ tương thích toàn phần (-accel off -gpu swiftshader_indirect).',
  };
}
