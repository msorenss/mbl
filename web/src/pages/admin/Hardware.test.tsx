import { render } from "solid-js/web";
import { describe, expect, it, vi } from "vitest";
import client from "../../api/client";
import { ToastProvider } from "../../context/ToastContext";
import { absentHardware, deviceSummary, Hardware, hardwareSections } from "./Hardware";

// The NPU models section has its own test.
vi.mock("../../components/HailoModels", () => ({ default: () => null }));
vi.mock("../../components/ServerVoices", () => ({ default: () => null }));

describe("Admin Hardware Acceleration UI (M4.15)", () => {
  it.each([
    [
      "Driver does not support the required nvenc API version. Required: 13.1 Found: 13.0. The minimum required Nvidia driver for nvenc is 610.00 or newer",
      "hash123",
      "current-driver",
      true,
    ],
    [
      "Driver does not support the required nvenc API version.",
      "old-build",
      "current-driver",
      false,
    ],
    ["Driver does not support the required nvenc API version.", "hash123", "old-driver", false],
    ["Error opening encoder: no capable device found", "hash123", "current-driver", false],
  ])(
    "shows the NVENC driver alert only for a current version mismatch",
    async (error, hash, driver, show) => {
      const get = vi.spyOn(client, "GET").mockImplementation(
        async (path) =>
          ({
            data:
              path === "/api/v1/hw/report"
                ? {
                    fingerprint: {
                      profile: "x86Nvidia",
                      driverFingerprint: "current-driver",
                      nvidiaGpus: [{ driverVersion: "595.12" }],
                      drmDevices: [],
                      v4l2Devices: [],
                      hailoDevices: [],
                    },
                    ffmpeg: { binaryHash: "hash123" },
                    capabilities: [
                      {
                        backend: "nvenc",
                        operation: "encode",
                        codec: "h264",
                        ok: false,
                        ffmpegHash: hash,
                        driverFingerprint: driver,
                        error,
                      },
                    ],
                    capacity: {
                      preferredBackend: "software",
                      encodeCodecs: ["h264"],
                      fallbackBackends: [],
                    },
                    recentFailures: [],
                    hailo: { activeCoTenants: [], supportedPipelines: [] },
                  }
                : undefined,
            response: new Response(),
          }) as never,
      );
      const container = document.createElement("div");
      const dispose = render(
        () => (
          <ToastProvider>
            <Hardware />
          </ToastProvider>
        ),
        container,
      );
      try {
        await vi.waitFor(() => expect(container.querySelector("table")).toBeTruthy());
        // Other sections (the AI engines, with no answer mocked) may show their own alerts.
        const alert = [...container.querySelectorAll('[role="alert"]')].find((a) =>
          a.textContent?.includes("NVENC"),
        );
        if (show) {
          expect(alert?.textContent).toContain("NVIDIA driver is too old for NVENC");
          expect(alert?.textContent).toContain("Installed driver 595.12");
          expect(alert?.textContent).toContain("Minimum driver required by FFmpeg 610.00");
          expect(alert?.textContent).toContain("using software encoding");
        } else {
          expect(alert).toBeUndefined();
        }
        // The whole error is folded away on a row of its own.
        expect(container.querySelector("details:not([open])")?.textContent).toContain(error);
      } finally {
        dispose();
        get.mockRestore();
      }
    },
  );

  it("renders detected hardware, Hailo NPU status, self-test results, capacity, and recent failures", async () => {
    vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
      if (path === "/api/v1/hw/report") {
        return {
          data: {
            fingerprint: {
              os: "linux",
              arch: "aarch64",
              profile: "pi5",
              npuProfile: "hailo10h",
              boardModel: "Raspberry Pi 5 Model B Rev 1.0",
              cpuModel: "Cortex-A76",
              cpuCores: 4,
              totalMemoryBytes: 8589934592,
              drmDevices: [
                {
                  node: "/dev/dri/renderD128",
                  driver: "v3d",
                  vendorId: null,
                  deviceId: null,
                },
              ],
              v4l2Devices: [
                {
                  node: "/dev/video19",
                  driver: "rpivid",
                  card: "rpivid-hevc-dec",
                  isM2m: true,
                  isDecoder: true,
                  isEncoder: false,
                },
              ],
              nvidiaGpus: [],
              dxgiAdapters: [],
              hailoDevices: [
                {
                  node: "/dev/h1x-0",
                  boardName: "Hailo-10H",
                  deviceArchitecture: "HAILO10H",
                  profile: "hailo10h",
                  driverVersion: "5.1.1",
                },
              ],
              driverFingerprint: "fp-pi5-hailo10h",
            },
            ffmpeg: {
              binaryPath: "ffmpeg",
              binaryHash: "hash123",
              versionLine: "ffmpeg version 7.1.1-mbl-linux-arm64-rpi",
              hwaccels: ["drm", "vaapi"],
              decoders: ["hevc", "h264"],
              encoders: ["libx264"],
              filters: ["scale"],
            },
            capabilities: [
              {
                backend: "piDrmDecode",
                codec: "hevc",
                operation: "decode",
                ok: true,
                fps: 118.4,
                error: null,
                ffmpegHash: "hash123",
                driverFingerprint: "fp-pi5-hailo10h",
                testedAt: 1700000000000,
              },
              {
                backend: "software",
                codec: "h264",
                operation: "encode",
                ok: true,
                fps: 42.5,
                error: null,
                ffmpegHash: "hash123",
                driverFingerprint: "fp-pi5-hailo10h",
                testedAt: 1700000000000,
              },
            ],
            capacity: {
              profile: "pi5",
              preferredBackend: "piDrmDecode",
              fallbackBackends: ["piDrmDecode", "software"],
              encodeCodecs: ["h264"],
              canTonemap: false,
              supportsAbrLadder: false,
              maxVideoSessions: 1,
              activeVideoSessions: 0,
              availableVideoSessions: 1,
              canTranscodeVideo: true,
            },
            recentFailures: [
              {
                backend: "v4l2m2m",
                codec: "h264",
                reason: "Pi 5 lacks hardware H.264 encoder",
                failedAt: 1700000000000,
                expiresAt: 1700000600000,
              },
            ],
            hailo: {
              npuProfile: "hailo10h",
              sharingMode: "auto",
              vdeviceGroupId: "SHARED",
              dutyCyclePercent: 25,
              deviceBusyOrLocked: false,
              activeCoTenants: ["frigate"],
              externalInferenceUrl: "http://127.0.0.1:8000",
              supportedPipelines: ["whisperAsr", "localLlmGenAi"],
            },
          },
          error: undefined,
          response: new Response(),
        } as never;
      }
      if (path === "/api/v1/system/health") {
        return {
          data: {
            status: "warning",
            platformProfile: "pi5Hailo",
            defaults: {
              probeConcurrency: 2,
              segmentSecs: 4,
              aheadSegments: 4,
              maxTranscodeSessions: 1,
              imageCacheMb: 128,
              metadataCacheMb: 64,
            },
            totalMemoryBytes: 8589934592,
            activePlaybackSessions: 0,
            thermal: {
              temperatureC: 76.5,
              rawThrottled: 327684,
              underVoltage: false,
              frequencyCapped: false,
              currentlyThrottled: true,
              underVoltageOccurred: true,
              throttlingOccurred: true,
              idleJobsPaused: true,
              warnings: ["Under-voltage occurred since boot"],
            },
          },
          error: undefined,
          response: new Response(),
        } as never;
      }
      return { data: undefined, error: undefined, response: new Response() } as never;
    });

    const container = document.createElement("div");
    document.body.appendChild(container);

    render(
      () => (
        <ToastProvider>
          <Hardware />
        </ToastProvider>
      ),
      container,
    );

    // Wait for async onMount loadReport
    await new Promise((r) => setTimeout(r, 50));

    expect(container.textContent).toContain("Hardware acceleration & NPU");
    expect(container.textContent).toContain("pi5");
    expect(container.textContent).toContain("hailo10h");
    expect(container.textContent).toContain("Raspberry Pi 5 Model B Rev 1.0");
    expect(container.textContent).toContain("piDrmDecode");
    expect(container.textContent).toContain("118.4 fps");
    expect(container.textContent).toContain("frigate");
    expect(container.textContent).toContain("Pi 5 lacks hardware H.264 encoder");
    expect(container.textContent).toContain("76.5 °C");
    expect(container.textContent).toContain("Power / thermal alert");
    expect(container.textContent).toContain("Under-voltage detected");
    expect(container.querySelector('[data-testid="pick-vision-hef"]')).toBeTruthy();
    expect(container.querySelector('[data-testid="pick-vlm-hef"]')).toBeTruthy();
    expect(container.querySelector('[data-testid="pick-llm-hef"]')).toBeTruthy();
    expect(container.querySelector('[data-testid="pick-whisper-hef"]')).toBeTruthy();
  });

  it("hides the Hailo sections on a server without a Hailo device until asked", async () => {
    const report = {
      fingerprint: {
        profile: "x86Nvidia",
        npuProfile: "none",
        nvidiaGpus: [{ driverVersion: "610.10" }],
        drmDevices: [],
        v4l2Devices: [],
        hailoDevices: [],
      },
      ffmpeg: { binaryHash: "h" },
      capabilities: [],
      capacity: { preferredBackend: "nvenc", encodeCodecs: ["h264"], fallbackBackends: [] },
      recentFailures: [],
      hailo: { activeCoTenants: [], supportedPipelines: [] },
    };
    const get = vi.spyOn(client, "GET").mockImplementation(
      async (path) =>
        ({
          data: path === "/api/v1/hw/report" ? report : undefined,
          response: new Response(),
        }) as never,
    );
    const container = document.createElement("div");
    // Solid delegates clicks from the document.
    document.body.append(container);
    const dispose = render(
      () => (
        <ToastProvider>
          <Hardware />
        </ToastProvider>
      ),
      container,
    );
    try {
      await vi.waitFor(() => expect(container.querySelector("table")).toBeTruthy());
      expect(container.querySelector('[data-testid="hw-hailo-card"]')).toBeNull();
      const note = container.querySelector('[data-testid="hw-hidden-sections"]');
      expect(note?.textContent).toContain("no Hailo device");
      expect(container.textContent).toContain("1 NVIDIA");
      expect(container.textContent).not.toContain("0 DRM");
      note?.querySelector("button")?.click();
      await vi.waitFor(() =>
        expect(container.querySelector('[data-testid="hw-hailo-card"]')).toBeTruthy(),
      );
    } finally {
      dispose();
      container.remove();
      get.mockRestore();
    }
  });

  it("decides sections from the devices, not the operating system", () => {
    const base = {
      fingerprint: {
        npuProfile: "none",
        drmDevices: [],
        v4l2Devices: [],
        nvidiaGpus: [],
        hailoDevices: [],
      },
    };
    const withHailo = {
      fingerprint: { ...base.fingerprint, profile: "x86Intel", hailoDevices: [{}] },
    };
    expect(hardwareSections(base as never).hailo).toBe(false);
    expect(hardwareSections(withHailo as never).hailo).toBe(true);
    expect(
      hardwareSections({ fingerprint: { ...base.fingerprint, npuProfile: "hailo8" } } as never)
        .hailo,
    ).toBe(true);
    expect(deviceSummary(base as never)).toBe("None");
    expect(deviceSummary(withHailo as never)).toBe("1 Hailo");
  });
});

it("names hardware that is not in the computer once, not as failures", () => {
  const cap = (backend: string, absent: boolean) => ({ backend, absent, ok: false });
  const report = {
    capabilities: [cap("nvenc", false), cap("qsv", true), cap("qsv", true)],
  } as unknown as Parameters<typeof absentHardware>[0];
  expect(absentHardware(report)).toBe("Intel Quick Sync");
  expect(absentHardware({ ...report, capabilities: [] })).toBe("");
});
