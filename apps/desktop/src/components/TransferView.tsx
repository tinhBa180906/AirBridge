import { useCallback, useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { Clipboard, FolderOpen, UploadCloud, XCircle } from "lucide-react";
import {
  tauriApi,
  type TransferProgressEvent,
  type TransferSession
} from "../services/tauriApi";

const ALLOWED_IMAGE_EXTENSIONS = [
  "heic",
  "heif",
  "jpg",
  "jpeg",
  "png",
  "webp",
  "gif",
  "dng",
  "raw"
];

function isSupportedImagePath(filePath: string): boolean {
  const dot = filePath.lastIndexOf(".");
  if (dot < 0) return false;
  const ext = filePath.slice(dot + 1).toLowerCase();
  return ALLOWED_IMAGE_EXTENSIONS.includes(ext);
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

interface TransferViewProps {
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export function TransferView({ onNotify }: TransferViewProps) {
  const [isDragging, setIsDragging] = useState(false);
  const [sending, setSending] = useState(false);
  const [activeSessions, setActiveSessions] = useState<TransferSession[]>([]);
  const [progress, setProgress] = useState<TransferProgressEvent | null>(null);

  const loadActiveSessions = useCallback(async () => {
    try {
      const history = await tauriApi.getTransferHistory(20, 0);
      const active = history
        .map((item) => item.session)
        .filter(
          (s) => s.status === "IN_PROGRESS" || s.status === "PENDING_DOWNLOAD"
        );
      setActiveSessions(active);
    } catch {
      // Non-fatal on initial load
    }
  }, []);

  const handleSendPaths = useCallback(
    async (paths: string[]) => {
      const valid = paths.filter(isSupportedImagePath);
      if (valid.length === 0) {
        onNotify(
          "error",
          "Không có tệp ảnh hợp lệ (hỗ trợ HEIC, JPG, PNG, WebP, GIF, DNG, RAW)."
        );
        return;
      }
      setSending(true);
      try {
        const session = await tauriApi.sendFilesToPhone(valid);
        onNotify(
          "success",
          `Đã đưa ${session.total_files} ảnh vào hàng đợi tải về iPhone.`
        );
        await loadActiveSessions();
      } catch (err) {
        onNotify("error", `Gửi ảnh thất bại: ${String(err)}`);
      } finally {
        setSending(false);
      }
    },
    [loadActiveSessions, onNotify]
  );

  useEffect(() => {
    void loadActiveSessions();

    let unlistenDrag: (() => void) | undefined;
    let unlistenProg: (() => void) | undefined;
    let unlistenDone: (() => void) | undefined;

    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "enter" || event.payload.type === "over") {
          setIsDragging(true);
        } else if (event.payload.type === "leave") {
          setIsDragging(false);
        } else if (event.payload.type === "drop") {
          setIsDragging(false);
          void handleSendPaths(event.payload.paths);
        }
      })
      .then((fn) => {
        unlistenDrag = fn;
      });

    void tauriApi
      .onTransferProgress((ev) => {
        setProgress(ev);
      })
      .then((fn) => {
        unlistenProg = fn;
      });

    void tauriApi
      .onTransferCompleted(() => {
        setProgress(null);
        void loadActiveSessions();
      })
      .then((fn) => {
        unlistenDone = fn;
      });

    return () => {
      unlistenDrag?.();
      unlistenProg?.();
      unlistenDone?.();
    };
  }, [handleSendPaths, loadActiveSessions]);

  const handlePickFiles = async () => {
    try {
      const selected = await open({
        multiple: true,
        filters: [
          {
            name: "Images",
            extensions: ALLOWED_IMAGE_EXTENSIONS
          }
        ]
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      await handleSendPaths(paths);
    } catch (err) {
      onNotify("error", `Không thể mở hộp thoại chọn tệp: ${String(err)}`);
    }
  };

  const handleSendClipboard = async () => {
    setSending(true);
    try {
      const session = await tauriApi.sendClipboardImageToPhone();
      onNotify(
        "success",
        `Đã gửi ảnh từ Clipboard sang hàng đợi iPhone (${formatBytes(session.total_bytes)}).`
      );
      await loadActiveSessions();
    } catch (err) {
      onNotify("error", `Gửi Clipboard thất bại: ${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  const handleCancel = async (sessionId: string) => {
    try {
      await tauriApi.cancelTransfer(sessionId);
      onNotify("info", "Đã hủy phiên truyền đang chờ.");
      await loadActiveSessions();
    } catch (err) {
      onNotify("error", `Hủy phiên thất bại: ${String(err)}`);
    }
  };

  const pct =
    progress && progress.total_bytes > 0
      ? Math.min(
          100,
          Math.round((progress.bytes_transferred / progress.total_bytes) * 100)
        )
      : 0;

  return (
    <div className="space-y-6">
      <section
        className={`rounded-2xl border-2 border-dashed p-10 text-center transition-colors ${
          isDragging
            ? "border-sky-400 bg-sky-950/40"
            : "border-slate-700 bg-slate-900/50"
        }`}
      >
        <UploadCloud className="mx-auto mb-3 h-10 w-10 text-sky-400" />
        <h2 className="text-lg font-semibold text-white">
          Kéo &amp; thả ảnh vào đây để gửi sang iPhone
        </h2>
        <p className="mt-1 text-sm text-slate-400">
          Hỗ trợ HEIC, JPG, PNG, WebP, GIF, DNG, RAW — giữ nguyên chất lượng gốc.
        </p>

        <div className="mt-6 flex flex-wrap items-center justify-center gap-3">
          <button
            type="button"
            disabled={sending}
            onClick={() => void handlePickFiles()}
            className="inline-flex items-center gap-2 rounded-xl bg-sky-600 px-4 py-2.5 text-sm font-semibold text-white hover:bg-sky-500 disabled:opacity-50"
          >
            <FolderOpen className="h-4 w-4" />
            <span>Chọn ảnh từ máy tính</span>
          </button>

          <button
            type="button"
            disabled={sending}
            onClick={() => void handleSendClipboard()}
            className="inline-flex items-center gap-2 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2.5 text-sm font-semibold text-slate-100 hover:bg-slate-700 disabled:opacity-50"
          >
            <Clipboard className="h-4 w-4" />
            <span>Gửi ảnh từ Clipboard (Ctrl+Shift+Alt+V)</span>
          </button>
        </div>
      </section>

      {progress && (
        <section className="rounded-xl border border-slate-800 bg-slate-900 p-4">
          <div className="mb-2 flex items-center justify-between text-sm">
            <span className="font-medium text-white truncate">
              Đang truyền: {progress.file_name}
            </span>
            <span className="font-mono text-sky-400">{pct}%</span>
          </div>
          <div className="h-2 w-full overflow-hidden rounded-full bg-slate-800">
            <div
              className="h-full bg-sky-500 transition-all"
              style={{ width: `${pct}%` }}
            />
          </div>
        </section>
      )}

      <section className="rounded-xl border border-slate-800 bg-slate-900/60 p-4">
        <h3 className="mb-3 text-sm font-semibold text-slate-200">
          Phiên đang hoạt động / Chờ iPhone tải ({activeSessions.length})
        </h3>
        {activeSessions.length === 0 ? (
          <p className="text-sm text-slate-400">
            Chưa có phiên truyền nào đang chờ.
          </p>
        ) : (
          <div className="space-y-2">
            {activeSessions.map((session) => (
              <div
                key={session.session_id}
                className="flex items-center justify-between gap-3 rounded-lg border border-slate-800 bg-slate-950/60 px-3.5 py-2.5 text-sm"
              >
                <div>
                  <div className="font-medium text-slate-100">
                    {session.direction === "PC_TO_PHONE"
                      ? "Laptop → iPhone"
                      : "iPhone → Laptop"}{" "}
                    • {session.total_files} tệp ({formatBytes(session.total_bytes)})
                  </div>
                  <div className="text-xs text-slate-400">
                    Trạng thái: {session.status}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void handleCancel(session.session_id)}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-red-800/70 bg-red-950/60 px-3 py-1.5 text-xs font-medium text-red-200 hover:bg-red-900/60"
                >
                  <XCircle className="h-3.5 w-3.5" />
                  <span>Hủy</span>
                </button>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
