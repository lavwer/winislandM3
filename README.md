# WinIsland M3

Лёгкий динамический остров для **Windows 10 x64**, написанный **100% на Rust** в стиле **Material 3 Expressive** (без Electron, WebView2, Chromium и Tauri).

## Стек
- **Win32** (`windows` 0.58) — нативное окно `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`, не попадает в `Alt+Tab`
- **`tiny-skia` 0.12** — чистый software 2D-рендер с per-pixel альфой (работает на любой встроенной графике, ~10–25 МБ ОЗУ)
- **`fontdue` 0.9** — быстрый рендер системного шрифта `Segoe UI` (кириллица и латиница)
- **Фоновый поток (`std::sync::mpsc`)** — Core Audio, батарея, CPU, GPU, сеть, Wi-Fi, Bluetooth и яркость никогда не блокируют UI

## Сборка через GitHub Actions
1. Загрузите содержимое архива в новый репозиторий на GitHub (убедитесь, что папка `.github/workflows/build-win.yml` на месте).
2. Откройте вкладку **Actions** → **Build WinIsland M3 (Windows 10 x64)** → **Run workflow** (или сделайте `push` в `main`).
3. После завершения скачайте артефакт **`WinIslandM3-win10-x64`**.
4. Распакуйте и запустите **`WinIslandM3.exe`**.

## Локальная сборка на Windows 10
```powershell
cargo build --release --target x86_64-pc-windows-msvc
```
Готовый файл появится в `target/x86_64-pc-windows-msvc/release/WinIslandM3.exe`.
