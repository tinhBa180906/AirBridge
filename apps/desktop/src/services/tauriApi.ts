import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type OsType = "IOS" | "ANDROID";
export type TransferDirection = "PHONE_TO_PC" | "PC_TO_PHONE";
export type TransferSessionStatus =
  | "IN_PROGRESS"
  | "PENDING_DOWNLOAD"
  | "COMPLETED"
  | "PARTIAL"
  | "FAILED"
  | "CANCELLED";
export type MediaFileStatus =
  | "TRANSFERRING"
  | "READY_FOR_DOWNLOAD"
  | "SAVED"
  | "DOWNLOADED"
  | "EXPIRED"
  | "FAILED";
export type FilterAction = "ALLOW" | "BLOCK";
export type SettingDataType = "STRING" | "INTEGER" | "BOOLEAN" | "JSON";

export interface Device {
  device_id: string;
  device_name: string;
  os_type: OsType;
  ble_address: string | null;
  auth_token_hash: string;
  is_active: boolean;
  paired_at: string;
  last_seen_at: string;
}

export interface PairingSessionInfo {
  pin: string;
  expires_at: string;
  server_url: string;
  server_name: string;
}

export interface ShortcutSetupInfo {
  server_url: string;
  mdns_url: string;
  health_url: string;
  upload_url: string;
  portal_url: string;
}

export interface TransferSession {
  session_id: string;
  device_id: string | null;
  direction: TransferDirection;
  total_files: number;
  total_bytes: number;
  status: TransferSessionStatus;
  created_at: string;
  completed_at: string | null;
}

export interface MediaFile {
  file_id: string;
  session_id: string;
  original_name: string;
  stored_path: string;
  mime_type: string;
  file_size_bytes: number;
  sha256_hash: string | null;
  status: MediaFileStatus;
  copied_to_clipboard: boolean;
  is_temp_source: boolean;
  expires_at: string | null;
  created_at: string;
}

export interface TransferHistoryItem {
  session: TransferSession;
  files: MediaFile[];
}

export type BleConnectionStatus =
  | { state: "DISCONNECTED" }
  | { state: "SCANNING" }
  | { state: "CONNECTING" }
  | { state: "CONNECTED"; detail: { device_name: string; ble_address: string } }
  | { state: "MISSING_SHARE_NOTIFICATIONS_PERMISSION" }
  | { state: "ERROR"; detail: string };

export interface NotificationRule {
  rule_id: number | null;
  device_id: string;
  app_bundle_id: string;
  app_display_name: string;
  filter_action: FilterAction;
  hide_content: boolean;
  sound_enabled: boolean;
  updated_at: string;
}

export interface UpsertNotificationRuleInput {
  device_id: string;
  app_bundle_id: string;
  app_display_name: string;
  filter_action: FilterAction;
  hide_content: boolean;
  sound_enabled: boolean;
}

export interface NotificationLog {
  log_id: number | null;
  device_id: string;
  ancs_uid: number;
  category_id: number;
  app_bundle_id: string;
  title: string;
  subtitle: string;
  message: string;
  extracted_otp: string | null;
  has_negative_action: boolean;
  is_dismissed: boolean;
  received_at: string;
}

export interface AppSetting {
  setting_key: string;
  setting_value: string;
  data_type: SettingDataType;
  updated_at: string;
}

export interface NetworkDiagnostics {
  lan_ip: string;
  port: number;
  server_url: string;
  mdns_active: boolean;
  ble_status: BleConnectionStatus;
  firewall_hint: string;
  heif_wic_available: boolean;
}

export interface TransferProgressEvent {
  session_id: string;
  file_name: string;
  bytes_transferred: number;
  total_bytes: number;
}

export const tauriApi = {
  // Pairing
  startPairingSession: (): Promise<PairingSessionInfo> =>
    invoke("start_pairing_session"),
  getPairedDevices: (): Promise<Device[]> => invoke("get_paired_devices"),
  revokeDevice: (deviceId: string): Promise<void> =>
    invoke("revoke_device", { deviceId }),
  getShortcutSetupInfo: (): Promise<ShortcutSetupInfo> =>
    invoke("get_shortcut_setup_info"),

  // Transfer
  sendFilesToPhone: (paths: string[]): Promise<TransferSession> =>
    invoke("send_files_to_phone", { paths }),
  sendClipboardImageToPhone: (): Promise<TransferSession> =>
    invoke("send_clipboard_image_to_phone"),
  cancelTransfer: (sessionId: string): Promise<void> =>
    invoke("cancel_transfer", { sessionId }),
  getTransferHistory: (
    limit: number,
    offset: number
  ): Promise<TransferHistoryItem[]> =>
    invoke("get_transfer_history", { limit, offset }),
  openFileInExplorer: (fileId: string): Promise<void> =>
    invoke("open_file_in_explorer", { fileId }),
  copyHistoryImageToClipboard: (fileId: string): Promise<boolean> =>
    invoke("copy_history_image_to_clipboard", { fileId }),

  // BLE & Notifications
  getBleStatus: (): Promise<BleConnectionStatus> => invoke("get_ble_status"),
  triggerBleReconnect: (): Promise<void> => invoke("trigger_ble_reconnect"),
  getNotificationRules: (deviceId?: string | null): Promise<NotificationRule[]> =>
    invoke("get_notification_rules", { deviceId: deviceId ?? null }),
  upsertNotificationRule: (
    input: UpsertNotificationRuleInput
  ): Promise<number> => invoke("upsert_notification_rule", { input }),
  getRecentNotifications: (limit: number): Promise<NotificationLog[]> =>
    invoke("get_recent_notifications", { limit }),
  dismissNotification: (ancsUid: number): Promise<void> =>
    invoke("dismiss_notification", { ancsUid }),
  setDndMode: (
    enabled: boolean,
    durationMinutes?: number | null
  ): Promise<void> =>
    invoke("set_dnd_mode", {
      enabled,
      durationMinutes: durationMinutes ?? null
    }),

  // Settings & Diagnostics
  getAllSettings: (): Promise<AppSetting[]> => invoke("get_all_settings"),
  updateSetting: (key: string, value: string): Promise<void> =>
    invoke("update_setting", { key, value }),
  runNetworkDiagnostics: (): Promise<NetworkDiagnostics> =>
    invoke("run_network_diagnostics"),
  copyTextToClipboard: async (text: string): Promise<void> => {
    try {
      await invoke("copy_text_to_clipboard", { text });
    } catch {
      await navigator.clipboard.writeText(text);
    }
  },
  sendTestSystemNotification: (): Promise<void> =>
    invoke("send_test_system_notification"),

  // Events
  onTransferProgress: (
    cb: (ev: TransferProgressEvent) => void
  ): Promise<UnlistenFn> =>
    listen<TransferProgressEvent>("event://transfer-progress", (e) =>
      cb(e.payload)
    ),
  onTransferCompleted: (
    cb: (ev: TransferSession) => void
  ): Promise<UnlistenFn> =>
    listen<TransferSession>("event://transfer-completed", (e) => cb(e.payload)),
  onBleStatusChanged: (
    cb: (ev: BleConnectionStatus) => void
  ): Promise<UnlistenFn> =>
    listen<BleConnectionStatus>("event://ble-status-changed", (e) =>
      cb(e.payload)
    ),
  onNotificationReceived: (
    cb: (ev: { log_id: number | null; extracted_otp: string | null }) => void
  ): Promise<UnlistenFn> =>
    listen<{ log_id: number | null; extracted_otp: string | null }>(
      "event://notification-received",
      (e) => cb(e.payload)
    ),
  onDevicePaired: (cb: (ev: Device) => void): Promise<UnlistenFn> =>
    listen<Device>("event://device-paired", (e) => cb(e.payload))
};
