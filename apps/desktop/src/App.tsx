import { useEffect, useState } from "react";
import {
  tauriApi,
  type BleConnectionStatus,
  type NetworkDiagnostics
} from "./services/tauriApi";

export function App() {
  const [bleStatus, setBleStatus] = useState<BleConnectionStatus>({
    state: "DISCONNECTED"
  });
  const [diag, setDiag] = useState<NetworkDiagnostics | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let unlistenBle: (() => void) | undefined;

    void tauriApi
      .getBleStatus()
      .then(setBleStatus)
      .catch((e: unknown) => setError(String(e)));

    void tauriApi
      .runNetworkDiagnostics()
      .then(setDiag)
      .catch((e: unknown) => setError(String(e)));

    void tauriApi
      .onBleStatusChanged((status) => setBleStatus(status))
      .then((fn) => {
        unlistenBle = fn;
      });

    return () => {
      unlistenBle?.();
    };
  }, []);

  return (
    <main className="min-h-screen p-6 max-w-2xl mx-auto">
      <h1 className="text-2xl font-bold tracking-tight mb-4">
        AirBridge Desktop
      </h1>
      {error && (
        <div className="mb-4 rounded-lg border border-red-700 bg-red-950/60 p-3 text-sm text-red-200">
          {error}
        </div>
      )}
      <section className="rounded-xl border border-slate-800 bg-slate-900 p-4 space-y-2 text-sm">
        <div>
          <span className="text-slate-400">BLE Status: </span>
          <span className="font-mono font-semibold">{bleStatus.state}</span>
        </div>
        {diag && (
          <>
            <div>
              <span className="text-slate-400">LAN Server: </span>
              <span className="font-mono">{diag.server_url}</span>
            </div>
            <div>
              <span className="text-slate-400">mDNS Active: </span>
              <span>{diag.mdns_active ? "Yes" : "No"}</span>
            </div>
          </>
        )}
      </section>
    </main>
  );
}
