# Hướng dẫn sử dụng AirBridge (v0.1.0)

AirBridge giúp bạn truyền ảnh gốc hai chiều giữa **iPhone (iOS 16+)** và **Windows 10/11** qua Wi-Fi LAN nội bộ (không qua Internet/Cloud) và đồng bộ thông báo iOS + mã OTP theo thời gian thực qua Bluetooth BLE.

---

## 1. Cài đặt & Khởi chạy lần đầu

1. Chạy `airbridge-desktop.exe` (hoặc trình cài đặt AirBridge).
2. Ứng dụng sẽ chạy nền tại **System Tray** (góc dưới bên phải thanh Taskbar) để tiết kiệm RAM (`<= 25 MB`). Nhấp chuột trái vào biểu tượng AirBridge ở System Tray để mở **Dashboard**.
3. Khi Windows Defender Firewall hiển thị thông báo, hãy tick chọn **Private networks (Mạng riêng tư)** và nhấn **Allow access** để iPhone có thể kết nối qua Wi-Fi nội bộ.

---

## 2. Thiết lập iPhone trong 3 bước (< 60 giây)

Mở tab **Hướng dẫn & Chẩn đoán** trong Dashboard để lấy sẵn các đường dẫn và làm theo 3 bước:

### Bước 1: Ghép đôi LAN & Mở Safari Local Portal
1. Mở tab **Thiết bị & QR** -> nhấn **Tạo mã QR ghép đôi mới** (mã PIN 8 ký tự có hiệu lực 120 giây).
2. Mở **Camera** trên iPhone, quét mã QR để mở Safari Local Portal (PIN được tự điền sẵn).
3. Nhấn **Kết nối / Connect** để lưu Token bảo mật trên Safari.

### Bước 2: Tạo Phím tắt "Gửi sang Laptop" (Apple Shortcuts — 2 chạm)
1. Mở ứng dụng **Phím tắt (Shortcuts)** trên iPhone -> nhấn **`+`** -> đặt tên **`Gửi sang Laptop`**.
2. Nhấn biểu tượng **`(i)`** ở dưới cùng -> bật **Hiển thị trong Bảng chia sẻ (Show in Share Sheet)** -> chọn chỉ nhận **Hình ảnh (Images)**.
3. Thêm hành động **`Lấy nội dung của URL` (Get Contents of URL)** và điền:
   - **URL:** sao chép `Upload URL` từ tab *Hướng dẫn & Chẩn đoán* (`http://<IP-LAN>:<Port>/api/v1/transfer/upload`).
   - **Phương thức (Method):** `POST`
   - **Tiêu đề (Headers):** Key = `Authorization`, Value = `Bearer <auth_token>`
   - **Nội dung yêu cầu (Request Body):** chọn **`Biểu mẫu` (Form)** -> thêm trường loại **Tệp (File)** với Key = `file` và Value = **`Đầu vào phím tắt` (Shortcut Input)**.

### Bước 3: Bật Đồng bộ Thông báo Bluetooth (BLE ANCS)
1. Trên iPhone, vào **Cài đặt (Settings) -> Bluetooth** và ghép đôi với PC của bạn.
2. Nhấn biểu tượng **`(i)`** bên cạnh tên PC -> bật **Chia sẻ thông báo hệ thống (Share System Notifications)**.

---

## 3. Quy trình sử dụng hằng ngày

- **Gửi ảnh iPhone -> Laptop:** Chọn ảnh trong *Ảnh (Photos)* -> **Chia sẻ (Share)** -> **Gửi sang Laptop** (hoặc dùng tab *Gửi sang PC* trong Safari Portal). Nếu gửi 1 ảnh, AirBridge tự động copy ảnh vào Windows Clipboard (nhấn `Ctrl+V` để dán ngay).
- **Gửi ảnh Laptop -> iPhone:**
  - Kéo & thả ảnh vào tab **Truyền Ảnh**, hoặc nhấn **Chọn ảnh từ máy tính**.
  - Nhấn tổ hợp phím toàn cục **`Ctrl + Shift + Alt + V`** ở bất kỳ đâu trên Windows để gửi nhanh ảnh đang có trong Clipboard sang iPhone.
  - Trên iPhone, mở Safari Portal (tab *Nhận từ PC*) và nhấn **Lưu / Save** (hàng đợi giữ ảnh tối đa 30 phút).
- **Thông báo & Copy OTP nhanh:** Khi có tin nhắn chứa mã OTP, Windows Toast hiện nút **Copy OTP** và **Dismiss** (xóa đồng thời trên cả iPhone).
- **Lọc ứng dụng & Không làm phiền (DND):** Vào tab **Thông báo & Bộ lọc** để chọn chế độ `BLACKLIST` / `WHITELIST`, ẩn nội dung từng app, hoặc bật DND hẹn giờ (30 phút / 1 giờ / 2 giờ).

---

## 4. Khắc phục sự cố nhanh

- **iPhone không mở được Safari Portal:** Kiểm tra 2 thiết bị có cùng Wi-Fi không, kiểm tra Windows Firewall (Private Network), hoặc tắt *AP/Client Isolation* trên router. Dùng tab **Hướng dẫn & Chẩn đoán** -> **Chạy kiểm tra lại**.
- **Không nhận được thông báo iOS:** Đảm bảo đã bật *Share System Notifications* trong Bluetooth iPhone, ngắt kết nối **Microsoft Phone Link** nếu đang bật, rồi nhấn **Kết nối lại BLE** trên Dashboard.
- **Ảnh `.HEIC` không tự copy vào Clipboard:** Cài đặt tiện ích miễn phí **HEIF Image Extensions** từ Microsoft Store (ảnh `.HEIC` gốc vẫn luôn được lưu nguyên vẹn vào thư mục `Pictures\AirBridge`).
