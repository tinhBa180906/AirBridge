import { useCallback, useEffect, useState } from "react";
import { disable as disableAutostart, enable as enableAutostart, isEnabled as isAutostartEnabled } from "@tauri-apps/plugin-autostart";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Save } from "lucide-react";
import { tauriApi, type AppSetting } from "../services/tauriApi";

interface SettingsViewProps {
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

function getVal(settings: AppSetting[], key: string, fallback: string): string {
  return settings.find((s) => s.setting_key === key)?.setting_value ?? fallback;
}

export function SettingsView({ onNotify }: SettingsViewProps) {
  const [saveDirectory, setSaveDirectory] = useState("");
  const [organizeByDate, setOrganizeByDate] = useState(false);
  const [autoCopyClipboard, setAutoCopyClipboard] = useState(true);
  const [privacyMode, setPrivacyMode] = useState(false);
  const [autoDndFullscreen, setAutoDndFullscreen] = useState(true);
  const [notifRetentionHours, setNotifRetentionHours] = useState("24");
  const [pendingTtlMinutes, setPendingTtlMinutes] = useState("30");
  const [maxFileSizeMb, setMaxFileSizeMb] = useState("100");
  const [autostart, setAutostart] = useState(false);

  const loadSettings = useCallback(async () => {
    try {
      const [all, autoEnabled] = await Promise.all([
        tauriApi.getAllSettings(),
        isAutostartEnabled().catch(() => false)
      ]);
      setSaveDirectory(getVal(all, "save_directory", ""));
      setOrganizeByDate(getVal(all, "organize_by_date", "false") === "true");
      setAutoCopyClipboard(
        getVal(all, "auto_copy_clipboard", "true") === "true"
      );
      setPrivacyMode(getVal(all, "privacy_mode", "false") === "true");
      setAutoDndFullscreen(
        getVal(all, "auto_dnd_fullscreen", "true") === "true"
      );
      setNotifRetentionHours(getVal(all, "notif_retention_hours", "24"));
      setPendingTtlMinutes(getVal(all, "pending_download_ttl_minutes", "30"));
      setMaxFileSizeMb(getVal(all, "max_file_size_mb", "100"));
      setAutostart(autoEnabled);
    } catch (err) {
      onNotify("error", `Không thể tải cài đặt: ${String(err)}`);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadSettings();
  }, [loadSettings]);

  const updateKey = async (key: string, value: string) => {
    try {
      await tauriApi.updateSetting(key, value);
    } catch (err) {
      onNotify("error", `Lưu cài đặt '${key}' thất bại: ${String(err)}`);
    }
  };

  const handleBrowseDir = async () => {
    try {
      const dir = await open({ directory: true, multiple: false });
      if (typeof dir === "string" && dir.trim()) {
        setSaveDirectory(dir);
        await updateKey("save_directory", dir);
        onNotify("success", "Đã cập nhật thư mục lưu ảnh.");
      }
    } catch (err) {
      onNotify("error", `Không thể chọn thư mục: ${String(err)}`);
    }
  };

  const handleToggleAutostart = async (next: boolean) => {
    try {
      if (next) {
        await enableAutostart();
      } else {
        await disableAutostart();
      }
      setAutostart(next);
      onNotify(
        "success",
        next
          ? "Đã bật tự khởi động cùng Windows."
          : "Đã tắt tự khởi động cùng Windows."
      );
    } catch (err) {
      onNotify("error", `Cập nhật Autostart thất bại: ${String(err)}`);
    }
  };

  const handleSaveNumeric = async () => {
    await Promise.all([
      updateKey("notif_retention_hours", notifRetentionHours),
      updateKey("pending_download_ttl_minutes", pendingTtlMinutes),
      updateKey("max_file_size_mb", maxFileSizeMb)
    ]);
    onNotify("success", "Đã lưu các thông số lưu trữ & hàng đợi.");
  };

  return (
    <div className="space-y-6 max-w-2xl">
      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5 space-y-4">
        <h2 className="text-base font-semibold text-white">
          Thư mục &amp; Truyền tệp
        </h2>

        <div>
          <label className="block text-xs text-slate-400 mb-1.5">
            Thư mục lưu ảnh mặc định (để trống = Pictures\AirBridge)
          </label>
          <div className="flex gap-2">
            <input
              type="text"
              readOnly
              value={saveDirectory || "%USERPROFILE%\\Pictures\\AirBridge"}
              className="flex-1 rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-xs font-mono text-slate-200"
            />
            <button
              type="button"
              onClick={() => void handleBrowseDir()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-2 text-xs font-medium text-white hover:bg-slate-700"
            >
              <FolderOpen className="h-4 w-4" />
              <span>Chọn thư mục</span>
            </button>
          </div>
        </div>

        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Tự phân thư mục theo ngày (YYYY-MM-DD)</span>
          <input
            type="checkbox"
            checked={organizeByDate}
            onChange={(e) => {
              const next = e.target.checked;
              setOrganizeByDate(next);
              void updateKey("organize_by_date", String(next));
            }}
            className="h-4 w-4 accent-sky-500"
          />
        </label>

        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Tự động copy đơn ảnh nhận được vào Clipboard</span>
          <input
            type="checkbox"
            checked={autoCopyClipboard}
            onChange={(e) => {
              const next = e.target.checked;
              setAutoCopyClipboard(next);
              void updateKey("auto_copy_clipboard", String(next));
            }}
            className="h-4 w-4 accent-sky-500"
          />
        </label>
      </section>

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5 space-y-4">
        <h2 className="text-base font-semibold text-white">
          Thông báo &amp; Hệ thống
        </h2>

        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Chế độ riêng tư (ẩn nội dung tin nhắn trên Toast &amp; UI)</span>
          <input
            type="checkbox"
            checked={privacyMode}
            onChange={(e) => {
              const next = e.target.checked;
              setPrivacyMode(next);
              void updateKey("privacy_mode", String(next));
            }}
            className="h-4 w-4 accent-sky-500"
          />
        </label>

        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Tự động bật DND khi ứng dụng chạy toàn màn hình</span>
          <input
            type="checkbox"
            checked={autoDndFullscreen}
            onChange={(e) => {
              const next = e.target.checked;
              setAutoDndFullscreen(next);
              void updateKey("auto_dnd_fullscreen", String(next));
            }}
            className="h-4 w-4 accent-sky-500"
          />
        </label>

        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Tự khởi động cùng Windows</span>
          <input
            type="checkbox"
            checked={autostart}
            onChange={(e) => void handleToggleAutostart(e.target.checked)}
            className="h-4 w-4 accent-sky-500"
          />
        </label>
      </section>

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-5 space-y-4">
        <h2 className="text-base font-semibold text-white">
          Giới hạn &amp; Thời hạn lưu trữ
        </h2>

        <div className="grid grid-cols-1 sm:grid-cols-3 gap-3 text-xs">
          <div>
            <label className="block text-slate-400 mb-1">
              Lưu giữ thông báo (giờ)
            </label>
            <input
              type="number"
              min={1}
              value={notifRetentionHours}
              onChange={(e) => setNotifRetentionHours(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-white"
            />
          </div>
          <div>
            <label className="block text-slate-400 mb-1">
              Hàng đợi tải iPhone (phút)
            </label>
            <input
              type="number"
              min={1}
              value={pendingTtlMinutes}
              onChange={(e) => setPendingTtlMinutes(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-white"
            />
          </div>
          <div>
            <label className="block text-slate-400 mb-1">
              Dung lượng tối đa/tệp (MB)
            </label>
            <input
              type="number"
              min={1}
              value={maxFileSizeMb}
              onChange={(e) => setMaxFileSizeMb(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-white"
            />
          </div>
        </div>

        <button
          type="button"
          onClick={() => void handleSaveNumeric()}
          className="inline-flex items-center gap-2 rounded-xl bg-sky-600 px-4 py-2 text-sm font-semibold text-white hover:bg-sky-500"
        >
          <Save className="h-4 w-4" />
          <span>Lưu thông số</span>
        </button>
      </section>
    </div>
  );
}
