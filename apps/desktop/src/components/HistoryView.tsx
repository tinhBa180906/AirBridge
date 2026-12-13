import { useCallback, useEffect, useState } from "react";
import {
  ArrowDownLeft,
  ArrowUpRight,
  ClipboardCopy,
  FolderSearch,
  RefreshCw,
  XCircle
} from "lucide-react";
import { tauriApi, type TransferHistoryItem } from "../services/tauriApi";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatTime(iso: string): string {
  const dt = new Date(iso);
  return Number.isNaN(dt.getTime()) ? iso : dt.toLocaleString("vi-VN");
}

interface HistoryViewProps {
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export function HistoryView({ onNotify }: HistoryViewProps) {
  const [items, setItems] = useState<TransferHistoryItem[]>([]);
  const [loading, setLoading] = useState(true);

  const loadHistory = useCallback(async () => {
    setLoading(true);
    try {
      const data = await tauriApi.getTransferHistory(50, 0);
      setItems(data);
    } catch (err) {
      onNotify("error", `Không thể tải lịch sử truyền: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    void loadHistory();
    let unlisten: (() => void) | undefined;
    void tauriApi
      .onTransferCompleted(() => {
        void loadHistory();
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [loadHistory]);

  const handleOpenFolder = async (fileId: string) => {
    try {
      await tauriApi.openFileInExplorer(fileId);
    } catch (err) {
      onNotify("error", `Không thể mở Explorer: ${String(err)}`);
    }
  };

  const handleCopyClipboard = async (fileId: string) => {
    try {
      const copied = await tauriApi.copyHistoryImageToClipboard(fileId);
      if (copied) {
        onNotify("success", "Đã copy ảnh vào Windows Clipboard.");
      } else {
        onNotify(
          "info",
          "Định dạng ảnh này chưa hỗ trợ copy Clipboard (hoặc thiếu HEIF codec)."
        );
      }
    } catch (err) {
      onNotify("error", `Copy Clipboard thất bại: ${String(err)}`);
    }
  };

  const handleCancelPending = async (sessionId: string) => {
    try {
      await tauriApi.cancelTransfer(sessionId);
      onNotify("info", "Đã hủy hàng đợi tải về.");
      await loadHistory();
    } catch (err) {
      onNotify("error", `Hủy thất bại: ${String(err)}`);
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold text-white">Lịch sử truyền tệp</h2>
        <button
          type="button"
          onClick={() => void loadHistory()}
          className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
          <span>Làm mới</span>
        </button>
      </div>

      {items.length === 0 ? (
        <div className="rounded-xl border border-slate-800 bg-slate-900/50 p-8 text-center text-sm text-slate-400">
          {loading ? "Đang tải..." : "Chưa có lịch sử truyền tệp nào."}
        </div>
      ) : (
        <div className="space-y-3">
          {items.map(({ session, files }) => {
            const isInbound = session.direction === "PHONE_TO_PC";
            return (
              <div
                key={session.session_id}
                className="rounded-xl border border-slate-800 bg-slate-900/60 p-4"
              >
                <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-800 pb-2.5">
                  <div className="flex items-center gap-2 text-sm font-semibold text-white">
                    {isInbound ? (
                      <ArrowDownLeft className="h-4 w-4 text-emerald-400" />
                    ) : (
                      <ArrowUpRight className="h-4 w-4 text-sky-400" />
                    )}
                    <span>
                      {isInbound ? "iPhone → Laptop" : "Laptop → iPhone"}
                    </span>
                    <span className="rounded-full bg-slate-800 px-2 py-0.5 text-xs font-normal text-slate-300">
                      {session.status}
                    </span>
                  </div>
                  <div className="flex items-center gap-3 text-xs text-slate-400">
                    <span>
                      {session.total_files} tệp • {formatBytes(session.total_bytes)}
                    </span>
                    <span>{formatTime(session.created_at)}</span>
                    {session.status === "PENDING_DOWNLOAD" && (
                      <button
                        type="button"
                        onClick={() => void handleCancelPending(session.session_id)}
                        className="inline-flex items-center gap-1 rounded-md border border-red-800/70 bg-red-950/50 px-2 py-1 text-red-200 hover:bg-red-900/60"
                      >
                        <XCircle className="h-3 w-3" />
                        <span>Hủy chờ tải</span>
                      </button>
                    )}
                  </div>
                </div>

                <div className="mt-2.5 space-y-2">
                  {files.map((file) => (
                    <div
                      key={file.file_id}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-slate-950/60 px-3 py-2 text-xs"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="truncate font-medium text-slate-200">
                          {file.original_name}
                        </div>
                        <div className="text-slate-400">
                          {formatBytes(file.file_size_bytes)} • {file.status}
                          {file.copied_to_clipboard ? " • Đã copy Clipboard" : ""}
                        </div>
                      </div>

                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => void handleOpenFolder(file.file_id)}
                          className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 text-slate-200 hover:bg-slate-700"
                        >
                          <FolderSearch className="h-3.5 w-3.5" />
                          <span>Mở thư mục</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleCopyClipboard(file.file_id)}
                          className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-800 px-2.5 py-1 text-slate-200 hover:bg-slate-700"
                        >
                          <ClipboardCopy className="h-3.5 w-3.5" />
                          <span>Copy lại Clipboard</span>
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
