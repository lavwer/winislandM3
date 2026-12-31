# WinIsland M3 v2.0

Лёгкий, чёткий и плавный динамический остров для **Windows 10 x64**, написанный **100% на Rust** в стиле **Material 3 Expressive** (без Electron, WebView2, Chromium и Tauri).

## Что исправлено в v2.0
1. **HiDPI и резкий текст:** `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`, масштабирование всех размеров на `dpi / 96.0`, привязка координат к целым физическим пикселям и кэш глифов `fontdue`.
2. **Ноль дёрганий и вспышек на весь экран:** фиксированное прозрачное layered-окно (`508 × 232` логических px) и **один** постоянный `HDC + HBITMAP` DIB-буфер — `SetWindowPos` никогда не вызывается при открытии/закрытии.
3. **Плавность 60 FPS ↔ 15 FPS:** переиспользование одного `tiny_skia::Pixmap`, плавные пружины с `content_alpha` и скользящей пилюлей вкладок, пропуск `UpdateLayeredWindow` в простое.
4. **Тонкий элегантный размер:** `190 × 30` (свёрнут), `244 × 34` (тост), `480 × 210` (раскрыт).
5. **Иконка в системном трее («в стрелочке»):** `Shell_NotifyIconW`, своя мини-иконка, восстановление после `TaskbarCreated`, ЛКМ — раскрыть/свернуть, ПКМ — меню (`Раскрыть / Свернуть`, `Показать / Скрыть`, `Выход`).
6. **Защита от тихого падения:** `panic = "unwind"`, `catch_unwind` в `wnd_proc`, запись лога в `%TEMP%\winisland_crash.log`.
7. **Исправлен `GlobalFree`:** импортируется из `windows::Win32::Foundation::GlobalFree`.

## Сборка через GitHub Actions
Загрузите содержимое архива в **новый чистый репозиторий** (или полностью замените все файлы, включая `.github/workflows/build-win.yml`) → вкладка **Actions** → **Build WinIsland M3 (Windows 10 x64)** → скачайте **`WinIslandM3-win10-x64`**.
