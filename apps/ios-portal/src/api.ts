export interface PairResponse {
  device_id: string;
  auth_token: string;
  server_name: string;
}

export interface PendingFileItem {
  file_id: string;
  session_id: string;
  original_name: string;
  mime_type: string;
  size_bytes: number;
  expires_at: string | null;
  thumbnail_url: string;
  download_url: string;
}

export interface PendingResponse {
  files: PendingFileItem[];
}

export interface UploadResponse {
  session_id: string;
  status: string;
  total_files: number;
  total_bytes: number;
}

export class UnauthorizedError extends Error {
  constructor() {
    super("Session expired or unauthorized");
  }
}

export async function pairDevice(
  pin: string,
  deviceName: string
): Promise<PairResponse> {
  const resp = await fetch("/api/v1/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      pin: pin.trim().toUpperCase(),
      device_name: deviceName.trim() || "iPhone",
      os_type: "IOS"
    })
  });
  if (!resp.ok) {
    const data = (await resp.json().catch(() => null)) as {
      error?: { message?: string };
    } | null;
    throw new Error(data?.error?.message ?? `Pairing failed (${resp.status})`);
  }
  return (await resp.json()) as PairResponse;
}

export async function fetchPendingFiles(
  token: string
): Promise<PendingFileItem[]> {
  const resp = await fetch("/api/v1/transfer/pending", {
    headers: { Authorization: `Bearer ${token}` }
  });
  if (resp.status === 401) {
    throw new UnauthorizedError();
  }
  if (!resp.ok) {
    throw new Error(`Failed to fetch pending files (${resp.status})`);
  }
  const data = (await resp.json()) as PendingResponse;
  return data.files;
}

export async function fetchAuthenticatedBlob(
  url: string,
  token: string
): Promise<Blob> {
  const resp = await fetch(url, {
    headers: { Authorization: `Bearer ${token}` }
  });
  if (resp.status === 401) {
    throw new UnauthorizedError();
  }
  if (!resp.ok) {
    throw new Error(`Request failed (${resp.status})`);
  }
  return await resp.blob();
}

export async function ackDownloadedFile(
  fileId: string,
  token: string
): Promise<void> {
  const resp = await fetch(`/api/v1/transfer/ack/${encodeURIComponent(fileId)}`, {
    method: "POST",
    headers: { Authorization: `Bearer ${token}` }
  });
  if (resp.status === 401) {
    throw new UnauthorizedError();
  }
}

export interface UploadHandle {
  promise: Promise<UploadResponse>;
  abort: () => void;
}

export function uploadFilesWithProgress(
  files: FileList,
  token: string,
  onProgress: (loaded: number, total: number) => void
): UploadHandle {
  const xhr = new XMLHttpRequest();
  const form = new FormData();
  for (let i = 0; i < files.length; i += 1) {
    const file = files.item(i);
    if (file) {
      form.append("file", file, file.name);
    }
  }

  const promise = new Promise<UploadResponse>((resolve, reject) => {
    xhr.open("POST", "/api/v1/transfer/upload", true);
    xhr.setRequestHeader("Authorization", `Bearer ${token}`);

    xhr.upload.onprogress = (ev) => {
      if (ev.lengthComputable) {
        onProgress(ev.loaded, ev.total);
      }
    };

    xhr.onload = () => {
      if (xhr.status === 401) {
        reject(new UnauthorizedError());
        return;
      }
      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          resolve(JSON.parse(xhr.responseText) as UploadResponse);
        } catch {
          reject(new Error("Invalid JSON response from server"));
        }
        return;
      }
      reject(new Error(`Upload failed (${xhr.status})`));
    };

    xhr.onerror = () => reject(new Error("Network error during upload"));
    xhr.onabort = () => reject(new Error("Upload cancelled"));
    xhr.send(form);
  });

  return {
    promise,
    abort: () => xhr.abort()
  };
}
