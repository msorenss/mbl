import { createSignal, For, onMount, Show } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";
import { HefModelPickerDialog, type HefModelSlot } from "../../components/HefModelPickerDialog";
import { Stack } from "../../components/ui";
import { EmptyState } from "../../components/ui/EmptyState";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";

type HwReport = components["schemas"]["HwReport"];
type SystemHealthReport = components["schemas"]["SystemHealthReport"];

/**
 * Which platform-specific parts of the page apply to this server. A Windows or x86 PC rarely
 * has a Hailo card, so its NPU sections are hidden there unless one is found (a Linux PC can
 * have one too, so this follows the devices, not the operating system).
 */
export function hardwareSections(report: HwReport) {
  return {
    hailo:
      report.fingerprint.hailoDevices.length > 0 ||
      (report.fingerprint.npuProfile ?? "none") !== "none",
  };
}

/** The kinds of device nodes found, e.g. "2 DRM, 1 NVIDIA"; kinds with none are left out. */
export function deviceSummary(report: HwReport): string {
  const f = report.fingerprint;
  const parts = [
    [f.drmDevices.length, "DRM"],
    [f.v4l2Devices.length, "V4L2"],
    [f.nvidiaGpus.length, "NVIDIA"],
    [f.hailoDevices.length, "Hailo"],
  ]
    .filter(([count]) => Number(count) > 0)
    .map(([count, kind]) => `${count} ${kind}`);
  return parts.length > 0 ? parts.join(", ") : "None";
}

const BACKEND_NAMES: Record<string, string> = {
  nvenc: "NVIDIA",
  qsv: "Intel Quick Sync",
  d3d11Amf: "AMD AMF",
  vaapi: "VA-API",
};

/** Hardware that FFmpeg knows but that is not in this computer, by name. */
export function absentHardware(report: HwReport): string {
  const absent = report.capabilities.filter((cap) => cap.absent).map((cap) => cap.backend);
  return [...new Set(absent)].map((backend) => BACKEND_NAMES[backend] ?? backend).join(", ");
}

function nvencDriverWarning(report: HwReport) {
  const failure = report.capabilities.find(
    (cap) =>
      cap.backend === "nvenc" &&
      cap.operation === "encode" &&
      !cap.ok &&
      cap.ffmpegHash === report.ffmpeg.binaryHash &&
      cap.driverFingerprint === report.fingerprint.driverFingerprint &&
      /driver does not support the required nvenc api version/i.test(cap.error ?? ""),
  );
  if (!failure?.error) return null;
  return {
    installed: report.fingerprint.nvidiaGpus.find((gpu) => gpu.driverVersion)?.driverVersion,
    minimum: failure.error.match(
      /minimum required nvidia driver for nvenc is (\d+(?:\.\d+)*)/i,
    )?.[1],
  };
}

const SLOT_METADATA: Record<HefModelSlot, { label: string; description: string }> = {
  vision: {
    label: "Vision / Detection HEF",
    description:
      "Fast image analysis via InferModel (e.g. yolov11s.hef, yolov8s.hef or Qwen3-VL-2B-vision.hef).",
  },
  vlm: {
    label: "GenAI VLM HEF (Hailo-10H)",
    description:
      "Vision-Language Model via hailort::genai::VLM (e.g. Qwen3-VL-2B-Instruct.hef or Qwen2-VL-2B-Instruct.hef).",
  },
  llm: {
    label: "GenAI LLM HEF (Hailo-10H)",
    description:
      "Large Language Model via hailort::genai::LLM (e.g. Qwen3-1.7B-Instruct.hef, Qwen2.5-1.5B-Instruct.hef or Gemma4-E2B-Instruct.hef).",
  },
  whisper: {
    label: "Whisper Speech2Text HEF (Hailo-10H)",
    description:
      "Speech-to-text and subtitle sync via hailort::genai::Speech2Text (e.g. Whisper-Base.hef or Whisper-Small.hef).",
  },
};

export function Hardware(props: { embedded?: boolean } = {}) {
  const { showToast } = useToast();
  const { t } = useI18n();
  const [report, setReport] = createSignal<HwReport | null>(null);
  const [showAll, setShowAll] = createSignal(false);
  const [sysHealth, setSysHealth] = createSignal<SystemHealthReport | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [testing, setTesting] = createSignal(false);
  const [pickerSlot, setPickerSlot] = createSignal<HefModelSlot | null>(null);

  const loadReport = async () => {
    setLoading(true);
    try {
      const [{ data }, healthRes] = await Promise.all([
        client.GET("/api/v1/hw/report"),
        client.GET("/api/v1/system/health").catch(() => ({ data: undefined })),
      ]);
      if (data) {
        setReport(data);
      }
      if (healthRes.data) {
        setSysHealth(healthRes.data);
      }
    } catch {
      showToast({
        title: "Error",
        message: "Failed to load hardware acceleration report",
        type: "error",
      });
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    loadReport();
  });

  const handleRunSelftest = async () => {
    setTesting(true);
    try {
      const { data, error } = await client.POST("/api/v1/hw/test");
      if (data && !error) {
        await loadReport();
        const present = data.capabilities.filter((c) => !c.absent);
        const okCount = present.filter((c) => c.ok).length;
        showToast({
          title: "Self-Test complete",
          message: `${okCount}/${present.length} capability checks passed (preferred: ${data.capacity.preferredBackend})`,
          type: "success",
        });
      } else {
        showToast({
          title: "Self-Test failed",
          message: "Could not complete hardware self-test",
          type: "error",
        });
      }
    } catch {
      showToast({
        title: "Self-Test failed",
        message: "Error running hardware self-test",
        type: "error",
      });
    } finally {
      setTesting(false);
    }
  };

  const formatBytes = (bytes?: number | null) => {
    if (bytes == null || bytes <= 0) return "—";
    const gb = bytes / (1024 * 1024 * 1024);
    if (gb >= 1) return `${gb.toFixed(1)} GB`;
    const mb = bytes / (1024 * 1024);
    return `${mb.toFixed(0)} MB`;
  };

  const currentSlotPath = (slot: HefModelSlot | null): string | null | undefined => {
    const h = report()?.hailo;
    if (!h || !slot) return undefined;
    switch (slot) {
      case "vision":
        return h.activeHefModel;
      case "vlm":
        return h.activeVlmHefModel;
      case "llm":
        return h.activeLlmHefModel;
      case "whisper":
        return h.activeWhisperHefModel;
    }
  };

  const handleSaveHefPath = async (slot: HefModelSlot, hefPath: string) => {
    const body =
      slot === "vision"
        ? { hailoVisionHefPath: hefPath }
        : slot === "vlm"
          ? { hailoVlmHefPath: hefPath }
          : slot === "llm"
            ? { hailoLlmHefPath: hefPath }
            : { hailoWhisperHefPath: hefPath };

    const { data, error } = await client.PATCH("/api/v1/system/settings", { body });
    if (error || !data) {
      throw new Error(
        (error as unknown as { message?: string })?.message ||
          "Could not save selected .hef model file.",
      );
    }
    await loadReport();
    showToast({
      title: hefPath ? "HEF model updated" : "Automatic HEF detection",
      message: hefPath
        ? `Selected ${hefPath.split("/").pop()} for ${SLOT_METADATA[slot].label}.`
        : `Reset ${SLOT_METADATA[slot].label} to automatic detection.`,
      type: "success",
    });
  };

  return (
    <div>
      {/* Header */}
      <div
        style={{
          display: "flex",
          "justify-content": "space-between",
          "align-items": "flex-start",
          "margin-bottom": "28px",
          gap: "16px",
        }}
      >
        <Show when={!props.embedded} fallback={<span />}>
          <div>
            <h1 style={{ margin: "0 0 6px" }}>Hardware acceleration & NPU</h1>
            <p style={{ margin: 0, color: "var(--text-secondary)", "font-size": "14px" }}>
              Inspect detected GPUs, V4L2/DRM decoders, Hailo NPU co-tenancy, and transcode
              benchmark results.
            </p>
          </div>
        </Show>

        <button
          type="button"
          data-testid="run-hw-selftest"
          onClick={handleRunSelftest}
          disabled={testing()}
          style={{
            padding: "9px 18px",
            background: "var(--accent)",
            color: "var(--accent-on)",
            border: "none",
            "border-radius": "var(--radius-md)",
            "font-weight": "600",
            "font-size": "14px",
            cursor: testing() ? "wait" : "pointer",
            opacity: testing() ? 0.7 : 1,
            display: "flex",
            "align-items": "center",
            gap: "8px",
          }}
        >
          <span>{testing() ? "Running self-test…" : "Run self-test"}</span>
        </button>
      </div>

      <Show
        when={!loading() && report()}
        fallback={<EmptyState loading title="Loading hardware report…" />}
      >
        {(rep) => (
          <Stack gap={6}>
            <Show when={nvencDriverWarning(rep())}>
              {(warning) => (
                <div
                  role="alert"
                  style={{
                    padding: "14px 18px",
                    background: "var(--bg-surface)",
                    "border-inline-start": "4px solid var(--danger)",
                    "border-radius": "var(--radius-md)",
                  }}
                >
                  <strong>{t("NVIDIA driver is too old for NVENC")}</strong>
                  <p>{t("Update the NVIDIA driver, then run the hardware self-test again.")}</p>
                  <Show when={warning().installed}>
                    <div>
                      {t("Installed driver")} {warning().installed}
                    </div>
                  </Show>
                  <Show when={warning().minimum}>
                    <div>
                      {t("Minimum driver required by FFmpeg")} {warning().minimum}
                    </div>
                  </Show>
                  <Show when={rep().capacity.preferredBackend === "software"}>
                    <p>{t("MBL is currently using software encoding.")}</p>
                  </Show>
                </div>
              )}
            </Show>
            {/* Thermal & Under-Voltage Warning Banner (M5.1) */}
            <Show
              when={
                sysHealth()?.thermal.underVoltage ||
                sysHealth()?.thermal.underVoltageOccurred ||
                sysHealth()?.thermal.currentlyThrottled ||
                sysHealth()?.thermal.idleJobsPaused
              }
            >
              <div
                data-testid="hw-thermal-warning"
                style={{
                  padding: "14px 18px",
                  background: "rgba(239, 68, 68, 0.14)",
                  border: "1px solid var(--danger)",
                  "border-radius": "var(--radius-md)",
                  color: "var(--danger-text)",
                  "font-size": "13px",
                  "font-weight": "600",
                }}
              >
                Power / thermal alert:{" "}
                {sysHealth()?.thermal.underVoltage || sysHealth()?.thermal.underVoltageOccurred
                  ? "Under-voltage detected on SoC rail (check 5V/5A USB-C PD power supply). "
                  : ""}
                {sysHealth()?.thermal.idleJobsPaused
                  ? "Background Idle jobs are automatically paused due to high SoC temperature (>75 °C) or active thermal throttling."
                  : ""}
              </div>
            </Show>

            {/* Top summary grid */}
            <div
              style={{
                display: "grid",
                "grid-template-columns": "repeat(auto-fit, minmax(300px, 1fr))",
                gap: "16px",
              }}
            >
              {/* Platform & System Fingerprint Card */}
              <div
                data-testid="hw-fingerprint-card"
                style={{
                  padding: "20px",
                  background: "var(--bg-surface)",
                  border: "1px solid var(--border)",
                  "border-radius": "var(--radius-md)",
                }}
              >
                <div
                  style={{
                    display: "flex",
                    "justify-content": "space-between",
                    "align-items": "center",
                    "margin-bottom": "14px",
                  }}
                >
                  <h2 style={{ margin: 0, "font-size": "16px", "font-weight": "700" }}>
                    Platform fingerprint
                  </h2>
                  <span
                    data-testid="hw-profile-badge"
                    style={{
                      padding: "3px 10px",
                      "border-radius": "12px",
                      background: "var(--accent-light)",
                      color: "var(--accent-text)",
                      "font-size": "12px",
                      "font-weight": "700",
                      "text-transform": "uppercase",
                    }}
                  >
                    {rep().fingerprint.profile}
                  </span>
                </div>

                <div
                  style={{
                    display: "flex",
                    "flex-direction": "column",
                    gap: "8px",
                    "font-size": "13px",
                  }}
                >
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>CPU:</span>
                    <span style={{ "font-weight": "600" }}>
                      {rep().fingerprint.cpuModel} ({rep().fingerprint.cpuCores} cores)
                    </span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>Memory:</span>
                    <span style={{ "font-weight": "600" }}>
                      {formatBytes(rep().fingerprint.totalMemoryBytes)}
                    </span>
                  </div>
                  <Show when={rep().fingerprint.boardModel}>
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>Board:</span>
                      <span style={{ "font-weight": "600" }}>{rep().fingerprint.boardModel}</span>
                    </div>
                  </Show>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>NPU Profile:</span>
                    <span
                      data-testid="hw-npu-badge"
                      style={{
                        padding: "1px 8px",
                        "border-radius": "10px",
                        background:
                          rep().fingerprint.npuProfile !== "none"
                            ? "var(--success-light, rgba(16, 185, 129, 0.15))"
                            : "var(--bg-overlay)",
                        color:
                          rep().fingerprint.npuProfile !== "none"
                            ? "var(--success-text)"
                            : "var(--text-secondary)",
                        "font-weight": "600",
                        "font-size": "12px",
                      }}
                    >
                      {rep().fingerprint.npuProfile}
                    </span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>Device Nodes:</span>
                    <span>{deviceSummary(rep())}</span>
                  </div>
                  <Show when={sysHealth()?.thermal.temperatureC != null}>
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>SoC Temp:</span>
                      <span
                        data-testid="hw-soc-temp"
                        style={{
                          "font-weight": "600",
                          color:
                            (sysHealth()?.thermal.temperatureC ?? 0) >= 75
                              ? "var(--danger-text)"
                              : "var(--text-primary)",
                        }}
                      >
                        {sysHealth()?.thermal.temperatureC?.toFixed(1)} °C
                      </span>
                    </div>
                  </Show>
                </div>
              </div>

              {/* Transcode Capacity Card */}
              <div
                data-testid="hw-capacity-card"
                style={{
                  padding: "20px",
                  background: "var(--bg-surface)",
                  border: "1px solid var(--border)",
                  "border-radius": "var(--radius-md)",
                }}
              >
                <div
                  style={{
                    display: "flex",
                    "justify-content": "space-between",
                    "align-items": "center",
                    "margin-bottom": "14px",
                  }}
                >
                  <h2 style={{ margin: 0, "font-size": "16px", "font-weight": "700" }}>
                    Transcode capacity
                  </h2>
                  <span
                    data-testid="hw-preferred-backend"
                    style={{
                      padding: "3px 10px",
                      "border-radius": "12px",
                      background: "var(--bg-overlay)",
                      color: "var(--text-primary)",
                      "font-size": "12px",
                      "font-weight": "700",
                    }}
                  >
                    {rep().capacity.preferredBackend}
                  </span>
                </div>

                <div
                  style={{
                    display: "flex",
                    "flex-direction": "column",
                    gap: "8px",
                    "font-size": "13px",
                  }}
                >
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>Video Sessions:</span>
                    <span data-testid="hw-session-slots" style={{ "font-weight": "600" }}>
                      {rep().capacity.activeVideoSessions} / {rep().capacity.maxVideoSessions}{" "}
                      active
                    </span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>Fallback Chain:</span>
                    <span style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}>
                      {rep().capacity.fallbackBackends.join(" → ") || "software"}
                    </span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>Encode Codecs:</span>
                    <span>{rep().capacity.encodeCodecs.join(", ") || "h264"}</span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>HDR Tone Mapping:</span>
                    <span
                      style={{
                        color: rep().capacity.canTonemap
                          ? "var(--success-text)"
                          : "var(--text-muted)",
                        "font-weight": "600",
                      }}
                    >
                      {rep().capacity.canTonemap ? "Supported" : "Disabled on Profile"}
                    </span>
                  </div>
                  <div style={{ display: "flex", "justify-content": "space-between" }}>
                    <span style={{ color: "var(--text-secondary)" }}>ABR Multi-Rendition:</span>
                    <span
                      style={{
                        color: rep().capacity.supportsAbrLadder
                          ? "var(--success-text)"
                          : "var(--text-muted)",
                        "font-weight": "600",
                      }}
                    >
                      {rep().capacity.supportsAbrLadder ? "GPU split ladder" : "Single rendition"}
                    </span>
                  </div>
                </div>
              </div>

              {/* Hailo NPU & Cooperative Sharing Card */}
              <Show when={hardwareSections(rep()).hailo || showAll()}>
                <div
                  data-testid="hw-hailo-card"
                  style={{
                    padding: "20px",
                    background: "var(--bg-surface)",
                    border: "1px solid var(--border)",
                    "border-radius": "var(--radius-md)",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      "justify-content": "space-between",
                      "align-items": "center",
                      "margin-bottom": "14px",
                    }}
                  >
                    <h2 style={{ margin: 0, "font-size": "16px", "font-weight": "700" }}>
                      Hailo NPU co-tenancy
                    </h2>
                    <span
                      style={{
                        padding: "3px 10px",
                        "border-radius": "12px",
                        background: "var(--bg-overlay)",
                        color: "var(--text-secondary)",
                        "font-size": "12px",
                        "font-weight": "600",
                      }}
                    >
                      {rep().hailo.sharingMode}
                    </span>
                  </div>

                  <div
                    style={{
                      display: "flex",
                      "flex-direction": "column",
                      gap: "8px",
                      "font-size": "13px",
                    }}
                  >
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>VDevice Group ID:</span>
                      <span style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}>
                        {rep().hailo.vdeviceGroupId}
                      </span>
                    </div>
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>Duty Cycle Budget:</span>
                      <span style={{ "font-weight": "600" }}>{rep().hailo.dutyCyclePercent}%</span>
                    </div>
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>Active Co-Tenants:</span>
                      <span>
                        {rep().hailo.activeCoTenants.length > 0
                          ? rep().hailo.activeCoTenants.join(", ")
                          : "None detected"}
                      </span>
                    </div>
                    <div style={{ display: "flex", "justify-content": "space-between" }}>
                      <span style={{ color: "var(--text-secondary)" }}>AI Pipelines:</span>
                      <span>
                        {rep().hailo.supportedPipelines.length > 0
                          ? rep().hailo.supportedPipelines.join(", ")
                          : "CPU Fallback"}
                      </span>
                    </div>
                    <Show when={rep().hailo.firmwareVersion}>
                      <div style={{ display: "flex", "justify-content": "space-between" }}>
                        <span style={{ color: "var(--text-secondary)" }}>HailoRT Firmware:</span>
                        <span style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}>
                          v{rep().hailo.firmwareVersion}
                        </span>
                      </div>
                    </Show>
                    {/* HEF Model rows with file picker buttons */}
                    <div
                      style={{
                        display: "flex",
                        "justify-content": "space-between",
                        "align-items": "center",
                        gap: "8px",
                      }}
                    >
                      <span style={{ color: "var(--text-secondary)" }}>Vision HEF Model:</span>
                      <div
                        style={{
                          display: "flex",
                          "align-items": "center",
                          gap: "6px",
                          "min-width": "0",
                        }}
                      >
                        <span
                          style={{
                            "font-family": "var(--font-mono)",
                            "font-size": "12px",
                            overflow: "hidden",
                            "text-overflow": "ellipsis",
                            "white-space": "nowrap",
                          }}
                          title={rep().hailo.activeHefModel ?? ""}
                        >
                          {rep().hailo.activeHefModel?.split("/").pop() || "None selected"}
                        </span>
                        <button
                          type="button"
                          data-testid="pick-vision-hef"
                          onClick={() => setPickerSlot("vision")}
                          style={{
                            padding: "2px 7px",
                            "font-size": "11px",
                            background: "var(--bg-overlay)",
                            color: "var(--text-primary)",
                            border: "1px solid var(--border)",
                            "border-radius": "var(--radius-sm)",
                            cursor: "pointer",
                          }}
                        >
                          Select .hef
                        </button>
                      </div>
                    </div>

                    <div
                      style={{
                        display: "flex",
                        "justify-content": "space-between",
                        "align-items": "center",
                        gap: "8px",
                      }}
                    >
                      <span style={{ color: "var(--text-secondary)" }}>GenAI VLM HEF:</span>
                      <div
                        style={{
                          display: "flex",
                          "align-items": "center",
                          gap: "6px",
                          "min-width": "0",
                        }}
                      >
                        <span
                          style={{
                            "font-family": "var(--font-mono)",
                            "font-size": "12px",
                            overflow: "hidden",
                            "text-overflow": "ellipsis",
                            "white-space": "nowrap",
                          }}
                          title={rep().hailo.activeVlmHefModel ?? ""}
                        >
                          {rep().hailo.activeVlmHefModel?.split("/").pop() || "None selected"}
                        </span>
                        <button
                          type="button"
                          data-testid="pick-vlm-hef"
                          onClick={() => setPickerSlot("vlm")}
                          style={{
                            padding: "2px 7px",
                            "font-size": "11px",
                            background: "var(--bg-overlay)",
                            color: "var(--text-primary)",
                            border: "1px solid var(--border)",
                            "border-radius": "var(--radius-sm)",
                            cursor: "pointer",
                          }}
                        >
                          Select .hef
                        </button>
                      </div>
                    </div>

                    <div
                      style={{
                        display: "flex",
                        "justify-content": "space-between",
                        "align-items": "center",
                        gap: "8px",
                      }}
                    >
                      <span style={{ color: "var(--text-secondary)" }}>GenAI LLM HEF:</span>
                      <div
                        style={{
                          display: "flex",
                          "align-items": "center",
                          gap: "6px",
                          "min-width": "0",
                        }}
                      >
                        <span
                          style={{
                            "font-family": "var(--font-mono)",
                            "font-size": "12px",
                            overflow: "hidden",
                            "text-overflow": "ellipsis",
                            "white-space": "nowrap",
                          }}
                          title={rep().hailo.activeLlmHefModel ?? ""}
                        >
                          {rep().hailo.activeLlmHefModel?.split("/").pop() || "None selected"}
                        </span>
                        <button
                          type="button"
                          data-testid="pick-llm-hef"
                          onClick={() => setPickerSlot("llm")}
                          style={{
                            padding: "2px 7px",
                            "font-size": "11px",
                            background: "var(--bg-overlay)",
                            color: "var(--text-primary)",
                            border: "1px solid var(--border)",
                            "border-radius": "var(--radius-sm)",
                            cursor: "pointer",
                          }}
                        >
                          Select .hef
                        </button>
                      </div>
                    </div>

                    <div
                      style={{
                        display: "flex",
                        "justify-content": "space-between",
                        "align-items": "center",
                        gap: "8px",
                      }}
                    >
                      <span style={{ color: "var(--text-secondary)" }}>Whisper ASR HEF:</span>
                      <div
                        style={{
                          display: "flex",
                          "align-items": "center",
                          gap: "6px",
                          "min-width": "0",
                        }}
                      >
                        <span
                          style={{
                            "font-family": "var(--font-mono)",
                            "font-size": "12px",
                            overflow: "hidden",
                            "text-overflow": "ellipsis",
                            "white-space": "nowrap",
                          }}
                          title={rep().hailo.activeWhisperHefModel ?? ""}
                        >
                          {rep().hailo.activeWhisperHefModel?.split("/").pop() || "None selected"}
                        </span>
                        <button
                          type="button"
                          data-testid="pick-whisper-hef"
                          onClick={() => setPickerSlot("whisper")}
                          style={{
                            padding: "2px 7px",
                            "font-size": "11px",
                            background: "var(--bg-overlay)",
                            color: "var(--text-primary)",
                            border: "1px solid var(--border)",
                            "border-radius": "var(--radius-sm)",
                            cursor: "pointer",
                          }}
                        >
                          Select .hef
                        </button>
                      </div>
                    </div>
                    <Show when={rep().hailo.nncUtilizationPercent != null}>
                      <div style={{ display: "flex", "justify-content": "space-between" }}>
                        <span style={{ color: "var(--text-secondary)" }}>NNC Load / Temp:</span>
                        <span style={{ "font-weight": "600" }}>
                          {rep().hailo.nncUtilizationPercent?.toFixed(1)}%
                          {rep().hailo.temperatureC != null
                            ? ` · ${rep().hailo.temperatureC?.toFixed(1)} °C`
                            : ""}
                        </span>
                      </div>
                    </Show>
                    <Show when={rep().hailo.ramUsedMb != null && rep().hailo.ramTotalMb != null}>
                      <div style={{ display: "flex", "justify-content": "space-between" }}>
                        <span style={{ color: "var(--text-secondary)" }}>NPU DDR Memory:</span>
                        <span style={{ "font-family": "var(--font-mono)", "font-size": "12px" }}>
                          {rep().hailo.ramUsedMb} / {rep().hailo.ramTotalMb} MB
                        </span>
                      </div>
                    </Show>
                  </div>
                </div>
              </Show>
            </div>

            <Show when={!hardwareSections(rep()).hailo}>
              <p
                data-testid="hw-hidden-sections"
                style={{ margin: 0, color: "var(--text-secondary)", "font-size": "13px" }}
              >
                <Show
                  when={showAll()}
                  fallback="The Hailo NPU card is hidden because this server has no Hailo device. "
                >
                  This server has no Hailo device, so the Hailo NPU card does not apply.{" "}
                </Show>
                <button
                  type="button"
                  onClick={() => setShowAll(!showAll())}
                  style={{
                    background: "none",
                    border: "none",
                    padding: 0,
                    color: "var(--accent-text)",
                    cursor: "pointer",
                    "font-size": "13px",
                  }}
                >
                  {showAll() ? "Hide them" : "Show all"}
                </button>
              </p>
            </Show>

            <p class="mbl-help" style={{ margin: 0 }}>
              {t("AI engines, NPU models and server voices are under")}{" "}
              <a href="/admin/ai?section=engines">{t("AI")}</a>.
            </p>

            {/* Self-Test Capability Matrix Table */}
            <div>
              <h2 style={{ "font-size": "18px", "font-weight": "700", "margin-bottom": "12px" }}>
                Self-test capability matrix
              </h2>
              <div class="mbl-table-wrap">
                <table class="mbl-table">
                  <thead>
                    <tr>
                      <th>Backend</th>
                      <th>Codec</th>
                      <th>Operation</th>
                      <th>Status</th>
                      <th>Throughput (FPS)</th>
                    </tr>
                  </thead>
                  <tbody>
                    <Show
                      when={rep().capabilities.length > 0}
                      fallback={
                        <tr>
                          <td colSpan={5} style={{ color: "var(--text-muted)" }}>
                            No self-test results recorded yet. Click "Run self-test" to benchmark
                            available backends.
                          </td>
                        </tr>
                      }
                    >
                      <For each={rep().capabilities.filter((cap) => !cap.absent)}>
                        {(cap) => (
                          <>
                            <tr>
                              <td class="mbl-table-title">{cap.backend}</td>
                              <td
                                data-label={t("Codec")}
                                style={{ "font-family": "var(--font-mono)" }}
                              >
                                {cap.codec}
                              </td>
                              <td data-label={t("Operation")}>{cap.operation}</td>
                              <td data-label={t("Status")}>
                                <span
                                  style={{
                                    padding: "2px 8px",
                                    "border-radius": "10px",
                                    "font-size": "11px",
                                    "font-weight": "600",
                                    background: cap.ok
                                      ? "rgba(16, 185, 129, 0.15)"
                                      : "rgba(239, 68, 68, 0.15)",
                                    color: cap.ok ? "var(--success-text)" : "var(--danger-text)",
                                  }}
                                >
                                  {cap.ok ? "PASS" : "FAIL"}
                                </span>
                              </td>
                              <td data-label={t("Throughput (FPS)")}>
                                {cap.fps != null ? `${cap.fps.toFixed(1)} fps` : "—"}
                              </td>
                            </tr>
                            <Show when={!cap.ok && cap.error}>
                              <tr>
                                <td colSpan={5}>
                                  <details>
                                    <summary style={{ cursor: "pointer", "font-size": "13px" }}>
                                      Show details
                                    </summary>
                                    <div
                                      style={{
                                        "margin-top": "8px",
                                        color: "var(--text-muted)",
                                        "font-family": "var(--font-mono)",
                                        "font-size": "12px",
                                        "white-space": "pre-wrap",
                                        "overflow-wrap": "anywhere",
                                      }}
                                    >
                                      {cap.error}
                                    </div>
                                  </details>
                                </td>
                              </tr>
                            </Show>
                          </>
                        )}
                      </For>
                    </Show>
                  </tbody>
                </table>
              </div>
            </div>

            <Show when={absentHardware(rep())}>
              {(names) => (
                <p class="mbl-help" data-testid="hw-absent" style={{ margin: 0 }}>
                  <span>Not in this computer</span>
                  {": "}
                  <span>{names()}</span>
                </p>
              )}
            </Show>

            {/* Recent Backend Failures */}
            <Show when={rep().recentFailures.length > 0}>
              <div>
                <h2 style={{ "font-size": "18px", "font-weight": "700", "margin-bottom": "12px" }}>
                  Recent backend fallback events
                </h2>
                <div class="mbl-table-wrap">
                  <table class="mbl-table">
                    <thead>
                      <tr>
                        <th>Backend</th>
                        <th>Codec</th>
                        <th>Reason</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={rep().recentFailures}>
                        {(fail) => (
                          <tr>
                            <td class="mbl-table-title">{fail.backend}</td>
                            <td data-label={t("Codec")}>{fail.codec}</td>
                            <td data-label={t("Reason")} style={{ color: "var(--danger-text)" }}>
                              {fail.reason}
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </div>
            </Show>
          </Stack>
        )}
      </Show>

      <Show when={pickerSlot()}>
        {(slot) => (
          <HefModelPickerDialog
            open={pickerSlot() !== null}
            slotLabel={SLOT_METADATA[slot()].label}
            slotDescription={SLOT_METADATA[slot()].description}
            currentPath={currentSlotPath(slot())}
            onClose={() => setPickerSlot(null)}
            onSelect={(path) => handleSaveHefPath(slot(), path)}
          />
        )}
      </Show>
    </div>
  );
}

export default Hardware;
