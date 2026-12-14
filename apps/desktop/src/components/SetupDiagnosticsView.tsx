import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Bluetooth,
  CheckCircle2,
  Copy,
  Eye,
  EyeOff,
  Image as ImageIcon,
  QrCode,
  RefreshCw,
  ShieldCheck,
  Wifi
} from "lucide-react";
import {
  tauriApi,
  type BleConnectionStatus,
  type NetworkDiagnostics,
  type ShortcutSetupInfo
} from "../services/tauriApi";

interface SetupDiagnosticsViewProps {
  onNavigateDevices: () => void;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

interface HealthProbeResult {
  ok: boolean;
  latencyMs: number | null;
  detail: string;
}

export function SetupDiagnosticsView({
  onNavigateDevices,
  onNotify
}: SetupDiagnosticsViewProps) {
  const [setupInfo, setSetupInfo] = useState<ShortcutSetupInfo | null>(null);
  const [diagnostics, setDiagnostics] = useState<NetworkDiagnostics | null>(null);
  const [bleStatus, setBleStatus] = useState<BleConnectionStatus>({
    state: "DISCONNECTED"
  });
  const [healthProbe, setHealthProbe] = useState<HealthProbeResult | null>(null);
  const [checking, setChecking] = useState(false);

  // Kept strictly in component state (never persisted to localStorage or logged).
  const [tokenInput, setTokenInput] = useState("");
  const [showToken, setShowToken] = useState(false);

  const copyValue = async (label: string, value: string) => {
    try {
      await tauriApi.copyTextToClipboard(value);
      onNotify("success", `Đã sao chép ${label}.`);
    } catch (err) {
      onNotify("error", `Không thể sao chép ${label}: ${String(err)}`);
    }
  };

  const runDiagnostics = useCallback(async () => {
    setChecking(true);
    try {
      const [info, diag, ble] = await Promise.all([
        tauriApi.getShortcutSetupInfo(),
        tauriApi.runNetworkDiagnostics(),
        tauriApi.getBleStatus()
      ]);
      setSetupInfo(info);
      setDiagnostics(diag);
      setBleStatus(ble);

      const controller = new AbortController();
      const timeoutId = window.setTimeout(() => controller.abort(), 2000);
      const startedAt = performance.now();
      try {
        const resp = await fetch(info.health_url, {
          signal: controller.signal
        });
        const latencyMs = Math.round(performance.now() - startedAt);
        if (resp.ok) {
          setHealthProbe({
            ok: true,
            latencyMs,
            detail: `HTTP 200 OK (${latencyMs} ms)`
          });
        } else {
          setHealthProbe({
            ok: false,
            latencyMs,
            detail: `HTTP ${resp.status}`
          });
        }
      } catch (err) {
        setHealthProbe({
          ok: false,
          latencyMs: null,
          detail:
            err instanceof Error ? err.message : "Không thể kết nối /health"
        });
      } finally {
        window.clearTimeout(timeoutId);
      }
    } catch (err) {
      onNotify("error", `Chẩn đoán thất bại: ${String(err)}`);
    } finally {
      setChecking(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void runDiagnostics();
    let unlisten: (() => void) | undefined;
    void tauriApi.onBleStatusChanged(setBleStatus).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [runDiagnostics]);

  const handleReconnectBle = async () => {
    try {
      await tauriApi.triggerBleReconnect();
      onNotify("info", "Đang kết nối lại BLE ANCS...");
      const next = await tauriApi.getBleStatus();
      setBleStatus(next);
    } catch (err) {
      onNotify("error", `Kết nối lại BLE thất bại: ${String(err)}`);
    }
  };

  const bearerHeaderValue = tokenInput.trim()
    ? `Bearer ${tokenInput.trim()}`
    : "Bearer <DAN_TOKEN_CUA_BAN_VAO_DAY>";

  const handleCopyShortcutSummary = () => {
    if (!setupInfo) return;
    const summary = [
      "=== AirBridge iOS Shortcut: Gửi sang Laptop ===",
      `1. URL: ${setupInfo.upload_url}`,
      "2. Method: POST",
      `3. Header: Authorization = ${bearerHeaderValue}`,
      "4. Request Body: Form -> File field key = file, value = Shortcut Input",
      `Safari Portal: ${setupInfo.portal_url} (hoặc ${setupInfo.mdns_url})`
    ].join("\n");
    void copyValue("tóm tắt cấu hình Shortcut", summary);
  };

  const isLoopbackOrAny =
    !diagnostics ||
    diagnostics.lan_ip === "0.0.0.0" ||
    diagnostics.lan_ip.startsWith("127.");

  return (
    <div className="space-y-6">
      {/* Section A: 3-Step iPhone Setup Wizard */}
      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5 space-y-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-base font-semibold text-white">
              Thiết lập iPhone nhanh trong 3 bước (&lt; 60 giây)
            </h2>
            <p className="text-xs text-slate-400">
              Không cần cài app iOS ngoài — dùng Safari &amp; Apple Shortcuts có sẵn.
            </p>
          </div>
          {setupInfo && (
            <button
              type="button"
              onClick={handleCopyShortcutSummary}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
            >
              <Copy className="h-3.5 w-3.5" />
              <span>Sao chép tóm tắt cấu hình Shortcut</span>
            </button>
          )}
        </div>

        {/* Step 1 */}
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-semibold text-sky-400">
              Bước 1 — Ghép đôi LAN &amp; Mở Web Portal trên Safari
            </h3>
            <button
              type="button"
              onClick={onNavigateDevices}
              className="inline-flex items-center gap-1.5 rounded-lg bg-sky-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-sky-500"
            >
              <QrCode className="h-3.5 w-3.5" />
              <span>Mở màn hình Ghép đôi QR</span>
            </button>
          </div>

          {setupInfo && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5 text-xs">
              <div className="flex items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900 px-3 py-2">
                <div className="min-w-0">
                  <div className="text-slate-400">URL LAN trực tiếp:</div>
                  <div className="truncate font-mono text-slate-100">
                    {setupInfo.portal_url}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    void copyValue("URL LAN", setupInfo.portal_url)
                  }
                  className="shrink-0 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 hover:bg-slate-700"
                >
                  Copy
                </button>
              </div>

              <div className="flex items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900 px-3 py-2">
                <div className="min-w-0">
                  <div className="text-slate-400">URL mDNS:</div>
                  <div className="truncate font-mono text-slate-100">
                    {setupInfo.mdns_url}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    void copyValue("URL mDNS", setupInfo.mdns_url)
                  }
                  className="shrink-0 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 hover:bg-slate-700"
                >
                  Copy
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Step 2 */}
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-3">
          <h3 className="text-sm font-semibold text-sky-400">
            Bước 2 — Tạo Phím tắt &quot;Gửi sang Laptop&quot; (Apple Shortcuts — 2 chạm)
          </h3>
          <ol className="list-decimal list-inside space-y-1.5 text-xs text-slate-300">
            <li>
              Mở ứng dụng <strong>Phím tắt (Shortcuts)</strong> trên iPhone → nhấn{" "}
              <code className="rounded bg-slate-800 px-1">+</code> → đặt tên{" "}
              <strong>Gửi sang Laptop</strong>.
            </li>
            <li>
              Nhấn biểu tượng <code className="rounded bg-slate-800 px-1">(i)</code>{" "}
              ở dưới cùng → bật{" "}
              <strong>Hiển thị trong Bảng chia sẻ (Show in Share Sheet)</strong> →
              chọn chỉ nhận <strong>Hình ảnh (Images)</strong>.
            </li>
            <li>
              Thêm hành động{" "}
              <strong>Lấy nội dung của URL (Get Contents of URL)</strong> với 4
              thông số:
              <ul className="mt-1.5 ml-5 list-disc space-y-1 text-slate-300">
                <li>
                  <strong>Method:</strong>{" "}
                  <code className="rounded bg-slate-800 px-1">POST</code>
                </li>
                <li>
                  <strong>Request Body:</strong>{" "}
                  <code className="rounded bg-slate-800 px-1">Form</code> → trường{" "}
                  <strong>Tệp (File)</strong>: Key ={" "}
                  <code className="rounded bg-slate-800 px-1">file</code>, Value ={" "}
                  <strong>Đầu vào phím tắt (Shortcut Input)</strong>
                </li>
              </ul>
            </li>
          </ol>

          {setupInfo && (
            <div className="space-y-2.5 pt-1 text-xs">
              <div className="flex items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900 px-3 py-2">
                <div className="min-w-0">
                  <div className="text-slate-400">Upload URL:</div>
                  <div className="truncate font-mono text-slate-100">
                    {setupInfo.upload_url}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    void copyValue("Upload URL", setupInfo.upload_url)
                  }
                  className="shrink-0 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 hover:bg-slate-700"
                >
                  Copy
                </button>
              </div>

              <div className="rounded-lg border border-slate-800 bg-slate-900 p-3 space-y-2">
                <div className="text-slate-400">
                  Header <code className="text-slate-200">Authorization</code>{" "}
                  (tùy chọn dán <code className="text-slate-200">auth_token</code>{" "}
                  từ Bước 1 để tạo chuỗi sẵn, không lưu lên ổ đĩa):
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <div className="relative flex-1 min-w-[200px]">
                    <input
                      type={showToken ? "text" : "password"}
                      value={tokenInput}
                      onChange={(e) => setTokenInput(e.target.value)}
                      placeholder="Dán auth_token (nếu muốn)..."
                      className="w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 pr-8 font-mono text-xs text-slate-100"
                    />
                    <button
                      type="button"
                      onClick={() => setShowToken((v) => !v)}
                      className="absolute right-2 top-1/2 -translate-y-1/2 text-slate-400 hover:text-white"
                      aria-label={showToken ? "Ẩn token" : "Hiện token"}
                    >
                      {showToken ? (
                        <EyeOff className="h-3.5 w-3.5" />
                      ) : (
                        <Eye className="h-3.5 w-3.5" />
                      )}
                    </button>
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      void copyValue("Header Authorization", bearerHeaderValue)
                    }
                    className="rounded-md border border-slate-700 bg-slate-800 px-3 py-1.5 font-medium hover:bg-slate-700"
                  >
                    Copy Bearer Header
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Step 3 */}
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-1.5">
          <h3 className="text-sm font-semibold text-sky-400">
            Bước 3 — Bật Đồng bộ Thông báo qua Bluetooth (BLE ANCS)
          </h3>
          <p className="text-xs text-slate-300">
            1. Ghép đôi Bluetooth với PC này trong{" "}
            <strong>Cài đặt → Bluetooth</strong> trên iPhone.
          </p>
          <p className="text-xs text-slate-300">
            2. Nhấn biểu tượng <code className="rounded bg-slate-800 px-1">(i)</code>{" "}
            cạnh tên PC → bật{" "}
            <strong>Chia sẻ thông báo hệ thống (Share System Notifications)</strong>.
          </p>
        </div>
      </section>

      {/* Section B: System & Network Diagnostics Panel */}
      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Activity className="h-5 w-5 text-sky-400" />
            <h2 className="text-base font-semibold text-white">
              Chẩn đoán Hệ thống &amp; Mạng LAN (RSK-03)
            </h2>
          </div>
          <button
            type="button"
            disabled={checking}
            onClick={() => void runDiagnostics()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`}
            />
            <span>Chạy kiểm tra lại</span>
          </button>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
          {/* 1. LAN IPv4 & mDNS */}
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-2">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 font-semibold text-white">
                <Wifi className="h-4 w-4 text-sky-400" />
                <span>Mạng LAN nội bộ &amp; mDNS</span>
              </span>
              {isLoopbackOrAny ? (
                <AlertTriangle className="h-4 w-4 text-amber-400" />
              ) : (
                <CheckCircle2 className="h-4 w-4 text-emerald-400" />
              )}
            </div>
            <div className="font-mono text-slate-300">
              IP: {diagnostics?.lan_ip ?? "..."} • Port:{" "}
              {diagnostics?.port ?? "..."} • mDNS:{" "}
              {diagnostics?.mdns_active ? "Đang phát" : "Tắt"}
            </div>
            <p className="text-slate-400">
              {isLoopbackOrAny
                ? "Chưa phát hiện IP LAN riêng tư (192.168.x.x / 10.x.x.x). Kiểm tra kết nối Wi-Fi/Ethernet."
                : "Nếu iPhone cùng Wi-Fi vẫn không vào được, hãy tắt AP/Client Isolation trên router."}
            </p>
          </div>

          {/* 2. /api/v1/health & Firewall */}
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-2">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 font-semibold text-white">
                <ShieldCheck className="h-4 w-4 text-sky-400" />
                <span>HTTP /api/v1/health &amp; Firewall</span>
              </span>
              {healthProbe?.ok ? (
                <CheckCircle2 className="h-4 w-4 text-emerald-400" />
              ) : (
                <AlertTriangle className="h-4 w-4 text-amber-400" />
              )}
            </div>
            <div className="font-mono text-slate-300">
              {healthProbe ? healthProbe.detail : "Đang kiểm tra..."}
            </div>
            <p className="text-slate-400">
              {diagnostics?.firewall_hint ??
                "Cho phép AirBridge qua Windows Defender Firewall (Private Network)."}
            </p>
          </div>

          {/* 3. BLE ANCS */}
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-2">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 font-semibold text-white">
                <Bluetooth className="h-4 w-4 text-sky-400" />
                <span>Bluetooth BLE ANCS</span>
              </span>
              {bleStatus.state === "CONNECTED" ? (
                <CheckCircle2 className="h-4 w-4 text-emerald-400" />
              ) : (
                <AlertTriangle className="h-4 w-4 text-amber-400" />
              )}
            </div>
            <div className="font-mono text-slate-300">
              {bleStatus.state === "CONNECTED"
                ? `Đã kết nối: ${bleStatus.detail.device_name} (${bleStatus.detail.ble_address})`
                : bleStatus.state === "ERROR"
                  ? `Lỗi: ${bleStatus.detail}`
                  : bleStatus.state === "MISSING_SHARE_NOTIFICATIONS_PERMISSION"
                    ? "Thiếu quyền Share System Notifications trên iPhone"
                    : bleStatus.state === "SCANNING"
                      ? "Đang tìm iPhone đã ghép đôi..."
                      : bleStatus.state === "CONNECTING"
                        ? "Đang kết nối dịch vụ Apple ANCS..."
                        : "Ngắt kết nối (DISCONNECTED)"}
            </div>
            <div className="flex items-center justify-between gap-2 pt-1">
              <span className="text-slate-400">
                Ngắt Microsoft Phone Link nếu BLE bị tranh chấp.
              </span>
              <button
                type="button"
                onClick={() => void handleReconnectBle()}
                className="shrink-0 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 text-slate-200 hover:bg-slate-700"
              >
                Kết nối lại BLE
              </button>
            </div>
          </div>

          {/* 4. WIC HEIC */}
          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 space-y-2">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 font-semibold text-white">
                <ImageIcon className="h-4 w-4 text-sky-400" />
                <span>Giải mã HEIC Clipboard (Windows WIC)</span>
              </span>
              {diagnostics?.heif_wic_available ? (
                <CheckCircle2 className="h-4 w-4 text-emerald-400" />
              ) : (
                <AlertTriangle className="h-4 w-4 text-amber-400" />
              )}
            </div>
            <p className="text-slate-400">
              {diagnostics?.heif_wic_available
                ? "Sẵn sàng giải mã ảnh .HEIC trong RAM để copy vào Clipboard."
                : "Thiếu HEIF Image Extensions từ Microsoft Store (ảnh .HEIC gốc vẫn được lưu nguyên vẹn vào ổ đĩa)."}
            </p>
          </div>
        </div>
      </section>
    </div>
  );
}
