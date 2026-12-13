import "./styles.css";
import {
  ackDownloadedFile,
  fetchAuthenticatedBlob,
  fetchPendingFiles,
  pairDevice,
  PendingFileItem,
  UnauthorizedError,
  uploadFilesWithProgress,
  UploadHandle
} from "./api";

const TOKEN_KEY = "airbridge_auth_token";
const SERVER_KEY = "airbridge_server_name";

type ActiveTab = "receive" | "send";

let activeTab: ActiveTab = "receive";
let pendingFiles: PendingFileItem[] = [];
let activeUpload: UploadHandle | null = null;
let ws: WebSocket | null = null;
let thumbObjectUrls: string[] = [];

const rootEl = document.getElementById("app");

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function getToken(): string | null {
  return localStorage.getItem(TOKEN_KEY);
}

function clearAuth(reason?: string): void {
  localStorage.removeItem(TOKEN_KEY);
  localStorage.removeItem(SERVER_KEY);
  if (ws) {
    ws.close();
    ws = null;
  }
  revokeThumbUrls();
  renderPairing(reason);
}

function revokeThumbUrls(): void {
  for (const url of thumbObjectUrls) {
    URL.revokeObjectURL(url);
  }
  thumbObjectUrls = [];
}

function extractInitialPin(): string {
  const params = new URLSearchParams(window.location.search);
  const pin = params.get("pin") ?? "";
  if (pin) {
    window.history.replaceState({}, "", window.location.pathname);
  }
  return pin;
}

function renderPairing(statusMessage?: string): void {
  if (!rootEl) return;
  const initialPin = extractInitialPin();

  rootEl.innerHTML = `
    <div class="container">
      <div class="header">
        <div class="brand">
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M12 3v12m0-12-4 4m4-4 4 4M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/>
          </svg>
          <span>AirBridge</span>
        </div>
        <span class="badge">Local LAN</span>
      </div>
      <div class="card">
        <h2 style="margin-top:0">Ghép nối thiết bị / Pair Device</h2>
        <div class="field">
          <label for="pin-input">Mã PIN (8 ký tự)</label>
          <input id="pin-input" type="text" maxlength="12" autocomplete="off" value="${initialPin}" placeholder="Nhập PIN từ PC" />
        </div>
        <div class="field">
          <label for="name-input">Tên thiết bị / Device Name</label>
          <input id="name-input" type="text" maxlength="64" value="iPhone" />
        </div>
        <button id="pair-btn" class="btn">Kết nối / Connect</button>
        <div id="pair-status" class="status-msg ${statusMessage ? "status-err" : ""}">${statusMessage ?? ""}</div>
      </div>
    </div>
  `;

  const pinInput = document.getElementById("pin-input") as HTMLInputElement;
  const nameInput = document.getElementById("name-input") as HTMLInputElement;
  const pairBtn = document.getElementById("pair-btn") as HTMLButtonElement;
  const statusEl = document.getElementById("pair-status") as HTMLDivElement;

  pairBtn.addEventListener("click", async () => {
    pairBtn.disabled = true;
    statusEl.className = "status-msg";
    statusEl.textContent = "Đang ghép nối...";
    try {
      const res = await pairDevice(pinInput.value, nameInput.value);
      localStorage.setItem(TOKEN_KEY, res.auth_token);
      localStorage.setItem(SERVER_KEY, res.server_name);
      startPortal();
    } catch (err) {
      statusEl.className = "status-msg status-err";
      statusEl.textContent = err instanceof Error ? err.message : "Pairing error";
      pairBtn.disabled = false;
    }
  });
}

function renderPortalShell(): void {
  if (!rootEl) return;
  const serverName = localStorage.getItem(SERVER_KEY) ?? "AirBridge PC";

  rootEl.innerHTML = `
    <div class="container">
      <div class="header">
        <div class="brand">
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M12 3v12m0-12-4 4m4-4 4 4M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/>
          </svg>
          <span>AirBridge</span>
        </div>
        <span class="badge" id="server-badge">${serverName}</span>
      </div>
      <div class="tabs">
        <button id="tab-receive" class="tab-btn ${activeTab === "receive" ? "active" : ""}">Nhận từ PC</button>
        <button id="tab-send" class="tab-btn ${activeTab === "send" ? "active" : ""}">Gửi sang PC</button>
      </div>
      <div id="tab-content"></div>
    </div>
  `;

  document.getElementById("tab-receive")?.addEventListener("click", () => {
    activeTab = "receive";
    renderPortalShell();
    void refreshPending();
  });
  document.getElementById("tab-send")?.addEventListener("click", () => {
    activeTab = "send";
    renderPortalShell();
    renderSendTab();
  });

  if (activeTab === "receive") {
    renderReceiveTab();
  } else {
    renderSendTab();
  }
}

function renderReceiveTab(): void {
  const container = document.getElementById("tab-content");
  if (!container) return;

  revokeThumbUrls();

  if (pendingFiles.length === 0) {
    container.innerHTML = `
      <div class="card">
        <p style="margin:0;color:var(--muted)">Chưa có ảnh nào đang chờ tải từ PC.</p>
        <button id="refresh-btn" class="btn btn-secondary" style="margin-top:12px">Làm mới / Refresh</button>
      </div>
    `;
    document
      .getElementById("refresh-btn")
      ?.addEventListener("click", () => void refreshPending());
    return;
  }

  container.innerHTML = `<div class="grid" id="pending-grid"></div>`;
  const grid = document.getElementById("pending-grid");
  const token = getToken();
  if (!grid || !token) return;

  for (const item of pendingFiles) {
    const card = document.createElement("div");
    card.className = "photo-card";
    card.innerHTML = `
      <img class="photo-thumb" alt="${item.original_name}" />
      <div class="photo-meta">
        <div class="photo-name" title="${item.original_name}">${item.original_name}</div>
        <div class="photo-size">${formatBytes(item.size_bytes)}</div>
        <button class="btn save-btn">Lưu / Save</button>
      </div>
    `;
    grid.appendChild(card);

    const imgEl = card.querySelector(".photo-thumb") as HTMLImageElement;
    void fetchAuthenticatedBlob(item.thumbnail_url, token)
      .then((blob) => {
        const objUrl = URL.createObjectURL(blob);
        thumbObjectUrls.push(objUrl);
        imgEl.src = objUrl;
      })
      .catch((err) => {
        if (err instanceof UnauthorizedError) clearAuth("Phiên đăng nhập hết hạn.");
      });

    const saveBtn = card.querySelector(".save-btn") as HTMLButtonElement;
    saveBtn.addEventListener("click", async () => {
      saveBtn.disabled = true;
      saveBtn.textContent = "Đang tải...";
      try {
        const blob = await fetchAuthenticatedBlob(item.download_url, token);
        const file = new File([blob], item.original_name, {
          type: item.mime_type || blob.type || "application/octet-stream"
        });
        if (
          typeof navigator.share === "function" &&
          typeof navigator.canShare === "function" &&
          navigator.canShare({ files: [file] })
        ) {
          await navigator.share({ files: [file], title: item.original_name });
        } else {
          const url = URL.createObjectURL(blob);
          const a = document.createElement("a");
          a.href = url;
          a.download = item.original_name;
          document.body.appendChild(a);
          a.click();
          a.remove();
          setTimeout(() => URL.revokeObjectURL(url), 10_000);
        }
        await ackDownloadedFile(item.file_id, token);
        pendingFiles = pendingFiles.filter((f) => f.file_id !== item.file_id);
        renderReceiveTab();
      } catch (err) {
        if (err instanceof UnauthorizedError) {
          clearAuth("Phiên đăng nhập hết hạn.");
          return;
        }
        saveBtn.disabled = false;
        saveBtn.textContent = "Lưu / Save";
      }
    });
  }
}

function renderSendTab(): void {
  const container = document.getElementById("tab-content");
  if (!container) return;

  container.innerHTML = `
    <div class="card">
      <label class="file-picker">
        <input id="file-input" type="file" accept="image/*" multiple />
        <strong>Chọn ảnh từ Thư viện / Choose Photos</strong>
        <span id="file-summary" class="status-msg">Chưa chọn tệp nào</span>
      </label>
      <button id="upload-btn" class="btn" disabled>Gửi sang PC / Send</button>
      <button id="cancel-btn" class="btn btn-danger" style="display:none;margin-top:8px">Hủy / Cancel</button>
      <div id="progress-wrap" style="display:none">
        <div class="progress-track"><div id="progress-fill" class="progress-fill"></div></div>
        <div id="upload-status" class="status-msg"></div>
      </div>
      <div id="upload-msg" class="status-msg"></div>
    </div>
  `;

  const fileInput = document.getElementById("file-input") as HTMLInputElement;
  const summaryEl = document.getElementById("file-summary") as HTMLSpanElement;
  const uploadBtn = document.getElementById("upload-btn") as HTMLButtonElement;
  const cancelBtn = document.getElementById("cancel-btn") as HTMLButtonElement;
  const progressWrap = document.getElementById("progress-wrap") as HTMLDivElement;
  const progressFill = document.getElementById("progress-fill") as HTMLDivElement;
  const uploadStatus = document.getElementById("upload-status") as HTMLDivElement;
  const uploadMsg = document.getElementById("upload-msg") as HTMLDivElement;

  fileInput.addEventListener("change", () => {
    const files = fileInput.files;
    if (!files || files.length === 0) {
      summaryEl.textContent = "Chưa chọn tệp nào";
      uploadBtn.disabled = true;
      return;
    }
    let total = 0;
    for (let i = 0; i < files.length; i += 1) {
      total += files.item(i)?.size ?? 0;
    }
    summaryEl.textContent = `${files.length} ảnh (${formatBytes(total)})`;
    uploadBtn.disabled = false;
  });

  uploadBtn.addEventListener("click", async () => {
    const token = getToken();
    const files = fileInput.files;
    if (!token || !files || files.length === 0) return;

    uploadBtn.disabled = true;
    cancelBtn.style.display = "inline-flex";
    progressWrap.style.display = "block";
    progressFill.style.width = "0%";
    uploadMsg.className = "status-msg";
    uploadMsg.textContent = "";

    const startedAt = performance.now();
    activeUpload = uploadFilesWithProgress(files, token, (loaded, total) => {
      const pct = total > 0 ? Math.round((loaded / total) * 100) : 0;
      const elapsedSec = Math.max((performance.now() - startedAt) / 1000, 0.1);
      const speedMbps = loaded / (1024 * 1024) / elapsedSec;
      progressFill.style.width = `${pct}%`;
      uploadStatus.textContent = `${pct}% • ${speedMbps.toFixed(1)} MB/s`;
    });

    try {
      const res = await activeUpload.promise;
      uploadMsg.className = "status-msg status-ok";
      uploadMsg.textContent = `Đã gửi ${res.total_files} ảnh (${formatBytes(res.total_bytes)})`;
      fileInput.value = "";
      summaryEl.textContent = "Chưa chọn tệp nào";
    } catch (err) {
      if (err instanceof UnauthorizedError) {
        clearAuth("Phiên đăng nhập hết hạn.");
        return;
      }
      uploadMsg.className = "status-msg status-err";
      uploadMsg.textContent = err instanceof Error ? err.message : "Upload failed";
      uploadBtn.disabled = false;
    } finally {
      activeUpload = null;
      cancelBtn.style.display = "none";
    }
  });

  cancelBtn.addEventListener("click", () => {
    activeUpload?.abort();
  });
}

async function refreshPending(): Promise<void> {
  const token = getToken();
  if (!token) return;
  try {
    pendingFiles = await fetchPendingFiles(token);
    if (activeTab === "receive") {
      renderReceiveTab();
    }
  } catch (err) {
    if (err instanceof UnauthorizedError) {
      clearAuth("Phiên đăng nhập đã hết hạn hoặc bị thu hồi.");
    }
  }
}

function connectWebSocket(): void {
  const token = getToken();
  if (!token) return;
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  const url = `${proto}//${window.location.host}/api/v1/ws?token=${encodeURIComponent(token)}`;
  ws = new WebSocket(url);
  ws.onmessage = () => {
    void refreshPending();
  };
  ws.onclose = () => {
    ws = null;
  };
}

function startPortal(): void {
  renderPortalShell();
  void refreshPending();
  connectWebSocket();
}

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && getToken()) {
    void refreshPending();
    connectWebSocket();
  }
});

window.addEventListener("online", () => {
  if (getToken()) {
    void refreshPending();
    connectWebSocket();
  }
});

if (getToken()) {
  startPortal();
} else {
  renderPairing();
}
