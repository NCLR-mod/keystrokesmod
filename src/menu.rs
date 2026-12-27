//! 模组设置界面（模组屏幕）：照原版 KeystrokesMod v7 的菜单样式——
//! 左边是按键显示的实时预览（可以直接拖它调整位置），右边是两列原版按钮，每项直接写
//! 「名称：当前值」，点一下切换（右键往回切）；缩放用原版滑块。按钮一律走原版
//! `widget_button`，滑块/滑块把手用原版 `gui/sprites/widget/slider*` 贴图。
//! 项数多、屏幕矮时自动分页，底栏放「上一页 / 下一页 / 关闭」。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use mod_api::text::TextStyle;
use mod_api::{
    ClientHost, DrawContext, Flow, GuiRenderPostEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ScreenView, SoundPlay, Text, TouchInputEvent,
};

use crate::hud::PreviewLayout;
use crate::menu_data::{MOD_ID, ROWS, TITLE};

/// 一行设置的控件类型。
#[derive(Clone, Copy)]
pub enum Kind {
    /// 开关。
    Toggle,
    /// 多选一（点一下换下一个）。
    Choice(&'static [&'static str]),
    /// 菜单按键（选项来自 `hotkey::KEYS`）。
    Key,
    /// 自定义按键（同样来自 `hotkey::KEYS`，第 0 项显示为「无」）。
    CustomKey,
    /// 数值滑块。
    Range { min: f64, max: f64, step: f64 },
    /// 颜色（点一下换下一个预设色）。
    Color,
}

/// 一行设置的默认值（注册 `SettingSpec` 时用；界面上读的是玩家改过的值）。
#[derive(Clone, Copy)]
pub enum Def {
    Bool(bool),
    Num(f64),
    Color(u32),
    Choice(usize),
}

pub struct Row {
    pub key: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub def: Def,
}

pub struct Section {
    pub name: &'static str,
    pub start: usize,
    pub len: usize,
}

const ACT_CLOSE: u32 = 901;
const ACT_PREV: u32 = 902;
const ACT_NEXT: u32 = 903;
const K_TOGGLE: u32 = 1;
const K_SLIDER: u32 = 2;
const K_CHOICE: u32 = 3;
const K_COLOR: u32 = 4;
const K_KEY: u32 = 5;

const SPR_SLIDER: &str = "gui/sprites/widget/slider";
const SPR_SLIDER_HI: &str = "gui/sprites/widget/slider_highlighted";
const SPR_HANDLE: &str = "gui/sprites/widget/slider_handle";
const SPR_HANDLE_HI: &str = "gui/sprites/widget/slider_handle_highlighted";

/// 颜色设置能轮换的预设色（原版调色板那几种够用）。
pub const PALETTE: &[u32] = &[
    0xFFFFFF, 0x000000, 0xFF5555, 0x55FF55, 0x5555FF, 0xFFFF55, 0x55FFFF, 0xFF55FF, 0xFFAA00,
    0xAAAAAA, 0x555555, 0x00AAFF, 0xAA00FF, 0x00FFAA, 0xFF00AA, 0x88FF88,
];

struct Hit {
    rect: [f32; 4],
    act: u32,
}

struct SliderDrag(usize, [f32; 4]);

/// 左侧预览里拖动 HUD 的状态。
#[derive(Clone, Copy)]
struct PreviewDrag {
    pointer: [f32; 2],
    start: [f32; 2],
    inner: [f32; 4],
    prev_px: [f32; 2],
    max_pos: [f32; 2],
}

static HITS: Mutex<Vec<Hit>> = Mutex::new(Vec::new());
static SLIDER_DRAG: Mutex<Option<SliderDrag>> = Mutex::new(None);
static PREVIEW: Mutex<Option<PreviewLayout>> = Mutex::new(None);
static PREVIEW_DRAG: Mutex<Option<PreviewDrag>> = Mutex::new(None);
static PAGE: AtomicU32 = AtomicU32::new(0);
static CLOSE_REQ: AtomicU32 = AtomicU32::new(0);
/// 最近一次画面尺寸（GUI 像素）：触屏点是 0..1 的比例，要用它换算。
static GUI_SIZE: Mutex<[f32; 2]> = Mutex::new([0.0, 0.0]);

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn click(host: &dyn ClientHost) {
    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
}

fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]
}

/// 把一行设置翻译成注册用的 `SettingSpec`。
pub fn spec_of(row: &Row) -> mod_api::SettingSpec {
    use mod_api::SettingSpec;
    match row.kind {
        Kind::Toggle => SettingSpec::toggle(row.key, row.name, matches!(row.def, Def::Bool(true))),
        Kind::Choice(options) => {
            let def = match row.def {
                Def::Choice(i) => i,
                _ => 0,
            };
            SettingSpec::choice(row.key, row.name, options.iter().copied(), def)
        }
        Kind::Key => SettingSpec::choice(
            row.key,
            row.name,
            crate::hotkey::KEYS.iter().map(|k| k.1),
            0,
        ),
        Kind::CustomKey => SettingSpec::choice(
            row.key,
            row.name,
            crate::hotkey::KEYS.iter().enumerate().map(|(i, k)| if i == 0 { "无" } else { k.1 }),
            0,
        ),
        Kind::Range { min, max, step } => {
            let def = match row.def {
                Def::Num(v) => v,
                _ => min,
            };
            SettingSpec::range(row.key, row.name, min, max, step, def)
        }
        Kind::Color => {
            let def = match row.def {
                Def::Color(c) => c,
                _ => 0xFFFFFF,
            };
            SettingSpec::color(row.key, row.name, def)
        }
    }
}

/// 是不是本模组自己的屏幕。
fn ours(host: &dyn ClientHost, screen: &ScreenView<'_>) -> bool {
    screen.id == "mod" && host.mod_screen() == Some(MOD_ID)
}

fn fmt_num(v: f64, step: f64) -> String {
    if step < 0.5 {
        format!("{}%", (v * 100.0).round() as i64)
    } else if (v - v.round()).abs() < 1e-6 && step >= 1.0 {
        format!("{}", v.round() as i64)
    } else if step >= 0.1 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

fn fit(draw: &dyn DrawContext, text: &str, max_w: f32) -> String {
    if draw.text_width(text) <= max_w {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut probe = out.clone();
        probe.push(ch);
        probe.push('…');
        if draw.text_width(&probe) > max_w {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

fn norm(v: f64, min: f64, max: f64) -> f32 {
    if !(max > min) {
        return 0.0;
    }
    (((v - min) / (max - min)).clamp(0.0, 1.0)) as f32
}

fn from_x(rect: [f32; 4], mx: f32, min: f64, max: f64, step: f64) -> f64 {
    let span = (rect[2] - 8.0).max(1.0);
    let t = ((mx - rect[0] - 4.0) / span).clamp(0.0, 1.0) as f64;
    let raw = min + t * (max - min);
    let stepped = (raw / step).round() * step;
    (stepped.clamp(min, max) * 1000.0).round() / 1000.0
}

fn apply_slider(host: &dyn ClientHost, key: &str, rect: [f32; 4], mx: f32, min: f64, max: f64, step: f64) {
    let v = from_x(rect, mx, min, max, step);
    let txt = fmt_num_raw(v, step);
    if host.setting_f64(key) != Some(v) {
        host.set_setting(MOD_ID, key, &txt);
    }
}

/// 写设置用的纯数字串（不带百分号）。
fn fmt_num_raw(v: f64, _step: f64) -> String {
    format!("{v:.3}")
}

fn cycle_color(host: &dyn ClientHost, key: &str) {
    let cur = host.setting_color(key).unwrap_or(0xFFFFFF);
    let idx = PALETTE.iter().position(|c| *c == cur).unwrap_or(0);
    let next = PALETTE[(idx + 1) % PALETTE.len()];
    host.set_setting(MOD_ID, key, &format!("#{next:06x}"));
}

fn cycle_choice(host: &dyn ClientHost, key: &str, options: &[&str], back: bool) {
    let cur = (host.setting_choice(key).unwrap_or(0) as usize).min(options.len().saturating_sub(1));
    let n = options.len().max(1);
    let next = if back { (cur + n - 1) % n } else { (cur + 1) % n };
    host.set_setting(MOD_ID, key, &next.to_string());
}

// ---------------------------------------------------------------- 位置（拖动）

fn write_pos(host: &dyn ClientHost, pos: [f32; 2]) {
    if !host.setting_bool("freepos").unwrap_or(false) {
        host.set_setting(MOD_ID, "freepos", "true");
    }
    let ox = host.setting_f64("posx").unwrap_or(-1.0);
    let oy = host.setting_f64("posy").unwrap_or(-1.0);
    if (ox - pos[0] as f64).abs() > 0.001 {
        host.set_setting(MOD_ID, "posx", &format!("{:.4}", pos[0]));
    }
    if (oy - pos[1] as f64).abs() > 0.001 {
        host.set_setting(MOD_ID, "posy", &format!("{:.4}", pos[1]));
    }
}

fn current_pos(host: &dyn ClientHost) -> [f32; 2] {
    if host.setting_bool("freepos").unwrap_or(false) {
        [
            host.setting_f64("posx").unwrap_or(0.70) as f32,
            host.setting_f64("posy").unwrap_or(0.05) as f32,
        ]
    } else {
        crate::hud::current_pos().unwrap_or([0.70, 0.05])
    }
}

fn start_preview_drag(host: &dyn ClientHost, p: [f32; 2], layout: &PreviewLayout) -> bool {
    let _ = host;
    if !inside(layout.preview_rect, p) {
        return false;
    }
    *lock(&PREVIEW_DRAG) = Some(PreviewDrag {
        pointer: p,
        start: current_pos(host),
        inner: layout.inner,
        prev_px: [layout.preview_rect[2], layout.preview_rect[3]],
        max_pos: layout.max_pos,
    });
    *lock(&SLIDER_DRAG) = None;
    true
}

fn update_preview_drag(host: &dyn ClientHost, p: [f32; 2]) -> bool {
    let Some(d) = *lock(&PREVIEW_DRAG) else {
        return false;
    };
    let range_x = (d.inner[2] - d.prev_px[0]).max(1.0);
    let range_y = (d.inner[3] - d.prev_px[1]).max(1.0);
    let nx = d.start[0] + (p[0] - d.pointer[0]) / range_x * d.max_pos[0];
    let ny = d.start[1] + (p[1] - d.pointer[1]) / range_y * d.max_pos[1];
    let nx = nx.clamp(0.0, d.max_pos[0]);
    let ny = ny.clamp(0.0, d.max_pos[1]);
    write_pos(host, [nx, ny]);
    true
}

// ---------------------------------------------------------------- 绘制

fn color_square(rgb: u32) -> Text {
    let mut st = TextStyle::default();
    st.color = Some(format!("#{:06x}", rgb & 0xFFFFFF));
    Text::literal("■").with_style(st)
}

pub fn screen_render(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if !ours(host, event.screen) {
        return;
    }
    let draw = &mut *event.draw;
    let size = draw.size();
    *lock(&GUI_SIZE) = size;
    if size[0] < 60.0 || size[1] < 50.0 {
        return;
    }
    let mut hits = lock(&HITS);
    hits.clear();

    // 半透明黑板（和原版菜单一样让世界变暗当背景）
    draw.fill([0.0, 0.0, size[0], size[1]], 0xA8000000);

    let margin = 8.0;
    let top = 6.0;
    let bottom_h = 24.0;

    // ---- 左侧：钥匙显示实时预览
    let panel_h = (size[1] - top - bottom_h).max(24.0);
    let max_pw = (size[0] - 170.0).max(86.0);
    let pw = (size[0] * 0.30).clamp(86.0, 170.0).min(max_pw);
    let panel = [margin, top, pw, panel_h];
    draw.fill(panel, 0x58000000);
    draw.fill([panel[0], panel[1], pw, 1.0], 0x40FFFFFF);
    draw.fill([panel[0], panel[1] + panel_h - 1.0, pw, 1.0], 0x40FFFFFF);
    draw.fill([panel[0], panel[1], 1.0, panel_h], 0x40FFFFFF);
    draw.fill([panel[0] + pw - 1.0, panel[1], 1.0, panel_h], 0x40FFFFFF);
    let hint = fit(draw, "按住预览拖动调位置", pw - 8.0);
    let hw = draw.text_width(&hint);
    draw.text(&hint, [panel[0] + (pw - hw) * 0.5, panel[1] + panel_h - 12.0], 0xFF9A9A9A, false);
    let inner = [panel[0] + 5.0, panel[1] + 5.0, pw - 10.0, panel_h - 22.0];
    let layout = crate::hud::preview(host, draw, inner);
    *lock(&PREVIEW) = Some(layout);

    // ---- 右侧：两列按钮
    let rx = panel[0] + pw + 8.0;
    let rw = (size[0] - rx - margin).max(60.0);
    let cols: usize = if rw >= 190.0 { 2 } else { 1 };
    let gap = 6.0;
    let colw = (rw - gap * (cols as f32 - 1.0)) / cols as f32;
    let bh = 20.0;
    let pitch = 22.0;
    let avail = (size[1] - top - bottom_h).max(20.0);
    let rows_per_col = (((avail - bh) / pitch).floor() as usize + 1).max(1);
    let per_page = rows_per_col * cols;
    let pages = ROWS.len().div_ceil(per_page).max(1);
    let page = (PAGE.load(Ordering::Relaxed) as usize).min(pages - 1);
    PAGE.store(page as u32, Ordering::Relaxed);

    for j in 0..per_page {
        let idx = page * per_page + j;
        let Some(row) = ROWS.get(idx) else {
            break;
        };
        let col = j / rows_per_col;
        let line = j % rows_per_col;
        if col >= cols {
            break;
        }
        let rect = [rx + col as f32 * (colw + gap), top + line as f32 * pitch, colw, bh];
        if rect[2] < 44.0 {
            continue;
        }
        let max_w = (rect[2] - 10.0).max(10.0);
        match row.kind {
            Kind::Toggle => {
                let on = host.setting_bool(row.key).unwrap_or(false);
                let label = format!("{}：{}", row.name, if on { "开" } else { "关" });
                let _ = draw.widget_button(rect, &Text::literal(label), true, on);
                hits.push(Hit { rect, act: K_TOGGLE * 10000 + idx as u32 });
            }
            Kind::Choice(options) => {
                let cur = (host.setting_choice(row.key).unwrap_or(0) as usize).min(options.len().saturating_sub(1));
                let val = options.get(cur).copied().unwrap_or("-");
                let label = fit(draw, &format!("{}：{}", row.name, val), max_w);
                let _ = draw.widget_button(rect, &Text::literal(label), true, false);
                hits.push(Hit { rect, act: K_CHOICE * 10000 + idx as u32 });
            }
            Kind::Key | Kind::CustomKey => {
                let cur = crate::hotkey::index_of(host, row.key);
                let val = if matches!(row.kind, Kind::CustomKey) && cur == 0 {
                    "无"
                } else {
                    crate::hotkey::KEYS.get(cur).map(|k| k.1).unwrap_or("-")
                };
                let label = fit(draw, &format!("{}：{}", row.name, val), max_w);
                let _ = draw.widget_button(rect, &Text::literal(label), true, false);
                hits.push(Hit { rect, act: K_KEY * 10000 + idx as u32 });
            }
            Kind::Color => {
                let rgb = host.setting_color(row.key).unwrap_or(0xFFFFFF);
                let text = Text::literal(format!("{}：", row.name)).append(color_square(rgb));
                let _ = draw.widget_button(rect, &text, true, false);
                hits.push(Hit { rect, act: K_COLOR * 10000 + idx as u32 });
            }
            Kind::Range { min, max, step } => {
                let cur = host.setting_f64(row.key).unwrap_or(min);
                let t = norm(cur, min, max);
                let dragging = matches!(*lock(&SLIDER_DRAG), Some(SliderDrag(i, _)) if i == idx);
                let hover = inside(rect, host.cursor());
                let (track, handle) = if dragging || hover {
                    (SPR_SLIDER_HI, SPR_HANDLE_HI)
                } else {
                    (SPR_SLIDER, SPR_HANDLE)
                };
                draw.gui_nine_slice(track, rect, 0xFFFF_FFFF);
                let hw = 8.0;
                // 把手在两头时留出完整宽度，不跑出按钮
                let hx = rect[0] + 1.0 + (t * (rect[2] - hw - 2.0)).floor();
                draw.gui_nine_slice(handle, [hx, rect[1] + 1.0, hw, rect[3] - 2.0], 0xFFFF_FFFF);
                let txt = fit(draw, &format!("{}：{}", row.name, fmt_num(cur, step)), max_w);
                let tw = draw.text_width(&txt);
                draw.text(&txt, [rect[0] + (rect[2] - tw) * 0.5, rect[1] + (rect[3] - 8.0) * 0.5], 0xFFFFFFFF, true);
                hits.push(Hit { rect, act: K_SLIDER * 10000 + idx as u32 });
            }
        }
    }

    // ---- 底栏：关闭 + 翻页
    let fy = (size[1] - margin - 18.0).max(2.0);
    let close = [rx, fy, 54.0, 18.0];
    let _ = draw.widget_button(close, &Text::literal("关闭"), true, false);
    hits.push(Hit { rect: close, act: ACT_CLOSE });
    if pages > 1 {
        let next = [size[0] - margin - 50.0, fy, 50.0, 18.0];
        let prev = [next[0] - 56.0, fy, 50.0, 18.0];
        let _ = draw.widget_button(
            prev,
            &Text::literal("上一页"),
            page > 0,
            false,
        );
        let _ = draw.widget_button(
            next,
            &Text::literal("下一页"),
            page + 1 < pages,
            false,
        );
        if page > 0 {
            hits.push(Hit { rect: prev, act: ACT_PREV });
        }
        if page + 1 < pages {
            hits.push(Hit { rect: next, act: ACT_NEXT });
        }
        let ptxt = format!("{}/{}", page + 1, pages);
        let tw = draw.text_width(&ptxt);
        draw.text(&ptxt, [prev[0] - tw - 6.0, fy + 5.0], 0xFFB0B0B0, false);
    }
    let _ = TITLE;
}

// ---------------------------------------------------------------- 交互

fn tap(host: &dyn ClientHost, act: u32, rect: [f32; 4], p: [f32; 2], back: bool) -> bool {
    if act == ACT_CLOSE {
        CLOSE_REQ.store(1, Ordering::Relaxed);
        return true;
    }
    if act == ACT_PREV {
        let cur = PAGE.load(Ordering::Relaxed);
        PAGE.store(cur.saturating_sub(1), Ordering::Relaxed);
        return true;
    }
    if act == ACT_NEXT {
        PAGE.store(PAGE.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
        return true;
    }
    let kind = act / 10000;
    let idx = (act % 10000) as usize;
    let Some(row) = ROWS.get(idx) else {
        return false;
    };
    match (kind, row.kind) {
        (K_TOGGLE, Kind::Toggle) => {
            let on = host.setting_bool(row.key).unwrap_or(false);
            host.set_setting(MOD_ID, row.key, if on { "false" } else { "true" });
            if row.key == "freepos" && !on {
                // 打开自由位置：从当前所在位置起步
                let pos = current_pos(host);
                host.set_setting(MOD_ID, "posx", &format!("{:.4}", pos[0]));
                host.set_setting(MOD_ID, "posy", &format!("{:.4}", pos[1]));
            }
            true
        }
        (K_CHOICE, Kind::Choice(options)) => {
            cycle_choice(host, row.key, options, back);
            if row.key == "corner" {
                // 选了角落停靠就回到按角落放
                host.set_setting(MOD_ID, "freepos", "false");
            }
            true
        }
        (K_KEY, Kind::Key | Kind::CustomKey) => {
            crate::hotkey::cycle_key(host, row.key, back);
            true
        }
        (K_COLOR, Kind::Color) => {
            cycle_color(host, row.key);
            true
        }
        (K_SLIDER, Kind::Range { min, max, step }) => {
            *lock(&SLIDER_DRAG) = Some(SliderDrag(idx, rect));
            apply_slider(host, row.key, rect, p[0], min, max, step);
            true
        }
        _ => false,
    }
}

fn find_hit(p: [f32; 2]) -> Option<([f32; 4], u32)> {
    let hits = lock(&HITS);
    hits.iter().find(|h| inside(h.rect, p)).map(|h| (h.rect, h.act))
}

pub fn screen_press(host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
    if !ours(host, event.screen) {
        return Flow::Continue;
    }
    let p = event.screen.mouse;
    if event.button == 0 {
        if let Some(layout) = *lock(&PREVIEW) {
            if start_preview_drag(host, p, &layout) {
                return Flow::Cancel;
            }
        }
    }
    if event.button == 1 {
        // 右键：多选一/按键行往回换（选项多时不用一直点）
        let Some((rect, act)) = find_hit(p) else {
            return Flow::Cancel;
        };
        let kind = act / 10000;
        if kind != K_CHOICE && kind != K_KEY {
            return Flow::Cancel;
        }
        click(host);
        let _ = tap(host, act, rect, p, true);
        return Flow::Cancel;
    }
    if event.button != 0 {
        return Flow::Continue;
    }
    let Some((rect, act)) = find_hit(p) else {
        return Flow::Cancel;
    };
    click(host);
    let _ = tap(host, act, rect, p, false);
    Flow::Cancel
}

pub fn screen_drag(host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
    if event.button != 0 || !ours(host, event.screen) {
        return Flow::Continue;
    }
    if update_preview_drag(host, event.screen.mouse) {
        return Flow::Cancel;
    }
    let Some(SliderDrag(idx, rect)) = *lock(&SLIDER_DRAG) else {
        return Flow::Continue;
    };
    let Some(row) = ROWS.get(idx) else {
        return Flow::Continue;
    };
    if let Kind::Range { min, max, step } = row.kind {
        apply_slider(host, row.key, rect, event.screen.mouse[0], min, max, step);
        return Flow::Cancel;
    }
    Flow::Continue
}

pub fn screen_release(_host: &dyn ClientHost, event: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
    if event.button != 0 {
        return Flow::Continue;
    }
    let dragged = lock(&PREVIEW_DRAG).take().is_some();
    let slid = lock(&SLIDER_DRAG).take().is_some();
    if dragged || slid {
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

pub fn screen_scroll(host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
    if !ours(host, event.screen) {
        return Flow::Continue;
    }
    let cur = PAGE.load(Ordering::Relaxed);
    let next = if event.scroll[1] < 0.0 {
        cur.saturating_add(1)
    } else if event.scroll[1] > 0.0 {
        cur.saturating_sub(1)
    } else {
        cur
    };
    PAGE.store(next, Ordering::Relaxed);
    *lock(&SLIDER_DRAG) = None;
    Flow::Cancel
}

/// 触屏：按/拖/抬直接操作控件和左侧预览，和鼠标同一套。
pub fn touch(host: &mut dyn ClientHost, event: &mut TouchInputEvent) -> Flow {
    if host.mod_screen() != Some(MOD_ID) {
        return Flow::Continue;
    }
    let size = *lock(&GUI_SIZE);
    if size[0] < 1.0 || size[1] < 1.0 {
        return Flow::Continue;
    }
    let at = [event.point[0] * size[0], event.point[1] * size[1]];
    match event.phase {
        0 => {
            if let Some(layout) = *lock(&PREVIEW) {
                if start_preview_drag(host, at, &layout) {
                    return Flow::Cancel;
                }
            }
            let Some((rect, act)) = find_hit(at) else {
                return Flow::Continue;
            };
            click(host);
            let _ = tap(host, act, rect, at, false);
            Flow::Cancel
        }
        1 => {
            if update_preview_drag(host, at) {
                return Flow::Cancel;
            }
            let Some(SliderDrag(idx, rect)) = *lock(&SLIDER_DRAG) else {
                return Flow::Continue;
            };
            let Some(row) = ROWS.get(idx) else {
                return Flow::Continue;
            };
            if let Kind::Range { min, max, step } = row.kind {
                apply_slider(host, row.key, rect, at[0], min, max, step);
                return Flow::Cancel;
            }
            Flow::Continue
        }
        _ => {
            let dragged = lock(&PREVIEW_DRAG).take().is_some();
            let slid = lock(&SLIDER_DRAG).take().is_some();
            if dragged || slid {
                Flow::Cancel
            } else {
                Flow::Continue
            }
        }
    }
}

/// 每 tick：拖滑块时跟光标、处理关闭请求、清掉关界面后残留的拖动。
pub fn tick(host: &mut dyn ClientHost) {
    if host.mod_screen() != Some(MOD_ID) {
        if SLIDER_DRAG.lock().map(|g| g.is_some()).unwrap_or(false) {
            *lock(&SLIDER_DRAG) = None;
        }
        if PREVIEW_DRAG.lock().map(|g| g.is_some()).unwrap_or(false) {
            *lock(&PREVIEW_DRAG) = None;
        }
    } else if PREVIEW_DRAG.lock().map(|g| g.is_some()).unwrap_or(false) {
        // 鼠标移动事件偶发不及时，用光标位置兜一下
        let cur = host.cursor();
        update_preview_drag(host, cur);
    } else if let Some(SliderDrag(idx, rect)) = *lock(&SLIDER_DRAG) {
        if let Some(row) = ROWS.get(idx) {
            if let Kind::Range { min, max, step } = row.kind {
                let cur = host.cursor();
                if cur[0] >= rect[0] - 32.0 && cur[0] <= rect[0] + rect[2] + 32.0 {
                    apply_slider(host, row.key, rect, cur[0], min, max, step);
                }
            }
        }
    }
    if CLOSE_REQ.swap(0, Ordering::Relaxed) == 1 {
        host.mod_screen_close(MOD_ID);
    }
}

/// 打开菜单；开起来就把这一下吃掉。
pub fn open(host: &mut dyn ClientHost) -> Flow {
    if host.mod_screen() == Some(MOD_ID) {
        host.mod_screen_close(MOD_ID);
        return Flow::Cancel;
    }
    if host.mod_screen_open(MOD_ID) {
        reset();
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// 只开不关（给固定按键用）：已经开着就什么也不做，避免和键位映射一起触发时开一下又关。
pub fn open_force(host: &mut dyn ClientHost) {
    if host.mod_screen() == Some(MOD_ID) {
        return;
    }
    if host.mod_screen_open(MOD_ID) {
        reset();
    }
}

fn reset() {
    *lock(&SLIDER_DRAG) = None;
    *lock(&PREVIEW_DRAG) = None;
    *lock(&PREVIEW) = None;
    lock(&HITS).clear();
    crate::hud::cancel_drag();
}

/// 菜单是否开着。
pub fn is_open(host: &dyn ClientHost) -> bool {
    host.mod_screen() == Some(MOD_ID)
}

/// 旧接口保留给 lib.rs 用（现在预览画在 `screen_render` 里）。
pub fn hud_preview(_host: &dyn ClientHost, _event: &mut GuiRenderPostEvent<'_>) {}