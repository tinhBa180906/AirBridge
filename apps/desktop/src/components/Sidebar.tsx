import {
  Bell,
  History,
  Send,
  Settings,
  Smartphone,
  Wrench,
  type LucideIcon
} from "lucide-react";

export type DashboardTab =
  | "transfer"
  | "history"
  | "notifications"
  | "devices"
  | "settings"
  | "setup";

interface NavItem {
  id: DashboardTab;
  label: string;
  icon: LucideIcon;
}

const NAV_ITEMS: NavItem[] = [
  { id: "transfer", label: "Truyền Ảnh", icon: Send },
  { id: "history", label: "Lịch sử", icon: History },
  { id: "notifications", label: "Thông báo & Bộ lọc", icon: Bell },
  { id: "devices", label: "Thiết bị & QR", icon: Smartphone },
  { id: "setup", label: "Hướng dẫn & Chẩn đoán", icon: Wrench },
  { id: "settings", label: "Cài đặt", icon: Settings }
];

interface SidebarProps {
  activeTab: DashboardTab;
  onSelectTab: (tab: DashboardTab) => void;
  extraItems?: NavItem[];
}

export function Sidebar({
  activeTab,
  onSelectTab,
  extraItems = []
}: SidebarProps) {
  const items = [...NAV_ITEMS, ...extraItems];

  return (
    <aside className="w-56 shrink-0 border-r border-slate-800 bg-slate-900/60 p-4 flex flex-col">
      <div className="mb-6 px-2">
        <div className="text-lg font-bold tracking-tight text-white">
          AirBridge
        </div>
        <div className="text-xs text-slate-400">Local LAN &amp; iOS ANCS</div>
      </div>

      <nav className="space-y-1 flex-1" aria-label="Điều hướng chính">
        {items.map((item) => {
          const Icon = item.icon;
          const isActive = activeTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelectTab(item.id)}
              className={`flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-sm font-medium transition-colors ${
                isActive
                  ? "bg-sky-600 text-white shadow-sm"
                  : "text-slate-300 hover:bg-slate-800/80 hover:text-white"
              }`}
            >
              <Icon className="h-4 w-4 shrink-0" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>

      <div className="mt-4 rounded-xl border border-slate-800 bg-slate-950/60 p-3 text-xs text-slate-400">
        Zero-Cloud • RAM &le; 25 MB khi đóng cửa sổ
      </div>
    </aside>
  );
}
