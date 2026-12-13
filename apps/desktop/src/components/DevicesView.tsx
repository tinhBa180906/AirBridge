import { useCallback, useEffect, useState } from "react";
import QRCode from "qrcode";
import { QrCode, Smartphone, Trash2 } from "lucide-react";
import {
  tauriApi,
  type Device,
  type PairingSessionInfo
} from "../services/tauriApi";

interface DevicesViewProps {
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export function DevicesView({ onNotify }: DevicesViewProps) {
  const [devices, setDevices] = useState<Device[]>([]);
  const [session, setSession] = useState<PairingSessionInfo | null>(null);
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);
  const [secondsLeft, setSecondsLeft] = useState<number>(0);
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);

  const loadDevices = useCallback(async () => {
    try {
      const list = await tauriApi.getPairedDevices();
      setDevices(list);
    } catch (err) {
      onNotify("error", `Không thể tải danh sách thiết bị: ${String(err)}`);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadDevices();
    let unlisten: (() => void) | undefined;
    void tauriApi
      .onDevicePaired(() => {
        setSession(null);
        setQrDataUrl(null);
        void loadDevices();
        onNotify("success", "Đã ghép đôi thiết bị iPhone mới thành công.");
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [loadDevices, onNotify]);

  useEffect(() => {
    if (!session) {
      setSecondsLeft(0);
      return;
    }
    const updateCountdown = () => {
      const diff = Math.max(
        0,
        Math.floor((new Date(session.expires_at).getTime() - Date.now()) / 1000)
      );
      setSecondsLeft(diff);
      if (diff === 0) {
        setSession(null);
        setQrDataUrl(null);
      }
    };
    updateCountdown();
    const timer = window.setInterval(updateCountdown, 1000);
    return () => window.clearInterval(timer);
  }, [session]);

  const handleStartPairing = async () => {
    try {
      const next = await tauriApi.startPairingSession();
      const portalUrl = `${next.server_url}/?pin=${encodeURIComponent(next.pin)}`;
      const dataUrl = await QRCode.toDataURL(portalUrl, {
        width: 200,
        margin: 1,
        color: { dark: "#0f172a", light: "#ffffff" }
      });
      setSession(next);
      setQrDataUrl(dataUrl);
    } catch (err) {
      onNotify("error", `Không thể tạo phiên ghép đôi: ${String(err)}`);
    }
  };

  const handleRevoke = async (deviceId: string) => {
    if (confirmRevokeId !== deviceId) {
      setConfirmRevokeId(deviceId);
      return;
    }
    try {
      await tauriApi.revokeDevice(deviceId);
      setConfirmRevokeId(null);
      onNotify("info", "Đã thu hồi quyền truy cập thiết bị.");
      await loadDevices();
    } catch (err) {
      onNotify("error", `Thu hồi quyền thất bại: ${String(err)}`);
    }
  };

  return (
    <div className="space-y-6">
      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-base font-semibold text-white">
              Ghép đôi iPhone qua QR &amp; PIN (120s)
            </h2>
            <p className="text-xs text-slate-400">
              Mở Camera iPhone quét mã QR để mở Safari Local Portal và tự điền PIN.
            </p>
          </div>
          <button
            type="button"
            onClick={() => void handleStartPairing()}
            className="inline-flex items-center gap-2 rounded-xl bg-sky-600 px-4 py-2 text-sm font-semibold text-white hover:bg-sky-500"
          >
            <QrCode className="h-4 w-4" />
            <span>Tạo mã QR ghép đôi mới</span>
          </button>
        </div>

        {session && qrDataUrl && (
          <div className="mt-5 flex flex-wrap items-center gap-6 rounded-xl border border-slate-800 bg-slate-950/70 p-4">
            <img
              src={qrDataUrl}
              alt="AirBridge Pairing QR"
              className="h-44 w-44 rounded-lg bg-white p-2"
            />
            <div className="space-y-2">
              <div className="text-xs text-slate-400">Mã PIN một lần:</div>
              <div className="font-mono text-3xl font-bold tracking-widest text-sky-400">
                {session.pin}
              </div>
              <div className="text-xs text-slate-300">
                Địa chỉ Portal:{" "}
                <span className="font-mono">{session.server_url}</span>
              </div>
              <div className="text-xs font-medium text-amber-300">
                Hết hạn sau: {secondsLeft}s
              </div>
            </div>
          </div>
        )}
      </section>

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5">
        <h3 className="mb-3 text-sm font-semibold text-white">
          Thiết bị đã ghép đôi ({devices.length})
        </h3>
        {devices.length === 0 ? (
          <p className="text-sm text-slate-400">
            Chưa có thiết bị nào được ghép đôi.
          </p>
        ) : (
          <div className="space-y-2.5">
            {devices.map((dev) => (
              <div
                key={dev.device_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-slate-800 bg-slate-950/60 px-4 py-3 text-xs"
              >
                <div className="flex items-center gap-3">
                  <Smartphone className="h-5 w-5 text-sky-400" />
                  <div>
                    <div className="text-sm font-semibold text-white">
                      {dev.device_name}{" "}
                      <span className="ml-1 rounded bg-slate-800 px-1.5 py-0.5 text-[11px] font-normal text-slate-300">
                        {dev.os_type}
                      </span>
                    </div>
                    <div className="text-slate-400">
                      Hoạt động gần nhất:{" "}
                      {new Date(dev.last_seen_at).toLocaleString("vi-VN")}
                    </div>
                  </div>
                </div>

                <button
                  type="button"
                  onClick={() => void handleRevoke(dev.device_id)}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 font-medium ${
                    confirmRevokeId === dev.device_id
                      ? "border-red-500 bg-red-600 text-white"
                      : "border-red-800/70 bg-red-950/60 text-red-200 hover:bg-red-900/60"
                  }`}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  <span>
                    {confirmRevokeId === dev.device_id
                      ? "Xác nhận thu hồi?"
                      : "Thu hồi quyền (Revoke)"}
                  </span>
                </button>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
