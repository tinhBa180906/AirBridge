import { useCallback, useEffect, useState } from "react";
import { Sidebar, type DashboardTab } from "./components/Sidebar";
import { StatusHeader } from "./components/StatusHeader";
import { ToastBanner, type BannerMessage } from "./components/ToastBanner";
import { TransferView } from "./components/TransferView";
import { HistoryView } from "./components/HistoryView";
import { NotificationsView } from "./components/NotificationsView";
import { DevicesView } from "./components/DevicesView";
import { SettingsView } from "./components/SettingsView";
import { SetupDiagnosticsView } from "./components/SetupDiagnosticsView";
import {
  tauriApi,
  type BleConnectionStatus,
  type NetworkDiagnostics
} from "./services/tauriApi";

export function App() {
  const [activeTab, setActiveTab] = useState<DashboardTab>("transfer");
  const [bleStatus, setBleStatus] = useState<BleConnectionStatus>({
    state: "DISCONNECTED"
  });
  const [diagnostics, setDiagnostics] = useState<NetworkDiagnostics | null>(null);
  const [dndEnabled, setDndEnabled] = useState(false);
  const [reconnectingBle, setReconnectingBle] = useState(false);
  const [banner, setBanner] = useState<BannerMessage | null>(null);

  const notify = useCallback(
    (kind: "success" | "error" | "info", text: string) => {
      setBanner({ id: Date.now(), kind, text });
    },
    []
  );

  useEffect(() => {
    let unlistenBle: (() => void) | undefined;

    void tauriApi
      .getBleStatus()
      .then(setBleStatus)
      .catch(() => {});

    void tauriApi
      .runNetworkDiagnostics()
      .then(setDiagnostics)
      .catch(() => {});

    void tauriApi
      .getAllSettings()
      .then((settings) => {
        const dnd = settings.find((s) => s.setting_key === "dnd_enabled");
        setDndEnabled(dnd?.setting_value.toLowerCase() === "true");
      })
      .catch(() => {});

    void tauriApi
      .onBleStatusChanged((status) => setBleStatus(status))
      .then((fn) => {
        unlistenBle = fn;
      });

    return () => {
      unlistenBle?.();
    };
  }, []);

  const handleReconnectBle = async () => {
    setReconnectingBle(true);
    try {
      await tauriApi.triggerBleReconnect();
      notify("info", "Đang kết nối lại BLE ANCS với iPhone...");
    } catch (err) {
      notify("error", `Kết nối lại BLE thất bại: ${String(err)}`);
    } finally {
      setReconnectingBle(false);
    }
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-slate-950 text-slate-100">
      <Sidebar activeTab={activeTab} onSelectTab={setActiveTab} />

      <div className="flex flex-1 flex-col min-w-0">
        <StatusHeader
          bleStatus={bleStatus}
          diagnostics={diagnostics}
          dndEnabled={dndEnabled}
          reconnectingBle={reconnectingBle}
          onReconnectBle={() => void handleReconnectBle()}
        />

        <main className="flex-1 overflow-y-auto p-6">
          <ToastBanner banner={banner} onDismiss={() => setBanner(null)} />

          {activeTab === "transfer" && <TransferView onNotify={notify} />}
          {activeTab === "history" && <HistoryView onNotify={notify} />}
          {activeTab === "notifications" && (
            <NotificationsView
              dndEnabled={dndEnabled}
              onDndChanged={setDndEnabled}
              onNotify={notify}
            />
          )}
          {activeTab === "devices" && <DevicesView onNotify={notify} />}
          {activeTab === "setup" && (
            <SetupDiagnosticsView
              onNavigateDevices={() => setActiveTab("devices")}
              onNotify={notify}
            />
          )}
          {activeTab === "settings" && <SettingsView onNotify={notify} />}
        </main>
      </div>
    </div>
  );
}
