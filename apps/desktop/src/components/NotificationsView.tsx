import { useCallback, useEffect, useState } from "react";
import {
  BellOff,
  BellRing,
  Check,
  EyeOff,
  KeyRound,
  ShieldAlert,
  Volume2,
  VolumeX
} from "lucide-react";
import {
  tauriApi,
  type FilterAction,
  type NotificationLog,
  type NotificationRule
} from "../services/tauriApi";

interface NotificationsViewProps {
  dndEnabled: boolean;
  onDndChanged: (enabled: boolean) => void;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export function NotificationsView({
  dndEnabled,
  onDndChanged,
  onNotify
}: NotificationsViewProps) {
  const [logs, setLogs] = useState<NotificationLog[]>([]);
  const [rules, setRules] = useState<NotificationRule[]>([]);
  const [filterMode, setFilterMode] = useState<"BLACKLIST" | "WHITELIST">(
    "BLACKLIST"
  );
  const [privacyMode, setPrivacyMode] = useState(false);

  const loadAll = useCallback(async () => {
    try {
      const [recentLogs, appRules, settings] = await Promise.all([
        tauriApi.getRecentNotifications(50),
        tauriApi.getNotificationRules(),
        tauriApi.getAllSettings()
      ]);
      setLogs(recentLogs);
      setRules(appRules);

      const modeSetting = settings.find((s) => s.setting_key === "filter_mode");
      setFilterMode(
        modeSetting?.setting_value.toUpperCase() === "WHITELIST"
          ? "WHITELIST"
          : "BLACKLIST"
      );

      const privSetting = settings.find(
        (s) => s.setting_key === "privacy_mode"
      );
      setPrivacyMode(privSetting?.setting_value.toLowerCase() === "true");
    } catch (err) {
      onNotify("error", `Không thể tải thông báo: ${String(err)}`);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadAll();
    let unlisten: (() => void) | undefined;
    void tauriApi
      .onNotificationReceived(() => {
        void loadAll();
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [loadAll]);

  const handleSetDnd = async (enabled: boolean, minutes: number | null) => {
    try {
      await tauriApi.setDndMode(enabled, minutes);
      onDndChanged(enabled);
      onNotify(
        "info",
        enabled
          ? minutes
            ? `Đã bật Không làm phiền trong ${minutes} phút.`
            : "Đã bật Không làm phiền."
          : "Đã tắt Không làm phiền."
      );
    } catch (err) {
      onNotify("error", `Cập nhật DND thất bại: ${String(err)}`);
    }
  };

  const handleDismiss = async (ancsUid: number) => {
    try {
      await tauriApi.dismissNotification(ancsUid);
      onNotify("success", "Đã xóa thông báo trên cả PC và iPhone.");
      await loadAll();
    } catch (err) {
      onNotify("error", `Không thể xóa thông báo: ${String(err)}`);
    }
  };

  const handleModeChange = async (nextMode: "BLACKLIST" | "WHITELIST") => {
    try {
      await tauriApi.updateSetting("filter_mode", nextMode);
      setFilterMode(nextMode);
      onNotify("success", `Đã chuyển chế độ lọc sang ${nextMode}.`);
    } catch (err) {
      onNotify("error", `Đổi chế độ lọc thất bại: ${String(err)}`);
    }
  };

  const handleRuleUpdate = async (
    rule: NotificationRule,
    patch: Partial<{
      filter_action: FilterAction;
      hide_content: boolean;
      sound_enabled: boolean;
    }>
  ) => {
    try {
      await tauriApi.upsertNotificationRule({
        device_id: rule.device_id,
        app_bundle_id: rule.app_bundle_id,
        app_display_name: rule.app_display_name,
        filter_action: patch.filter_action ?? rule.filter_action,
        hide_content: patch.hide_content ?? rule.hide_content,
        sound_enabled: patch.sound_enabled ?? rule.sound_enabled
      });
      await loadAll();
    } catch (err) {
      onNotify("error", `Cập nhật quy tắc thất bại: ${String(err)}`);
    }
  };

  const handleSendTestToast = async () => {
    try {
      await tauriApi.sendTestSystemNotification();
      onNotify("success", "Đã gửi thông báo thử nghiệm ra Windows Action Center.");
    } catch (err) {
      onNotify("error", `Gửi thông báo thử nghiệm thất bại: ${String(err)}`);
    }
  };

  return (
    <div className="space-y-6">
      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <BellOff
              className={`h-5 w-5 ${dndEnabled ? "text-amber-400" : "text-slate-400"}`}
            />
            <div>
              <h2 className="text-sm font-semibold text-white">
                Chế độ Không làm phiền (DND)
              </h2>
              <p className="text-xs text-slate-400">
                Khi bật, thông báo vẫn được lưu vào lịch sử nhưng không hiện Toast.
              </p>
            </div>
          </div>

          <div className="flex flex-wrap gap-2 text-xs">
            <button
              type="button"
              onClick={() => void handleSetDnd(false, null)}
              className={`rounded-lg border px-2.5 py-1.5 font-medium ${
                !dndEnabled
                  ? "border-sky-500 bg-sky-600 text-white"
                  : "border-slate-700 bg-slate-800 text-slate-200 hover:bg-slate-700"
              }`}
            >
              Tắt DND
            </button>
            <button
              type="button"
              onClick={() => void handleSetDnd(true, 30)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-slate-200 hover:bg-slate-700"
            >
              Bật 30 phút
            </button>
            <button
              type="button"
              onClick={() => void handleSetDnd(true, 60)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-slate-200 hover:bg-slate-700"
            >
              Bật 1 giờ
            </button>
            <button
              type="button"
              onClick={() => void handleSetDnd(true, 120)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-slate-200 hover:bg-slate-700"
            >
              Bật 2 giờ
            </button>
            <button
              type="button"
              onClick={() => void handleSetDnd(true, null)}
              className="rounded-lg border border-amber-700/70 bg-amber-950/60 px-2.5 py-1.5 text-amber-200 hover:bg-amber-900/60"
            >
              Bật vô thời hạn
            </button>
            <button
              type="button"
              onClick={() => void handleSendTestToast()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-sky-700/70 bg-sky-950/60 px-2.5 py-1.5 font-medium text-sky-200 hover:bg-sky-900/60"
            >
              <BellRing className="h-3.5 w-3.5" />
              Gửi thông báo thử nghiệm
            </button>
          </div>
        </div>
      </section>

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-4">
        <h3 className="mb-3 text-sm font-semibold text-white">
          Trung tâm Thông báo gần đây ({logs.length})
        </h3>
        {logs.length === 0 ? (
          <p className="text-sm text-slate-400">Chưa có thông báo nào từ iPhone.</p>
        ) : (
          <div className="space-y-2 max-h-80 overflow-y-auto pr-1">
            {logs.map((log, idx) => (
              <div
                key={log.log_id ?? `${log.ancs_uid}-${idx}`}
                className="flex items-start justify-between gap-3 rounded-lg border border-slate-800 bg-slate-950/60 p-3 text-xs"
              >
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-semibold text-white">
                      {log.title || log.app_bundle_id}
                    </span>
                    <span className="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[11px] text-slate-400">
                      {log.app_bundle_id}
                    </span>
                    {log.extracted_otp && !privacyMode && (
                      <button
                        type="button"
                        onClick={() => {
                          if (log.extracted_otp) {
                            const otp = log.extracted_otp;
                            void tauriApi
                              .copyTextToClipboard(otp)
                              .then(() =>
                                onNotify("success", `Đã copy OTP ${otp}`)
                              );
                          }
                        }}
                        className="inline-flex items-center gap-1 rounded bg-emerald-950 px-2 py-0.5 font-mono font-semibold text-emerald-300 border border-emerald-700/60"
                      >
                        <KeyRound className="h-3 w-3" />
                        <span>OTP: {log.extracted_otp}</span>
                      </button>
                    )}
                    {log.is_dismissed && (
                      <span className="text-slate-500">(Đã xóa)</span>
                    )}
                  </div>
                  <p className="text-slate-300">
                    {privacyMode
                      ? "Nội dung tin nhắn đã ẩn (Privacy Mode)"
                      : log.message}
                  </p>
                </div>

                {!log.is_dismissed && log.has_negative_action && (
                  <button
                    type="button"
                    onClick={() => void handleDismiss(log.ancs_uid)}
                    className="inline-flex shrink-0 items-center gap-1 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 text-slate-200 hover:bg-slate-700"
                  >
                    <Check className="h-3 w-3" />
                    <span>Dismiss</span>
                  </button>
                )}
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <ShieldAlert className="h-4 w-4 text-sky-400" />
            <h3 className="text-sm font-semibold text-white">
              Bộ lọc Ứng dụng iOS ({rules.length})
            </h3>
          </div>

          <div className="flex items-center gap-2 text-xs">
            <span className="text-slate-400">Chế độ toàn cục:</span>
            <button
              type="button"
              onClick={() => void handleModeChange("BLACKLIST")}
              className={`rounded-md px-2.5 py-1 font-medium ${
                filterMode === "BLACKLIST"
                  ? "bg-sky-600 text-white"
                  : "bg-slate-800 text-slate-300"
              }`}
            >
              BLACKLIST
            </button>
            <button
              type="button"
              onClick={() => void handleModeChange("WHITELIST")}
              className={`rounded-md px-2.5 py-1 font-medium ${
                filterMode === "WHITELIST"
                  ? "bg-sky-600 text-white"
                  : "bg-slate-800 text-slate-300"
              }`}
            >
              WHITELIST
            </button>
          </div>
        </div>

        {rules.length === 0 ? (
          <p className="text-sm text-slate-400">
            Ứng dụng iOS sẽ tự động xuất hiện tại đây khi có thông báo đầu tiên.
          </p>
        ) : (
          <div className="space-y-2">
            {rules.map((rule) => (
              <div
                key={`${rule.device_id}-${rule.app_bundle_id}`}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-950/60 px-3 py-2 text-xs"
              >
                <div>
                  <div className="font-semibold text-white">
                    {rule.app_display_name}
                  </div>
                  <div className="font-mono text-[11px] text-slate-400">
                    {rule.app_bundle_id}
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      void handleRuleUpdate(rule, {
                        filter_action:
                          rule.filter_action === "ALLOW" ? "BLOCK" : "ALLOW"
                      })
                    }
                    className={`rounded-md px-2.5 py-1 font-semibold ${
                      rule.filter_action === "ALLOW"
                        ? "bg-emerald-900/70 text-emerald-200 border border-emerald-700/60"
                        : "bg-red-900/70 text-red-200 border border-red-700/60"
                    }`}
                  >
                    {rule.filter_action}
                  </button>

                  <button
                    type="button"
                    onClick={() =>
                      void handleRuleUpdate(rule, {
                        hide_content: !rule.hide_content
                      })
                    }
                    className={`inline-flex items-center gap-1 rounded-md border px-2.5 py-1 ${
                      rule.hide_content
                        ? "border-amber-700 bg-amber-950/70 text-amber-200"
                        : "border-slate-700 bg-slate-800 text-slate-300"
                    }`}
                  >
                    <EyeOff className="h-3 w-3" />
                    <span>Ẩn nội dung</span>
                  </button>

                  <button
                    type="button"
                    onClick={() =>
                      void handleRuleUpdate(rule, {
                        sound_enabled: !rule.sound_enabled
                      })
                    }
                    className={`inline-flex items-center gap-1 rounded-md border px-2.5 py-1 ${
                      rule.sound_enabled
                        ? "border-sky-700 bg-sky-950/60 text-sky-200"
                        : "border-slate-700 bg-slate-800 text-slate-400"
                    }`}
                  >
                    {rule.sound_enabled ? (
                      <Volume2 className="h-3 w-3" />
                    ) : (
                      <VolumeX className="h-3 w-3" />
                    )}
                    <span>Âm thanh</span>
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
