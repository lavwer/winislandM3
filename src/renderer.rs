use std::f32::consts::PI;

use fontdue::{Font, FontSettings};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::state::{Action, AppState, HitZone, IslandMode, RectF, Tab};
use crate::theme::{Color, Palette, Tone};

pub struct Renderer {
    font_reg: Option<Font>,
    font_bold: Option<Font>,
}

impl Renderer {
    pub fn new() -> Self {
        let reg_paths = [
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
            "C:\\Windows\\Fonts\\tahoma.ttf",
        ];
        let bold_paths = [
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
            "C:\\Windows\\Fonts\\tahomabd.ttf",
        ];

        let font_reg = reg_paths.iter().find_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            Font::from_bytes(bytes, FontSettings::default()).ok()
        });
        let font_bold = bold_paths
            .iter()
            .find_map(|p| {
                let bytes = std::fs::read(p).ok()?;
                Font::from_bytes(bytes, FontSettings::default()).ok()
            })
            .or_else(|| font_reg.clone());

        Self {
            font_reg,
            font_bold,
        }
    }

    pub fn render(&self, state: &mut AppState) -> (Pixmap, i32, i32) {
        let pal = Palette::from(state.tone, state.dark);
        let pad = 8.0f32;
        let iw = state.w_spring.value.max(160.0);
        let ih = state.h_spring.value.max(36.0);
        let ir = state.r_spring.value.min(ih * 0.5).max(12.0);

        let cw = (iw + pad * 2.0).ceil() as u32;
        let ch = (ih + pad * 2.0).ceil() as u32;
        let mut pixmap = Pixmap::new(cw, ch).unwrap_or_else(|| {
            // Safe tiny fallback allocation
            Pixmap::new(4, 4).expect("pixmap 4x4")
        });

        state.hit_zones.clear();
        state.vol_slider_rect = None;
        state.bri_slider_rect = None;

        let ox = pad;
        let oy = pad;

        // Soft matte outer shadow (minimal, fast, no heavy blur)
        fill_rounded_rect(
            &mut pixmap,
            ox,
            oy + 2.5,
            iw,
            ih,
            ir,
            Color::rgba(0, 0, 0, if pal.is_dark { 95 } else { 42 }),
        );

        // Main solid matte M3 Expressive pill body
        fill_rounded_rect(&mut pixmap, ox, oy, iw, ih, ir, pal.bg);

        // Subtle decorative M3 shapes inside body (only when roomy enough)
        if ih > 90.0 {
            self.draw_bg_decor(&mut pixmap, ox, oy, iw, ih, state.anim_time, &pal);
        }

        // Crisp border stroke
        stroke_rounded_rect(&mut pixmap, ox + 0.75, oy + 0.75, iw - 1.5, ih - 1.5, ir - 0.75, 1.5, pal.bg_border);

        // Decide which view content to render based on current height interpolation
        match state.mode {
            IslandMode::Collapsed => {
                self.draw_collapsed(&mut pixmap, ox, oy, iw, ih, state, &pal);
            }
            IslandMode::ToastPower => {
                self.draw_toast_power(&mut pixmap, ox, oy, iw, ih, state, &pal);
            }
            IslandMode::ToastVolume => {
                self.draw_toast_volume(&mut pixmap, ox, oy, iw, ih, state, &pal);
            }
            IslandMode::Expanded => {
                if iw > 420.0 && ih > 200.0 {
                    self.draw_expanded(&mut pixmap, ox, oy, iw, ih, state, &pal);
                } else {
                    self.draw_collapsed(&mut pixmap, ox, oy, iw, ih, state, &pal);
                }
            }
        }

        (pixmap, cw as i32, ch as i32)
    }

    fn draw_bg_decor(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        t: f32,
        pal: &Palette,
    ) {
        // Large scalloped cookie silhouette top-left
        draw_scallop(pm, ox + 28.0, oy + ih - 24.0, 26.0, 0.17, 10, t * 0.25, pal.decor);
        // Rotated rounded diamond bottom-right
        draw_rotated_round_square(pm, ox + iw - 34.0, oy + ih - 32.0, 18.0, 5.0, 0.35 + (t * 0.15).sin() * 0.12, pal.decor);
        // Small 4-point sparkles
        draw_sparkle(pm, ox + iw - 68.0, oy + 62.0, 6.5, pal.primary_soft.with_alpha(if pal.is_dark { 70 } else { 85 }));
        draw_sparkle(pm, ox + 52.0, oy + 66.0, 5.0, pal.primary_soft.with_alpha(if pal.is_dark { 55 } else { 70 }));
        draw_sparkle(pm, ox + iw - 24.0, oy + 124.0, 4.5, pal.decor);
    }

    fn draw_collapsed(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let cy = oy + ih * 0.5;
        // Scalloped cookie badge on left
        draw_scallop(
            pm,
            ox + 22.0,
            cy,
            11.5,
            0.18,
            8,
            if state.media_playing { state.anim_time * 0.9 } else { 0.0 },
            pal.primary,
        );
        // Center dot/icon inside cookie
        if state.media_playing {
            draw_icon_note(pm, ox + 22.0, cy, 4.2, pal.on_primary);
        } else {
            fill_circle(pm, ox + 22.0, cy, 3.2, pal.on_primary);
        }

        // Center text: active media or clean WinIsland M3 title + CPU
        let label = if state.timer.running {
            format!("Таймер {}", fmt_mmss(state.timer.remaining_secs))
        } else if state.media_playing && !state.media_title.starts_with("Нет ") {
            truncate_chars(&state.media_title, 18)
        } else {
            format!("M3 · CPU {:.0}%", state.metrics.cpu_pct)
        };
        self.draw_text(pm, &label, ox + 42.0, cy - 6.5, 13.0, true, pal.text, 130.0);

        // Right side mini status pill (FPS indicator when capped or battery %)
        let right_text = if state.target_fps <= 15 {
            "15 FPS".to_string()
        } else if state.metrics.has_battery {
            format!("{}%", state.metrics.battery_pct)
        } else {
            "60".to_string()
        };
        let badge_w = 40.0;
        fill_rounded_rect(pm, ox + iw - badge_w - 8.0, cy - 10.0, badge_w, 20.0, 10.0, pal.surface_alt);
        self.draw_text_centered(pm, &right_text, ox + iw - badge_w * 0.5 - 8.0, cy - 5.5, 10.5, true, pal.primary_soft);

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    fn draw_toast_power(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let cy = oy + ih * 0.5;
        let badge_col = if state.toast_power_connected {
            Color::rgb(0x2F, 0xB3, 0x6D)
        } else {
            pal.primary
        };
        draw_scallop(pm, ox + 28.0, cy, 14.5, 0.16, 10, state.anim_time * 0.7, badge_col);
        draw_icon_bolt(pm, ox + 28.0, cy, 6.0, Color::rgb(0xFF, 0xFF, 0xFF));

        let title = if state.toast_power_connected {
            "Зарядка подключена"
        } else {
            "Работа от батареи"
        };
        self.draw_text(pm, title, ox + 52.0, cy - 7.5, 13.5, true, pal.text, 165.0);

        let pct = format!("{}%", state.metrics.battery_pct);
        fill_rounded_rect(pm, ox + iw - 58.0, cy - 12.0, 46.0, 24.0, 12.0, pal.surface_alt);
        self.draw_text_centered(pm, &pct, ox + iw - 35.0, cy - 6.0, 12.0, true, badge_col);

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    fn draw_toast_volume(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let cy = oy + ih * 0.5;
        let vol = if state.muted { 0.0 } else { state.volume.clamp(0.0, 1.0) };
        fill_circle(pm, ox + 28.0, cy, 14.0, pal.surface_alt);
        draw_icon_speaker(pm, ox + 28.0, cy, 6.5, pal.primary, state.muted);

        let bar_x = ox + 54.0;
        let bar_w = iw - 114.0;
        let bar_h = 12.0;
        fill_rounded_rect(pm, bar_x, cy - bar_h * 0.5, bar_w, bar_h, bar_h * 0.5, pal.track);
        if vol > 0.01 {
            fill_rounded_rect(
                pm,
                bar_x,
                cy - bar_h * 0.5,
                (bar_w * vol).max(bar_h),
                bar_h,
                bar_h * 0.5,
                pal.primary,
            );
        }

        let txt = if state.muted {
            "Без звука".to_string()
        } else {
            format!("{}%", (vol * 100.0).round() as i32)
        };
        self.draw_text_centered(pm, &txt, ox + iw - 32.0, cy - 6.0, 11.5, true, pal.text);

        state.hit_zones.push(HitZone {
            rect: RectF::new(ox, oy, iw, ih),
            action: Action::ExpandToggle,
        });
    }

    fn draw_expanded(
        &self,
        pm: &mut Pixmap,
        ox: f32,
        oy: f32,
        iw: f32,
        ih: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        // Header bar: 5 tabs + "Тон" button on the top-right
        let hy = oy + 14.0;
        let mut tx = ox + 16.0;
        for tab in Tab::ALL {
            let tw = 66.0;
            let th = 28.0;
            let active = state.tab == tab;
            fill_rounded_rect(
                pm,
                tx,
                hy,
                tw,
                th,
                14.0,
                if active { pal.primary } else { pal.surface },
            );
            self.draw_text_centered(
                pm,
                tab.label_ru(),
                tx + tw * 0.5,
                hy + 7.5,
                11.8,
                active,
                if active { pal.on_primary } else { pal.text_muted },
            );
            state.hit_zones.push(HitZone {
                rect: RectF::new(tx, hy, tw, th),
                action: Action::SelectTab(tab),
            });
            tx += tw + 6.0;
        }

        // Right-aligned "Тон" pill button
        let tone_w = 68.0;
        let tone_x = ox + iw - tone_w - 16.0;
        fill_rounded_rect(
            pm,
            tone_x,
            hy,
            tone_w,
            28.0,
            14.0,
            if state.tone_menu_open {
                pal.surface_active
            } else {
                pal.surface_alt
            },
        );
        fill_circle(pm, tone_x + 15.0, hy + 14.0, 5.5, state.tone.dot_color());
        self.draw_text(pm, "Тон", tone_x + 26.0, hy + 7.5, 11.8, true, pal.text, 40.0);
        state.hit_zones.push(HitZone {
            rect: RectF::new(tone_x, hy, tone_w, 28.0),
            action: Action::ToggleToneMenu,
        });

        // Subtle footer FPS chip (shows 60 FPS or 15 FPS adaptive indicator)
        let fps_label = if state.target_fps <= 15 {
            format!("15 FPS · {}", state.low_fps_reason)
        } else {
            "60 FPS".to_string()
        };
        let fps_w = if state.target_fps <= 15 { 142.0 } else { 52.0 };
        fill_rounded_rect(pm, ox + iw - fps_w - 16.0, oy + ih - 24.0, fps_w, 16.0, 8.0, pal.surface);
        self.draw_text_centered(
            pm,
            &fps_label,
            ox + iw - fps_w * 0.5 - 16.0,
            oy + ih - 20.5,
            9.5,
            true,
            if state.target_fps <= 15 {
                pal.primary
            } else {
                pal.text_muted
            },
        );

        // Content area
        let cx = ox + 16.0;
        let cy = oy + 52.0;
        let cw = iw - 32.0;
        let ch = ih - 80.0;

        match state.tab {
            Tab::Player => self.draw_tab_player(pm, cx, cy, cw, ch, state, pal),
            Tab::Controls => self.draw_tab_controls(pm, cx, cy, cw, ch, state, pal),
            Tab::Stats => self.draw_tab_stats(pm, cx, cy, cw, ch, state, pal),
            Tab::Shelf => self.draw_tab_shelf(pm, cx, cy, cw, ch, state, pal),
            Tab::Timer => self.draw_tab_timer(pm, cx, cy, cw, ch, state, pal),
        }

        // Collapse hint on bottom-left
        self.draw_text(
            pm,
            "ПКМ: меню · Esc: свернуть",
            ox + 18.0,
            oy + ih - 21.0,
            9.8,
            false,
            pal.text_muted,
            200.0,
        );

        // Overlay "Тон" floating menu (matches reference video 00:12-00:13)
        if state.tone_menu_open {
            self.draw_tone_menu(pm, ox + iw - 178.0, hy + 34.0, state, pal);
        }
    }

    fn draw_tone_menu(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let w = 162.0;
        let h = 186.0;
        fill_rounded_rect(pm, x, y + 3.0, w, h, 20.0, Color::rgba(0, 0, 0, 95));
        fill_rounded_rect(pm, x, y, w, h, 20.0, pal.menu_bg);
        stroke_rounded_rect(pm, x + 0.75, y + 0.75, w - 1.5, h - 1.5, 19.25, 1.5, pal.bg_border);

        let mut ry = y + 10.0;
        for tone in Tone::ALL {
            let selected = state.tone == tone;
            if selected {
                fill_rounded_rect(pm, x + 8.0, ry, w - 16.0, 24.0, 12.0, pal.surface_alt);
            }
            fill_circle(pm, x + 22.0, ry + 12.0, 6.0, tone.dot_color());
            if selected {
                fill_circle(pm, x + 22.0, ry + 12.0, 2.3, Color::rgb(255, 255, 255));
            }
            self.draw_text(
                pm,
                tone.name_ru(),
                x + 36.0,
                ry + 5.5,
                12.0,
                selected,
                pal.text,
                115.0,
            );
            state.hit_zones.push(HitZone {
                rect: RectF::new(x + 8.0, ry, w - 16.0, 24.0),
                action: Action::SetTone(tone),
            });
            ry += 26.0;
        }

        // Light / Dark pill toggle at bottom of menu
        let ty = y + h - 38.0;
        let hw = (w - 22.0) * 0.5;
        fill_rounded_rect(pm, x + 8.0, ty, w - 16.0, 28.0, 14.0, pal.surface);
        // Light
        if !state.dark {
            fill_rounded_rect(pm, x + 10.0, ty + 2.0, hw, 24.0, 12.0, pal.primary);
        }
        self.draw_text_centered(
            pm,
            "Светлая",
            x + 10.0 + hw * 0.5,
            ty + 7.5,
            10.5,
            !state.dark,
            if !state.dark { pal.on_primary } else { pal.text_muted },
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(x + 10.0, ty + 2.0, hw, 24.0),
            action: Action::SetDark(false),
        });
        // Dark
        let dx = x + 12.0 + hw;
        if state.dark {
            fill_rounded_rect(pm, dx, ty + 2.0, hw, 24.0, 12.0, pal.primary);
        }
        self.draw_text_centered(
            pm,
            "Тёмная",
            dx + hw * 0.5,
            ty + 7.5,
            10.5,
            state.dark,
            if state.dark { pal.on_primary } else { pal.text_muted },
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(dx, ty + 2.0, hw, 24.0),
            action: Action::SetDark(true),
        });
    }

    fn draw_tab_player(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        fill_rounded_rect(pm, x, y, w, h, 24.0, pal.surface);

        // Rotating scalloped cookie album badge
        let badge_cx = x + 58.0;
        let badge_cy = y + 66.0;
        let rot = if state.media_playing {
            state.anim_time * 0.65
        } else {
            0.0
        };
        draw_scallop(pm, badge_cx, badge_cy, 38.0, 0.14, 10, rot, pal.primary);
        draw_scallop(pm, badge_cx, badge_cy, 22.0, 0.12, 8, -rot * 1.1, pal.primary_soft);
        draw_icon_note(pm, badge_cx, badge_cy, 10.0, pal.on_primary);

        // Track title & artist
        let tx = x + 112.0;
        self.draw_text(
            pm,
            &truncate_chars(&state.media_title, 28),
            tx,
            y + 30.0,
            16.5,
            true,
            pal.text,
            w - 132.0,
        );
        self.draw_text(
            pm,
            &truncate_chars(&state.media_artist, 34),
            tx,
            y + 54.0,
            12.5,
            false,
            pal.text_muted,
            w - 132.0,
        );

        // Wavy sinusoidal progress bar (M3 Expressive signature!)
        let wx = tx;
        let ww = w - 134.0;
        let wy = y + 92.0;
        draw_wavy_progress(
            pm,
            wx,
            wy,
            ww,
            state.media_progress,
            if state.media_playing { state.wave_phase } else { 0.0 },
            if state.media_playing { 4.2 } else { 1.4 },
            pal.primary,
            pal.track,
        );

        // Transport buttons: Prev / Play-Pause (Expressive rotated rounded square) / Next
        let by = y + h - 42.0;
        let bcx = x + w * 0.5;
        // Prev
        fill_rounded_rect(pm, bcx - 98.0, by - 20.0, 56.0, 40.0, 20.0, pal.surface_alt);
        draw_icon_prev(pm, bcx - 70.0, by, 7.0, pal.text);
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx - 98.0, by - 20.0, 56.0, 40.0),
            action: Action::MediaPrev,
        });
        // Play / Pause (rotated Expressive cookie/pill)
        draw_scallop(pm, bcx, by, 26.0, 0.13, 8, if state.media_playing { state.anim_time * 0.45 } else { 0.0 }, pal.primary);
        if state.media_playing {
            draw_icon_pause(pm, bcx, by, 8.0, pal.on_primary);
        } else {
            draw_icon_play(pm, bcx + 1.5, by, 8.0, pal.on_primary);
        }
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx - 28.0, by - 26.0, 56.0, 52.0),
            action: Action::MediaPlayPause,
        });
        // Next
        fill_rounded_rect(pm, bcx + 42.0, by - 20.0, 56.0, 40.0, 20.0, pal.surface_alt);
        draw_icon_next(pm, bcx + 70.0, by, 7.0, pal.text);
        state.hit_zones.push(HitZone {
            rect: RectF::new(bcx + 42.0, by - 20.0, 56.0, 40.0),
            action: Action::MediaNext,
        });
    }

    fn draw_tab_controls(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        _h: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let gap = 10.0;
        let tw = (w - gap * 2.0) / 3.0;
        let th = 68.0;

        // Tile 1: Wi-Fi
        self.draw_toggle_tile(
            pm,
            x,
            y,
            tw,
            th,
            "Wi-Fi",
            if state.wifi_on { "Вкл" } else { "Выкл" },
            state.wifi_on,
            pal,
            |pm, cx, cy, col| draw_icon_wifi(pm, cx, cy, 8.5, col),
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(x, y, tw, th),
            action: Action::ToggleWifi,
        });

        // Tile 2: Bluetooth
        let bx = x + tw + gap;
        self.draw_toggle_tile(
            pm,
            bx,
            y,
            tw,
            th,
            "Bluetooth",
            if state.bt_on { "Вкл" } else { "Выкл" },
            state.bt_on,
            pal,
            |pm, cx, cy, col| draw_icon_bt(pm, cx, cy, 8.0, col),
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(bx, y, tw, th),
            action: Action::ToggleBluetooth,
        });

        // Tile 3: Mute All (1 button!)
        let mx = bx + tw + gap;
        self.draw_toggle_tile(
            pm,
            mx,
            y,
            tw,
            th,
            "Замутить всё",
            if state.muted { "Заглушено" } else { "Звук вкл" },
            state.muted,
            pal,
            |pm, cx, cy, col| draw_icon_speaker(pm, cx, cy, 8.0, col, state.muted),
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(mx, y, tw, th),
            action: Action::ToggleMuteAll,
        });

        // Thick Expressive Slider 1: Volume
        let sy1 = y + th + 16.0;
        let vol_rect = RectF::new(x, sy1, w, 46.0);
        self.draw_expressive_slider(
            pm,
            &vol_rect,
            "Громкость",
            if state.muted { 0.0 } else { state.volume },
            pal,
            |pm, cx, cy, col| draw_icon_speaker(pm, cx, cy, 7.5, col, state.muted),
        );
        state.vol_slider_rect = Some(vol_rect.clone());
        state.hit_zones.push(HitZone {
            rect: vol_rect,
            action: Action::SliderVolume,
        });

        // Thick Expressive Slider 2: Brightness
        let sy2 = sy1 + 56.0;
        let bri_rect = RectF::new(x, sy2, w, 46.0);
        self.draw_expressive_slider(
            pm,
            &bri_rect,
            "Яркость",
            state.brightness,
            pal,
            |pm, cx, cy, col| draw_icon_sun(pm, cx, cy, 7.5, col),
        );
        state.bri_slider_rect = Some(bri_rect.clone());
        state.hit_zones.push(HitZone {
            rect: bri_rect,
            action: Action::SliderBrightness,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toggle_tile<F: FnOnce(&mut Pixmap, f32, f32, Color)>(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        title: &str,
        sub: &str,
        active: bool,
        pal: &Palette,
        icon: F,
    ) {
        let bg = if active { pal.primary } else { pal.surface };
        let fg = if active { pal.on_primary } else { pal.text };
        let muted = if active {
            pal.on_primary.with_alpha(200)
        } else {
            pal.text_muted
        };
        fill_rounded_rect(pm, x, y, w, h, 22.0, bg);
        icon(pm, x + 26.0, y + h * 0.5, fg);
        self.draw_text(pm, title, x + 46.0, y + 18.0, 12.2, true, fg, w - 52.0);
        self.draw_text(pm, sub, x + 46.0, y + 36.0, 10.5, false, muted, w - 52.0);
    }

    fn draw_expressive_slider<F: FnOnce(&mut Pixmap, f32, f32, Color)>(
        &self,
        pm: &mut Pixmap,
        rect: &RectF,
        label: &str,
        value: f32,
        pal: &Palette,
        icon: F,
    ) {
        let v = value.clamp(0.0, 1.0);
        fill_rounded_rect(pm, rect.x, rect.y, rect.w, rect.h, 23.0, pal.surface);
        // Active fill bar (thick rounded pill inside)
        let pad = 4.0;
        let inner_w = rect.w - pad * 2.0;
        let inner_h = rect.h - pad * 2.0;
        let fill_w = (inner_w * v).max(inner_h);
        if v > 0.01 {
            fill_rounded_rect(pm, rect.x + pad, rect.y + pad, fill_w, inner_h, inner_h * 0.5, pal.primary);
        }
        let icon_col = if v > 0.14 { pal.on_primary } else { pal.text };
        icon(pm, rect.x + 26.0, rect.y + rect.h * 0.5, icon_col);

        let text_col = if v > 0.35 { pal.on_primary } else { pal.text };
        self.draw_text(pm, label, rect.x + 48.0, rect.y + 15.5, 13.0, true, text_col, 140.0);

        let pct = format!("{}%", (v * 100.0).round() as i32);
        let pct_col = if v > 0.90 { pal.on_primary } else { pal.text };
        self.draw_text_centered(pm, &pct, rect.x + rect.w - 30.0, rect.y + 16.0, 12.0, true, pct_col);
    }

    fn draw_tab_stats(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let gap = 10.0;
        let cw = (w - gap) * 0.5;
        let ch = (h - gap) * 0.5;

        // CPU
        self.draw_spark_card(
            pm,
            x,
            y,
            cw,
            ch,
            "CPU",
            &format!("{:.0}%", state.metrics.cpu_pct),
            &state.metrics.cpu_hist.values.iter().copied().collect::<Vec<_>>(),
            100.0,
            pal.primary,
            pal,
        );

        // GPU
        self.draw_spark_card(
            pm,
            x + cw + gap,
            y,
            cw,
            ch,
            "GPU",
            &format!("{:.0}%", state.metrics.gpu_pct),
            &state.metrics.gpu_hist.values.iter().copied().collect::<Vec<_>>(),
            100.0,
            pal.primary_soft,
            pal,
        );

        // Network RX / TX
        let net_txt = format!(
            "↓{:.0} ↑{:.0} КБ/с",
            state.metrics.net_rx_kbps, state.metrics.net_tx_kbps
        );
        self.draw_spark_card(
            pm,
            x,
            y + ch + gap,
            cw,
            ch,
            "Сеть",
            &net_txt,
            &state.metrics.net_hist.values.iter().copied().collect::<Vec<_>>(),
            state.metrics.net_peak_kbps.max(64.0),
            Color::rgb(0x3B, 0x82, 0xF6),
            pal,
        );

        // Battery
        let bat_txt = if state.metrics.has_battery {
            if state.metrics.battery_charging {
                format!("{}% · зарядка", state.metrics.battery_pct)
            } else {
                format!("{}%", state.metrics.battery_pct)
            }
        } else {
            "Сеть 220V".to_string()
        };
        let bat_col = if state.metrics.battery_charging {
            Color::rgb(0x2F, 0xB3, 0x6D)
        } else {
            pal.primary
        };
        self.draw_spark_card(
            pm,
            x + cw + gap,
            y + ch + gap,
            cw,
            ch,
            "Батарея",
            &bat_txt,
            &state.metrics.bat_hist.values.iter().copied().collect::<Vec<_>>(),
            100.0,
            bat_col,
            pal,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_spark_card(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        title: &str,
        value: &str,
        data: &[f32],
        max_val: f32,
        line_col: Color,
        pal: &Palette,
    ) {
        fill_rounded_rect(pm, x, y, w, h, 20.0, pal.surface);
        self.draw_text(pm, title, x + 14.0, y + 10.0, 11.5, true, pal.text_muted, 80.0);
        self.draw_text(pm, value, x + 14.0, y + 26.0, 13.0, true, pal.text, w - 24.0);

        let gx = x + 12.0;
        let gy = y + 48.0;
        let gw = w - 24.0;
        let gh = h - 58.0;
        if gw < 10.0 || gh < 10.0 || data.len() < 2 {
            return;
        }

        // Subtle chart frame
        fill_rounded_rect(pm, gx, gy, gw, gh, 8.0, pal.bg.with_alpha(120));

        let step = gw / (data.len() - 1) as f32;
        let mut pb_line = PathBuilder::new();
        let mut pb_fill = PathBuilder::new();

        for (i, &val) in data.iter().enumerate() {
            let norm = (val / max_val).clamp(0.0, 1.0);
            let px = gx + i as f32 * step;
            let py = gy + gh - norm * (gh - 4.0) - 2.0;
            if i == 0 {
                pb_line.move_to(px, py);
                pb_fill.move_to(px, gy + gh);
                pb_fill.line_to(px, py);
            } else {
                pb_line.line_to(px, py);
                pb_fill.line_to(px, py);
            }
        }
        pb_fill.line_to(gx + gw, gy + gh);
        pb_fill.close();

        if let Some(p) = pb_fill.finish() {
            let mut paint = Paint::default();
            paint.set_color(line_col.with_alpha(52).to_skia());
            paint.anti_alias = true;
            pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(p) = pb_line.finish() {
            let mut paint = Paint::default();
            paint.set_color(line_col.to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 2.0,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }

    fn draw_tab_shelf(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let gap = 10.0;
        let hw = (w - gap) * 0.5;

        // Left: Drag-and-Drop Shelf
        fill_rounded_rect(pm, x, y, hw, h, 20.0, pal.surface);
        self.draw_text(pm, "Полка (Drag & Drop)", x + 12.0, y + 10.0, 11.5, true, pal.text, hw - 70.0);
        if !state.shelf.is_empty() {
            fill_rounded_rect(pm, x + hw - 58.0, y + 8.0, 48.0, 18.0, 9.0, pal.surface_alt);
            self.draw_text_centered(pm, "Очист.", x + hw - 34.0, y + 11.5, 9.5, true, pal.danger);
            state.hit_zones.push(HitZone {
                rect: RectF::new(x + hw - 58.0, y + 8.0, 48.0, 18.0),
                action: Action::ClearShelf,
            });
        }

        if state.shelf.is_empty() {
            stroke_rounded_rect(pm, x + 12.0, y + 34.0, hw - 24.0, h - 46.0, 14.0, 1.5, pal.bg_border);
            draw_icon_file(pm, x + hw * 0.5, y + h * 0.5 - 6.0, 12.0, pal.primary_soft);
            self.draw_text_centered(pm, "Перетащите файлы сюда", x + hw * 0.5, y + h * 0.5 + 16.0, 10.8, false, pal.text_muted);
        } else {
            let mut ry = y + 32.0;
            for (i, item) in state.shelf.iter().take(5).enumerate() {
                fill_rounded_rect(pm, x + 10.0, ry, hw - 20.0, 26.0, 11.0, pal.surface_alt);
                self.draw_text(
                    pm,
                    &truncate_chars(&item.display_name, 20),
                    x + 20.0,
                    ry + 7.0,
                    11.0,
                    false,
                    pal.text,
                    hw - 66.0,
                );
                state.hit_zones.push(HitZone {
                    rect: RectF::new(x + 10.0, ry, hw - 48.0, 26.0),
                    action: Action::OpenShelfItem(i),
                });
                // Remove X button
                draw_icon_close(pm, x + hw - 22.0, ry + 13.0, 4.5, pal.danger);
                state.hit_zones.push(HitZone {
                    rect: RectF::new(x + hw - 36.0, ry, 26.0, 26.0),
                    action: Action::RemoveShelfItem(i),
                });
                ry += 30.0;
            }
        }

        // Right: Clipboard History
        let rx = x + hw + gap;
        fill_rounded_rect(pm, rx, y, hw, h, 20.0, pal.surface);
        self.draw_text(pm, "Буфер обмена", rx + 12.0, y + 10.0, 11.5, true, pal.text, hw - 70.0);
        if !state.clipboard_history.is_empty() {
            fill_rounded_rect(pm, rx + hw - 58.0, y + 8.0, 48.0, 18.0, 9.0, pal.surface_alt);
            self.draw_text_centered(pm, "Очист.", rx + hw - 34.0, y + 11.5, 9.5, true, pal.danger);
            state.hit_zones.push(HitZone {
                rect: RectF::new(rx + hw - 58.0, y + 8.0, 48.0, 18.0),
                action: Action::ClearClipboardHistory,
            });
        }

        if state.clipboard_history.is_empty() {
            self.draw_text_centered(pm, "История пуста", rx + hw * 0.5, y + h * 0.5 - 4.0, 11.5, false, pal.text_muted);
        } else {
            let mut ry = y + 32.0;
            for (i, clip) in state.clipboard_history.iter().take(5).enumerate() {
                fill_rounded_rect(pm, rx + 10.0, ry, hw - 20.0, 26.0, 11.0, pal.surface_alt);
                let single_line = clip.replace(['\r', '\n'], " ");
                self.draw_text(
                    pm,
                    &truncate_chars(&single_line, 24),
                    rx + 18.0,
                    ry + 7.0,
                    10.8,
                    false,
                    pal.text,
                    hw - 36.0,
                );
                state.hit_zones.push(HitZone {
                    rect: RectF::new(rx + 10.0, ry, hw - 20.0, 26.0),
                    action: Action::CopyClipItem(i),
                });
                ry += 30.0;
            }
        }
    }

    fn draw_tab_timer(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        state: &mut AppState,
        pal: &Palette,
    ) {
        let gap = 10.0;
        let lw = w * 0.58 - gap * 0.5;
        let rw = w - lw - gap;

        // Left: Countdown Timer with wavy sinusoidal progress bar
        fill_rounded_rect(pm, x, y, lw, h, 20.0, pal.surface);
        self.draw_text(pm, "Таймер", x + 14.0, y + 10.0, 12.0, true, pal.text_muted, 90.0);

        let time_col = if state.timer.finished_flash > 0.1 {
            pal.primary
        } else {
            pal.text
        };
        self.draw_text(
            pm,
            &fmt_mmss(state.timer.remaining_secs),
            x + 14.0,
            y + 28.0,
            26.0,
            true,
            time_col,
            180.0,
        );

        draw_wavy_progress(
            pm,
            x + 14.0,
            y + 72.0,
            lw - 28.0,
            state.timer.progress(),
            if state.timer.running { state.wave_phase } else { 0.0 },
            if state.timer.running { 4.2 } else { 1.4 },
            pal.primary,
            pal.track,
        );

        // Preset pills: 1м / 5м / 15м / +1м
        let presets: [(&str, Action); 4] = [
            ("1м", Action::TimerPreset(60)),
            ("5м", Action::TimerPreset(300)),
            ("15м", Action::TimerPreset(900)),
            ("+1м", Action::TimerAddMinute),
        ];
        let pw = (lw - 28.0 - 18.0) / 4.0;
        let mut px = x + 14.0;
        let py = y + 92.0;
        for (lbl, act) in presets {
            fill_rounded_rect(pm, px, py, pw, 28.0, 14.0, pal.surface_alt);
            self.draw_text_centered(pm, lbl, px + pw * 0.5, py + 8.0, 11.2, true, pal.text);
            state.hit_zones.push(HitZone {
                rect: RectF::new(px, py, pw, 28.0),
                action: act,
            });
            px += pw + 6.0;
        }

        // Start/Pause + Reset
        let by = y + h - 42.0;
        let bw = (lw - 34.0) * 0.62;
        fill_rounded_rect(pm, x + 14.0, by, bw, 32.0, 16.0, pal.primary);
        self.draw_text_centered(
            pm,
            if state.timer.running { "Пауза" } else { "Старт" },
            x + 14.0 + bw * 0.5,
            by + 9.5,
            12.0,
            true,
            pal.on_primary,
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(x + 14.0, by, bw, 32.0),
            action: Action::TimerStartPause,
        });

        let rbx = x + 20.0 + bw;
        let rbw = lw - 34.0 - bw;
        fill_rounded_rect(pm, rbx, by, rbw, 32.0, 16.0, pal.surface_alt);
        self.draw_text_centered(pm, "Сброс", rbx + rbw * 0.5, by + 9.5, 11.5, true, pal.text);
        state.hit_zones.push(HitZone {
            rect: RectF::new(rbx, by, rbw, 32.0),
            action: Action::TimerReset,
        });

        // Right: Stopwatch
        let sx = x + lw + gap;
        fill_rounded_rect(pm, sx, y, rw, h, 20.0, pal.surface);
        self.draw_text(pm, "Секундомер", sx + 14.0, y + 10.0, 12.0, true, pal.text_muted, 130.0);

        draw_scallop(
            pm,
            sx + rw * 0.5,
            y + 72.0,
            34.0,
            0.12,
            10,
            if state.stopwatch.running { state.anim_time * 0.8 } else { 0.0 },
            pal.surface_alt,
        );
        self.draw_text_centered(
            pm,
            &fmt_stopwatch(state.stopwatch.elapsed_secs),
            sx + rw * 0.5,
            y + 62.0,
            18.5,
            true,
            pal.text,
        );

        let sbw = (rw - 34.0) * 0.58;
        fill_rounded_rect(pm, sx + 14.0, by, sbw, 32.0, 16.0, pal.primary);
        self.draw_text_centered(
            pm,
            if state.stopwatch.running { "Пауза" } else { "Старт" },
            sx + 14.0 + sbw * 0.5,
            by + 9.5,
            11.5,
            true,
            pal.on_primary,
        );
        state.hit_zones.push(HitZone {
            rect: RectF::new(sx + 14.0, by, sbw, 32.0),
            action: Action::SwStartPause,
        });

        let srx = sx + 20.0 + sbw;
        let srw = rw - 34.0 - sbw;
        fill_rounded_rect(pm, srx, by, srw, 32.0, 16.0, pal.surface_alt);
        self.draw_text_centered(pm, "Сброс", srx + srw * 0.5, by + 9.5, 11.2, true, pal.text);
        state.hit_zones.push(HitZone {
            rect: RectF::new(srx, by, srw, 32.0),
            action: Action::SwReset,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Color,
        max_w: f32,
    ) {
        let Some(font) = (if bold { self.font_bold.as_ref() } else { self.font_reg.as_ref() }) else {
            return;
        };
        let mut pen_x = x;
        let baseline = y + size * 0.92;
        let pm_w = pm.width() as i32;
        let pm_h = pm.height() as i32;
        let data = pm.data_mut();

        for ch in text.chars() {
            let (metrics, bitmap) = font.rasterize(ch, size);
            if pen_x - x + metrics.advance_width > max_w {
                break;
            }
            let gx = pen_x.round() as i32 + metrics.xmin;
            let gy = baseline.round() as i32 - metrics.height as i32 - metrics.ymin;

            for row in 0..metrics.height {
                let dy = gy + row as i32;
                if dy < 0 || dy >= pm_h {
                    continue;
                }
                for col in 0..metrics.width {
                    let dx = gx + col as i32;
                    if dx < 0 || dx >= pm_w {
                        continue;
                    }
                    let cov = bitmap[row * metrics.width + col] as f32 / 255.0;
                    if cov <= 0.005 {
                        continue;
                    }
                    let sa = (color.a as f32 / 255.0) * cov;
                    let idx = ((dy * pm_w + dx) * 4) as usize;
                    blend_premul_pixel(&mut data[idx..idx + 4], color.r, color.g, color.b, sa);
                }
            }
            pen_x += metrics.advance_width;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_centered(
        &self,
        pm: &mut Pixmap,
        text: &str,
        cx: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Color,
    ) {
        let Some(font) = (if bold { self.font_bold.as_ref() } else { self.font_reg.as_ref() }) else {
            return;
        };
        let total_w: f32 = text
            .chars()
            .map(|ch| font.metrics(ch, size).advance_width)
            .sum();
        self.draw_text(pm, text, cx - total_w * 0.5, y, size, bold, color, total_w + 16.0);
    }
}

fn blend_premul_pixel(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: f32) {
    let inv = 1.0 - sa;
    let pr = (sr as f32) * sa;
    let pg = (sg as f32) * sa;
    let pb = (sb as f32) * sa;
    let da = dst[3] as f32 / 255.0;
    dst[0] = (pr + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (pg + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (pb + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = ((sa + da * inv) * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_rounded_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    if let Some(p) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    color: Color,
) {
    if let Some(p) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    fill_rounded_rect(pm, cx - r, cy - r, r * 2.0, r * 2.0, r, color);
}

/// Signature Material 3 Expressive scalloped "cookie" badge
#[allow(clippy::too_many_arguments)]
fn draw_scallop(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    amp_ratio: f32,
    lobes: usize,
    rotation: f32,
    color: Color,
) {
    let steps = 72;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let theta = (i as f32 / steps as f32) * 2.0 * PI;
        let r = radius * (1.0 + amp_ratio * (lobes as f32 * theta).cos());
        let a = theta + rotation;
        let px = cx + r * a.cos();
        let py = cy + r * a.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_rotated_round_square(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    half: f32,
    corner: f32,
    angle_rad: f32,
    color: Color,
) {
    if let Some(p) = rounded_rect_path(-half, -half, half * 2.0, half * 2.0, corner) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let tf = Transform::from_rotate(angle_rad.to_degrees()).post_translate(cx, cy);
        pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
    }
}

/// 4-point curved sparkle (`✦`)
fn draw_sparkle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    let inner = r * 0.28;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.quad_to(cx + inner, cy - inner, cx + r, cy);
    pb.quad_to(cx + inner, cy + inner, cx, cy + r);
    pb.quad_to(cx - inner, cy + inner, cx - r, cy);
    pb.quad_to(cx - inner, cy - inner, cx, cy - r);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Material 3 Expressive wavy sinusoidal progress slider
#[allow(clippy::too_many_arguments)]
fn draw_wavy_progress(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    progress: f32,
    phase: f32,
    amp: f32,
    active_col: Color,
    track_col: Color,
) {
    let p = progress.clamp(0.0, 1.0);
    let active_w = w * p;

    // Inactive straight track
    if active_w < w - 4.0 {
        let mut pb = PathBuilder::new();
        pb.move_to(x + active_w + 4.0, y);
        pb.line_to(x + w, y);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(track_col.to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 4.5,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    // Active wavy sinusoidal segment
    if active_w > 3.0 {
        let mut pb = PathBuilder::new();
        let segs = (active_w / 3.0).ceil().max(8.0) as usize;
        for i in 0..=segs {
            let lx = (i as f32 / segs as f32) * active_w;
            let wy = y + (lx * 0.16 - phase).sin() * amp;
            if i == 0 {
                pb.move_to(x + lx, wy);
            } else {
                pb.line_to(x + lx, wy);
            }
        }
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(active_col.to_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 4.5,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    // Vertical pill thumb
    fill_rounded_rect(pm, x + active_w - 2.5, y - 9.0, 5.0, 18.0, 2.5, active_col);
}

// --- Clean vector geometric icons (NO colorful emojis!) ---

fn draw_icon_play(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.65, cy - r * 0.85);
    pb.line_to(cx + r * 0.85, cy);
    pb.line_to(cx - r * 0.65, cy + r * 0.85);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_icon_pause(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_rounded_rect(pm, cx - r * 0.68, cy - r * 0.82, r * 0.45, r * 1.64, 2.0, col);
    fill_rounded_rect(pm, cx + r * 0.23, cy - r * 0.82, r * 0.45, r * 1.64, 2.0, col);
}

fn draw_icon_next(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    draw_icon_play(pm, cx - r * 0.25, cy, r * 0.72, col);
    fill_rounded_rect(pm, cx + r * 0.45, cy - r * 0.68, 2.6, r * 1.36, 1.3, col);
}

fn draw_icon_prev(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r * 0.65, cy - r * 0.68);
    pb.line_to(cx - r * 0.35, cy);
    pb.line_to(cx + r * 0.65, cy + r * 0.68);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    fill_rounded_rect(pm, cx - r * 0.72, cy - r * 0.68, 2.6, r * 1.36, 1.3, col);
}

fn draw_icon_note(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_circle(pm, cx - r * 0.32, cy + r * 0.45, r * 0.38, col);
    fill_rounded_rect(pm, cx - r * 0.05, cy - r * 0.72, r * 0.24, r * 1.18, 1.0, col);
    fill_rounded_rect(pm, cx - r * 0.05, cy - r * 0.72, r * 0.68, r * 0.26, 1.0, col);
}

fn draw_icon_wifi(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let stroke = Stroke {
        width: 2.0,
        line_cap: LineCap::Round,
        ..Default::default()
    };
    let mut paint = Paint::default();
    paint.set_color(col.to_skia());
    paint.anti_alias = true;

    for scale in [0.55f32, 0.95f32] {
        let rr = r * scale;
        let mut pb = PathBuilder::new();
        pb.move_to(cx - rr, cy + r * 0.15 - rr * 0.35);
        pb.quad_to(cx, cy - rr * 1.05, cx + rr, cy + r * 0.15 - rr * 0.35);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }
    fill_circle(pm, cx, cy + r * 0.45, 2.0, col);
}

fn draw_icon_bt(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.45, cy - r * 0.4);
    pb.line_to(cx + r * 0.48, cy + r * 0.42);
    pb.line_to(cx, cy + r * 0.92);
    pb.line_to(cx, cy - r * 0.92);
    pb.line_to(cx + r * 0.48, cy - r * 0.42);
    pb.line_to(cx - r * 0.45, cy + r * 0.4);
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.9,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_icon_speaker(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color, muted: bool) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.8, cy - r * 0.35);
    pb.line_to(cx - r * 0.35, cy - r * 0.35);
    pb.line_to(cx + r * 0.18, cy - r * 0.8);
    pb.line_to(cx + r * 0.18, cy + r * 0.8);
    pb.line_to(cx - r * 0.35, cy + r * 0.35);
    pb.line_to(cx - r * 0.8, cy + r * 0.35);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let stroke = Stroke {
        width: 1.8,
        line_cap: LineCap::Round,
        ..Default::default()
    };
    let mut paint = Paint::default();
    paint.set_color(col.to_skia());
    paint.anti_alias = true;
    if muted {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + r * 0.4, cy - r * 0.38);
        pb.line_to(cx + r * 0.95, cy + r * 0.38);
        pb.move_to(cx + r * 0.95, cy - r * 0.38);
        pb.line_to(cx + r * 0.4, cy + r * 0.38);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    } else {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + r * 0.48, cy - r * 0.45);
        pb.quad_to(cx + r * 0.95, cy, cx + r * 0.48, cy + r * 0.45);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_icon_sun(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    fill_circle(pm, cx, cy, r * 0.46, col);
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = (i as f32) * PI * 0.25;
        pb.move_to(cx + a.cos() * r * 0.72, cy + a.sin() * r * 0.72);
        pb.line_to(cx + a.cos() * r * 1.0, cy + a.sin() * r * 1.0);
    }
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.8,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_icon_bolt(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r * 0.15, cy - r);
    pb.line_to(cx - r * 0.65, cy + r * 0.08);
    pb.line_to(cx + r * 0.05, cy + r * 0.08);
    pb.line_to(cx - r * 0.15, cy + r);
    pb.line_to(cx + r * 0.65, cy - r * 0.08);
    pb.line_to(cx - r * 0.05, cy - r * 0.08);
    pb.close();
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn draw_icon_file(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    stroke_rounded_rect(pm, cx - r * 0.65, cy - r * 0.85, r * 1.3, r * 1.7, 3.0, 2.0, col);
    fill_rounded_rect(pm, cx - r * 0.35, cy - r * 0.25, r * 0.7, 2.0, 1.0, col);
    fill_rounded_rect(pm, cx - r * 0.35, cy + r * 0.15, r * 0.7, 2.0, 1.0, col);
}

fn draw_icon_close(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r, cy - r);
    pb.line_to(cx + r, cy + r);
    pb.move_to(cx + r, cy - r);
    pb.line_to(cx - r, cy + r);
    if let Some(p) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(col.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 2.0,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn fmt_mmss(secs: f32) -> String {
    let s = secs.ceil().max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fmt_stopwatch(secs: f32) -> String {
    let total_ds = (secs.max(0.0) * 10.0) as u64;
    let ds = total_ds % 10;
    let total_s = total_ds / 10;
    format!("{:02}:{:02}.{}", total_s / 60, total_s % 60, ds)
}
