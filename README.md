# Novel Reader

## Chạy Reader trên Windows

### Web trên Vercel, API và TTS trên máy Windows

Mọi thứ chạy bằng một file `reader.ps1` tại thư mục Reader. Trên máy Windows mới
chỉ cần thư mục Reader và file `.env` (chép từ `.env.example`); script tự cài
PowerShell 7, Go, Node.js, Git, uv, cloudflared, Vercel CLI, Piper và VieNeu
khi thiếu. Nếu PowerShell chặn script:
`powershell -ExecutionPolicy Bypass -File .\reader.ps1`.

Web hiện ở `https://web-reader-six.vercel.app`. Sau khi máy khởi động lại:

```powershell
.\reader.ps1 -Publish
```

Script giữ nguyên thư viện/tiến độ Atlas và storage theo `.env`, chạy API riêng
ở port 8083, mở Cloudflare Quick Tunnel và cập nhật production env trên Vercel.
Máy phải bật và có Internet khi đọc. Quick Tunnel có URL tạm thời, đổi khi
khởi động lại; `-Publish` cập nhật địa chỉ mới và redeploy web. Để dùng hostname
ổn định lâu dài cần cấu hình named tunnel với domain riêng.

Lần đầu script mở `vercel login` và tự link project `web-reader`.
`-Tunnel` chỉ chạy API + tunnel mà không redeploy; `-Restart` build lại API
sau khi sửa backend.

### Chạy local hoặc tự host

Mở `reader.cmd` để chọn chế độ. Dev chạy web ở `http://localhost:3000/library`
và Go API ở `http://localhost:8081/api`. Self-host chạy web và API trên cùng máy.
Chọn **Domain** và đặt `READER_DOMAIN` trong `.env` nếu dùng tên miền Cloudflare riêng.

Sau khi pull bản cập nhật có thay đổi dependency, cài lại web theo lockfile từ thư mục gốc:

```powershell
npm.cmd --prefix web ci
```

Bản này dùng Go 1.27.5 và Next.js 16.5.3. Launcher ghim VieNeu 3.8.7 cho lần cài mới.
Mở lại Reader để nạp bản Go và web mới. Với Vercel, chạy `.\reader.ps1 -Restart -Publish`.
Với tên miền tự host, chạy `.\reader.ps1 -Restart -SelfHost -Domain`.

### Reader Desktop trên Windows

Mở `reader.cmd` và chọn **8 Desktop**. Đây là ứng dụng Rust native cho Windows x64, giao diện
vẽ riêng (không nhúng trình duyệt) và có các tính năng của bản web:

- Thư viện: nhập nhiều EPUB/PDF bằng nút hoặc kéo thả, tìm, sắp xếp, xóa và hoàn tác, đọc tiếp.
- Trang đọc: 21 giao diện, 8 phông chữ, cảnh nền động, hiệu ứng đoạn gay cấn và từ thời tiết,
  âm nền, dấu trang, chế độ tập trung.
- Nghe chương: tua trong đoạn, tốc độ phát, chữ chạy theo giọng, phân vai nam/nữ theo nhân vật.
- Tiến độ và tùy chỉnh đồng bộ với web qua cùng tài khoản; 40 chương mở gần nhất đọc được offline.
- Mở tệp EPUB trên máy mà không thêm vào thư viện (Ctrl+O).

Phím tắt khi đọc: `F` tập trung, `T` mục lục, `D` đổi giao diện, `B` lưu dấu trang, `←`/`→` đổi
chương, `Ctrl` `+`/`-` đổi cỡ chữ.

Launcher tự bật Go API trên máy (hoặc dùng lại API Reader đang chạy) và mở ứng dụng đã kết nối sẵn.
Nếu API không chạy được, ví dụ khi mất mạng, ứng dụng vẫn mở để đọc EPUB và chương đã lưu.
API tiếp tục chạy sau khi đóng ứng dụng; dừng bằng `reader.cmd 9`. Dữ liệu riêng của ứng dụng nằm
trong `%LOCALAPPDATA%\GacSachReader`.

Lần build đầu cần Internet, WinGet và quyền cài công cụ C++ nếu máy chưa có.
Launcher cài Rustup, MSVC và Windows SDK còn thiếu. Có thể build riêng bằng:

```powershell
.\reader-desktop.ps1 -BuildOnly
```

File chạy nằm tại `desktop\target\x86_64-pc-windows-msvc\release\reader-desktop.exe`.
Có thể mở thẳng file `.exe` này (Start, launcher khác...): ứng dụng tự nối với API đang chạy, hoặc chạy
`reader-desktop.ps1` để bật API nếu chưa có. File chép ra ngoài repo chỉ đọc được EPUB và chương đã lưu.

Test: `cargo test` trong `desktop/`. Đặt `READER_DESKTOP_TEST_API` (và `READER_DESKTOP_TEST_TOKEN`) trỏ
tới một API dùng MongoDB tạm để chạy thêm test luồng nhập, đọc, dấu trang, xóa và tài khoản. Test này
tạo rồi xóa dữ liệu, nên không dùng với dữ liệu thật.

### Dùng connector Cloudflare Zero Trust đã cài

Trong Cloudflare Zero Trust, kiểm tra connector của máy đã tham gia đúng tunnel
và route của hostname dùng service `http://127.0.0.1:3100`. Đặt `READER_DOMAIN`
trong `.env`, ví dụ `READER_DOMAIN=reader.example.com`. Mở `reader.cmd` và chọn
**7 Zero Trust**, hoặc chạy từ thư mục gốc:

```powershell
.\reader.ps1 -Restart -ZeroTrust
```

Mở địa chỉ `https://<READER_DOMAIN>/library` do launcher in ra. Go API và Next.js
chạy trên máy này, còn `127.0.0.1:3100` là địa chỉ nội bộ để connector lấy nội dung.
Dịch vụ `Cloudflared` đã cài vẫn chạy sau khi dùng `reader.cmd 9` để dừng Reader.

Nếu hai máy cùng nhận truy cập, dùng cùng MongoDB database và kho tệp dùng chung
(ví dụ `STORAGE_PROVIDER=supabase` và cùng bucket). Cấp cùng `READER_ACCESS_TOKEN`
và `READER_WEB_PASSWORD` bằng biến môi trường hoặc `.env` trên cả hai máy để phiên
đăng nhập hoạt động xuyên suốt. `READER_ACCESS_TOKEN` là khóa của Reader, còn token
tunnel chỉ dùng để cài connector Cloudflare. Giữ các khóa này riêng.
Nếu đã chạy API với token khác, dừng Reader bằng `reader.cmd 9` trước khi chạy lại.

### Tài khoản và đồng bộ dữ liệu

1. Dùng địa chỉ, tên đăng nhập admin `reader` và mật khẩu trong `.reader-deploy/login.txt`. Có thể đặt `READER_WEB_PASSWORD` trong `.env` để chọn mật khẩu admin. Giữ riêng các tệp này và `.reader-deploy/credentials.json`.
2. Từ thư viện, mở **Tài khoản** để tạo tài khoản riêng cho từng người. Tài khoản mới bắt đầu với thư viện trống. Sách, tiến độ, dấu trang và tùy chỉnh hiện có vẫn mở được bằng `reader`.
3. Đăng nhập cùng tài khoản trên thiết bị khác để thấy thư viện và dữ liệu đọc đã đồng bộ. Chương đã tải nằm trên thiết bị đã mở chương đó. Tiến độ đọc offline được gửi lên khi thiết bị có mạng trở lại.

Launcher giữ khóa API phía máy chủ. Khi tự chạy Go API trong môi trường dev
mà chưa đặt `READER_ACCESS_TOKEN`, API vẫn dùng chế độ local một người.

### Audio và kiểm thử

Go API dùng Edge-TTS miễn phí với giọng `vi-VN-HoaiMyNeural` và `vi-VN-NamMinhNeural`; Edge-TTS cần Internet nhưng không cần API key. SaydiVoice nhận nhiều key qua `SAYDI_API_KEYS` (phân cách bằng dấu phẩy), vẫn hỗ trợ `SAYDI_API_KEY` cho cấu hình cũ, và tự xoay key khi quota, lỗi xác thực hoặc rate limit. MongoDB lưu audio đã tạo trong `audio_chunks`; TanStack Query giữ URL trong 24 giờ, còn player tải sẵn tối đa ba đoạn audio gần vị trí đang nghe. Âm lượng chỉ chỉnh lúc phát.

Khi có `SAYDI_API_KEYS`, player tự tải danh sách voice tiếng Việt từ Saydi để bạn chọn động. `SAYDI_VOICE_ID` và `SAYDI_VOICE_NAME` chỉ dùng làm voice dự phòng khi Saydi không trả danh sách.

Các API chính: `POST /api/books/upload`, `GET /api/books`, `GET /api/books/{bookId}/chapters/{chapterId}`, `GET|PUT /api/reader/progress/{bookId}`, `GET|POST|DELETE /api/reader/bookmarks/...`, `GET /api/tts/voices`, `GET /api/tts/chunks/{chapterId}`, `POST /api/tts/generate`, `GET /api/tts/audio/{audioChunkId}`.

Go API tạo index MongoDB cho thư viện, tiến độ đọc, TTS cache và bookmark. Chạy `go test ./...` trong `go-api`. Bài kiểm thử cô lập tài khoản dùng một cơ sở dữ liệu MongoDB tạm khi đặt `READER_ACCOUNT_INTEGRATION_TEST=true` và cung cấp `MONGODB_URI`. Trong `web`, chạy `npm.cmd run lint` và `npm.cmd run build`. Cấu hình backend nằm trong [README của Go API](go-api/README.md).

### Âm nền miễn phí
Trong Reader, mở **Aa → Không gian đọc**, chọn một trong 8 âm: nhiễu nâu, trắng, hồng, quạt đều, mưa nhẹ, gió nhẹ, sóng biển hoặc suối chảy, rồi bấm **Bật âm nền**. Âm thiên nhiên là mô phỏng; mọi âm được tạo ngay trong trình duyệt, không cần key, tệp âm hoặc dịch vụ. Âm nền giảm tự động khi giọng đọc phát, tiếp tục qua chương, và reload luôn im lặng. Lựa chọn âm/âm lượng đồng bộ qua API tùy chỉnh; trạng thái bật chỉ giữ trong phiên.
