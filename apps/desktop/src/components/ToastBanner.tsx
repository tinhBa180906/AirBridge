import { CheckCircle2, AlertCircle, Info, X } from "lucide-react";

export interface BannerMessage {
  id: number;
  kind: "success" | "error" | "info";
  text: string;
}

interface ToastBannerProps {
  banner: BannerMessage | null;
  onDismiss: () => void;
}

export function ToastBanner({ banner, onDismiss }: ToastBannerProps) {
  if (!banner) return null;

  const styles =
    banner.kind === "error"
      ? "border-red-700/80 bg-red-950/80 text-red-200"
      : banner.kind === "success"
        ? "border-emerald-700/80 bg-emerald-950/80 text-emerald-200"
        : "border-sky-700/80 bg-sky-950/80 text-sky-200";

  const Icon =
    banner.kind === "error"
      ? AlertCircle
      : banner.kind === "success"
        ? CheckCircle2
        : Info;

  return (
    <div
      role="status"
      className={`mb-4 flex items-center justify-between gap-3 rounded-xl border px-4 py-3 text-sm ${styles}`}
    >
      <div className="flex items-center gap-2.5">
        <Icon className="h-4 w-4 shrink-0" />
        <span>{banner.text}</span>
      </div>
      <button
        type="button"
        onClick={onDismiss}
        className="rounded-lg p-1 opacity-75 hover:opacity-100"
        aria-label="Đóng thông báo"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
