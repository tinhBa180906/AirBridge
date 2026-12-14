import { Bluetooth, RefreshCw, Wifi, BellOff } from "lucide-react";
import type {
  BleConnectionStatus,
  NetworkDiagnostics
} from "../services/tauriApi";

interface StatusHeaderProps {
  bleStatus: BleConnectionStatus;
  diagnostics: NetworkDiagnostics | null;
  dndEnabled: boolean;
  reconnectingBle: boolean;
  onReconnectBle: () => void;
}

function formatBleLabel(status: BleConnectionStatus): {
  text: string;
  title?: string;
  tone: string;
} {
  switch (status.state) {
    case "CONNECTED":
      return {
        text: `BLE: ${status.detail.device_name}`,
        title: `Đã kết nối ANCS (${status.detail.ble_address})`,
        tone: "border-emerald-700/70 bg-emerald-950/60 text-emerald-300"
      };
    case "SCANNING":
    case "CONNECTING":
      return {
        text: status.state === "SCANNING" ? "BLE: Đang tìm iPhone..." : "BLE: Đang kết nối...",
        tone: "border-amber-700/70 bg-amber-950/60 text-amber-300"
      };
    case "MISSING_SHARE_NOTIFICATIONS_PERMISSION":
      return {
        text: "BLE: Thiếu quyền Share System Notifications",
        title: "Bật 'Share System Notifications' trong Cài đặt Bluetooth trên iPhone",
        tone: "border-red-700/70 bg-red-950/60 text-red-300"
      };
    case "ERROR":
      return {
        text: `BLE: ${status.detail}`,
        title: status.detail,
        tone: "border-red-700/70 bg-red-950/60 text-red-300"
      };
    case "DISCONNECTED":
    default:
      return {
        text: "BLE: Ngắt kết nối",
        tone: "border-slate-700 bg-slate-900 text-slate-300"
      };
  }
}

export function StatusHeader({
  bleStatus,
  diagnostics,
  dndEnabled,
  reconnectingBle,
  onReconnectBle
}: StatusHeaderProps) {
  const bleBadge = formatBleLabel(bleStatus);

  return (
    <header className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800 bg-slate-900/40 px-6 py-3.5">
      <div className="flex flex-wrap items-center gap-2.5 text-xs">
        <div className="inline-flex items-center gap-1.5 rounded-full border border-slate-700 bg-slate-900 px-3 py-1 text-slate-200">
          <Wifi className="h-3.5 w-3.5 text-sky-400" />
          <span className="font-mono">
            {diagnostics ? diagnostics.server_url : "LAN: Đang khởi tạo..."}
          </span>
          {diagnostics?.mdns_active && (
            <span className="text-slate-400">(airbridge.local)</span>
          )}
        </div>

        <div
          title={bleBadge.title}
          className={`inline-flex max-w-md items-center gap-1.5 rounded-full border px-3 py-1 ${bleBadge.tone}`}
        >
          <Bluetooth className="h-3.5 w-3.5 shrink-0" />
          <span className="truncate">{bleBadge.text}</span>
        </div>

        {dndEnabled && (
          <div className="inline-flex items-center gap-1.5 rounded-full border border-amber-700/70 bg-amber-950/60 px-3 py-1 text-amber-300">
            <BellOff className="h-3.5 w-3.5" />
            <span>DND đang bật</span>
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={onReconnectBle}
        disabled={reconnectingBle}
        className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
      >
        <RefreshCw
          className={`h-3.5 w-3.5 ${reconnectingBle ? "animate-spin" : ""}`}
        />
        <span>Kết nối lại BLE</span>
      </button>
    </header>
  );
}
