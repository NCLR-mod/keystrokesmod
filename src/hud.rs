//! 按键显示 HUD：外观沿用 Horizon 官方 `keystrokes`（3.0.1）的版式，功能项照
//! 原版 KeystrokesMod v7 的菜单补齐。
//!
//! 基础版式（基准单位，最后按「缩放」整体放大）：
//!   * 22×22 的键、键间 2 像素：上排 W，中间 A S D；
//!   * 鼠标键 LMB / RMB 并排各占一半宽，CPS 可画在键内第二行；
//!   * 空格条 10 像素高，中间一条 24×2 的横线；潜行键与自定义按键按文字行显示；
//!   * 下面是文字行：CPS 计数（CPS 不画在键上时）、点击计数器、FPS、潜行键、自定义按键；
//!   * 没按下：半透明黑底（0x78000000）+ 文字色带阴影；按下：亮底（0xB0FFFFFF）+ 按下文字色无阴影；
//!     松开后按「按下淡出时间」从按下态淡回普通态；「按键背景」关掉后只留文字；
//!     「Chroma」打开后文字按时间循环彩虹色。
//!
//! 画在 `render_gui_post` 钩子上（`event.draw` 的 fill/text_scaled/text_width +
//! `event.corners.place` 自动四角堆叠，F1 隐藏时引擎不回调）。
//!
//! CPS 计数：`mouse_button_pre` 记窗口左/右键按下；`render_frame_pre` 每帧补计 attack / use
//! 映射的上升沿（键盘、手柄触发的点击），1 秒滑动窗口；同一帧也用来数 FPS（最近 1 秒帧数）。
//! 自定义按键和潜行键的按下状态：原版映射看 `host.mapping`，任意按键从 `input_key` 事件记
//! 按下 / 松开。

use std::collections::VecDeque;
use std::sync::Mutex;

use mod_api::text::TextContent;
use mod_api::{
    ClientHost, Corner, DrawContext, Flow, InputKeyEvent, KeyAction, MouseButtonPreEvent,
    RenderGuiPostEvent, Text, TouchInputEvent,
};

use crate::hotkey;
use crate::menu_data::MOD_ID;

pub const ID: &str = MOD_ID;
/// 没按下：半透明黑底；按下：亮底（都是 ARGB）。
const BACKGROUND: u32 = 0x7800_0000;
const HELD: u32 = 0xB0FF_FFFF;
/// 基准尺寸（GUI 像素，缩放 1.0 时）。
const KEY: f32 = 22.0;
const GAP: f32 = 2.0;
/// 空格条高度。
const BAR: f32 = 10.0;
/// 一行文字占的高度。
const LINE: f32 = 10.0;
/// 整块宽度：3 个键宽 + 2 个间距。
const WIDTH: f32 = 3.0 * KEY + 2.0 * GAP;
/// 上两排读的移动映射。
const MOVES: [&str; 4] = ["key.forward", "key.left", "key.back", "key.right"];
/// 鼠标键读的映射：左键盒子的 attack、右键盒子的 use。
const BUTTONS: [&str; 2] = ["key.attack", "key.use"];
const SNEAK: &str = "key.sneak";
/// corner 设置的四项，按设置里的顺序。
pub const CORNERS: [Corner; 4] = [
    Corner::TopLeft,
    Corner::TopRight,
    Corner::BottomLeft,
    Corner::BottomRight,
];
/// corner 设置的选项文字（与菜单里一致）。
pub const CORNER_LABELS: [&str; 4] = ["左上", "右上", "左下", "右下"];
/// GLFW 左右键编号（`mouse_button_pre` 的 `button`）。
const GLFW_LEFT: i32 = 0;
const GLFW_RIGHT: i32 = 1;

/// 要跟踪「按下 / 淡出」的槽位。
const N_SLOTS: usize = 10;
const S_FWD: usize = 0;
const S_LEFT: usize = 1;
const S_BACK: usize = 2;
const S_RIGHT: usize = 3;
const S_JUMP: usize = 4;
const S_ATTACK: usize = 5;
const S_USE: usize = 6;
const S_SNEAK: usize = 7;
const S_CUSTOM1: usize = 8;
const S_CUSTOM2: usize = 9;

/// 读出来的一帧设置。
struct Style {
    scale: f32,
    show_mouse: bool,
    show_space: bool,
    show_sneak: bool,
    show_cps: bool,
    cps_btn: bool,
    click_mode: usize,
    show_fps: bool,
    key_bg: bool,
    text: u32,
    press: u32,
    chroma: bool,
    corner: usize,
    /// 自由位置（可拖动）：true 时用 `pos`（整块左上角占屏幕的比例），false 时按角落停靠。
    free: bool,
    pos: [f32; 2],
    custom: [Option<&'static str>; 2],
}

fn load_style(host: &dyn ClientHost) -> Style {
    let corner = host.setting_choice("corner").map_or(0, |i| i as usize).min(CORNERS.len() - 1);
    Style {
        scale: host.setting_f64("scale").unwrap_or(1.0).clamp(0.5, 2.0) as f32,
        show_mouse: host.setting_bool("mousekeys").unwrap_or(true),
        show_space: host.setting_bool("spacebar").unwrap_or(true),
        show_sneak: host.setting_bool("sneak").unwrap_or(true),
        show_cps: host.setting_bool("cps").unwrap_or(true),
        cps_btn: host.setting_bool("cpsbtn").unwrap_or(true),
        click_mode: host.setting_choice("clickcounter").unwrap_or(0).min(3) as usize,
        show_fps: host.setting_bool("fps").unwrap_or(true),
        key_bg: host.setting_bool("keybg").unwrap_or(true),
        text: host.setting_color("textcolor").unwrap_or(0xFFFFFF) & 0xFFFFFF,
        press: host.setting_color("presstext").unwrap_or(0x141414) & 0xFFFFFF,
        chroma: host.setting_bool("chroma").unwrap_or(false),
        corner,
        free: host.setting_bool("freepos").unwrap_or(false),
        pos: [
            host.setting_f64("posx").unwrap_or(0.70) as f32,
            host.setting_f64("posy").unwrap_or(0.05) as f32,
        ],
        custom: [hotkey::key_of(host, "customkey1"), hotkey::key_of(host, "customkey2")],
    }
}

/// 按下淡出时长（秒），按 `fade` 设置：0 关闭 / 1 快 / 2 正常 / 3 慢。
fn fade_secs(host: &dyn ClientHost) -> f64 {
    match host.setting_choice("fade").unwrap_or(1) {
        0 => 0.0,
        1 => 0.10,
        2 => 0.25,
        _ => 0.50,
    }
}

// ---------------------------------------------------------------- 颜色

fn mix_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |shift: u32| {
        let x = ((a >> shift) & 0xFF) as f32;
        let y = ((b >> shift) & 0xFF) as f32;
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn hsv360(h: f32) -> u32 {
    let h = h.rem_euclid(360.0);
    let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
    let (r, g, b) = match (h as i32) / 60 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    (f(r) << 16) | (f(g) << 8) | f(b)
}

/// 这一帧的颜色规则：`idx` 给 chroma 错开相位，`f` 是按下程度（1 按住 / 0 普通）。
struct Ctx {
    style: Style,
    now: f64,
}

impl Ctx {
    fn chroma_rgb(&self, idx: u32) -> u32 {
        let h = ((self.now * 0.18 + idx as f64 * 0.045).rem_euclid(1.0) * 360.0) as f32;
        hsv360(h) | 0xFF00_0000
    }

    fn ink(&self, idx: u32, f: f32) -> u32 {
        if self.style.chroma {
            return self.chroma_rgb(idx);
        }
        mix_argb(0xFF00_0000 | self.style.text, 0xFF00_0000 | self.style.press, f)
    }

    fn fill(&self, f: f32) -> Option<u32> {
        self.style.key_bg.then(|| mix_argb(BACKGROUND, HELD, f))
    }

    fn shadow(&self, f: f32) -> bool {
        f < 0.5
    }
}

// ---------------------------------------------------------------- 形状

/// 相对整块左上角的形状（基准单位，绘制时乘缩放）。
enum Shape {
    Fill([f32; 4], u32),
    Label {
        text: String,
        at: [f32; 2],
        argb: u32,
        shadow: bool,
    },
}

struct Snapshot {
    moves: [String; 4],
    sneak: String,
    custom: [Option<String>; 2],
    f: [f32; N_SLOTS],
    cps: Option<(u32, u32)>,
    totals: (u64, u64),
    fps: usize,
}

struct Painter<'a> {
    width: &'a dyn Fn(&str) -> f32,
    shapes: Vec<Shape>,
    /// 下一行文字的顶部（基准单位）。
    y: f32,
    /// 最宽的一行，决定整块宽度（靠右的角落才不会被屏幕边裁掉）。
    max_w: f32,
}

impl<'a> Painter<'a> {
    fn new(width: &'a dyn Fn(&str) -> f32) -> Self {
        Self { width, shapes: Vec::with_capacity(48), y: 0.0, max_w: WIDTH }
    }

    /// 一个键帽：按 `f` 画底和居中文字（1~2 行，行距 9）。
    fn key(&mut self, ctx: &Ctx, rect: [f32; 4], f: f32, idx: u32, lines: &[String]) {
        if let Some(fill) = ctx.fill(f) {
            self.shapes.push(Shape::Fill(rect, fill));
        }
        let ink = ctx.ink(idx, f);
        let shadow = ctx.shadow(f);
        let total = lines.len() as f32 * 9.0 - 1.0;
        for (i, line) in lines.iter().enumerate() {
            let tw = (self.width)(line);
            let at = [
                (rect[0] + (rect[2] - tw) * 0.5).round(),
                (rect[1] + (rect[3] - total) * 0.5).round() + i as f32 * 9.0,
            ];
            self.shapes.push(Shape::Label { text: line.clone(), at, argb: ink, shadow });
        }
    }

    /// 一行靠左的文字，往下推一行。
    fn line(&mut self, ctx: &Ctx, text: &str, idx: u32, f: f32) {
        let ink = ctx.ink(idx, f);
        let shadow = ctx.shadow(f);
        let tw = (self.width)(text);
        if tw > self.max_w {
            self.max_w = tw;
        }
        self.shapes.push(Shape::Label {
            text: text.to_owned(),
            at: [0.0, self.y],
            argb: ink,
            shadow,
        });
        self.y += LINE;
    }
}

/// 按当前设置拼出整块：返回（形状、宽、高），都是基准单位。
fn build(ctx: &Ctx, snap: &Snapshot, width: &dyn Fn(&str) -> f32) -> (Vec<Shape>, f32, f32) {
    let st = &ctx.style;
    let step = KEY + GAP;
    let mut p = Painter::new(width);
    // W，然后 A S D
    p.key(ctx, [step, 0.0, KEY, KEY], snap.f[S_FWD], 0, std::slice::from_ref(&snap.moves[0]));
    for (i, slot) in [S_LEFT, S_BACK, S_RIGHT].into_iter().enumerate() {
        p.key(
            ctx,
            [i as f32 * step, step, KEY, KEY],
            snap.f[slot],
            1 + i as u32,
            std::slice::from_ref(&snap.moves[1 + i]),
        );
    }
    let mut y = 2.0 * step;
    if st.show_mouse {
        let mw = (WIDTH - GAP) / 2.0;
        let (l_cps, r_cps) = snap.cps.unwrap_or((0, 0));
        let inside = st.show_cps && st.cps_btn;
        let l_lines: Vec<String> = if inside {
            vec!["LMB".to_string(), format!("{l_cps} CPS")]
        } else {
            vec!["LMB".to_string()]
        };
        let r_lines: Vec<String> = if inside {
            vec!["RMB".to_string(), format!("{r_cps} CPS")]
        } else {
            vec!["RMB".to_string()]
        };
        p.key(ctx, [0.0, y, mw, KEY], snap.f[S_ATTACK], 4, &l_lines);
        p.key(ctx, [mw + GAP, y, mw, KEY], snap.f[S_USE], 5, &r_lines);
        y += step;
    }
    if st.show_space {
        p.key(ctx, [0.0, y, WIDTH, BAR], snap.f[S_JUMP], 6, &[]);
        let bar = ctx.ink(6, snap.f[S_JUMP]);
        p.shapes.push(Shape::Fill([WIDTH / 2.0 - 12.0, y + 4.0, 24.0, 2.0], bar));
        y += BAR + GAP;
    }
    p.y = y;
    // CPS 没画在按键上时单独一行
    if st.show_cps && !(st.show_mouse && st.cps_btn) {
        let (l, r) = snap.cps.unwrap_or((0, 0));
        p.line(ctx, &format!("{l} CPS   {r} CPS"), 7, 0.0);
    }
    if st.click_mode > 0 {
        let (l, r) = snap.totals;
        let text = match st.click_mode {
            1 => format!("左键点击 {l}"),
            2 => format!("右键点击 {r}"),
            _ => format!("左键 {l}  右键 {r}"),
        };
        p.line(ctx, &text, 8, 0.0);
    }
    if st.show_fps {
        p.line(ctx, &format!("{} FPS", snap.fps), 9, 0.0);
    }
    if st.show_sneak {
        p.line(ctx, &snap.sneak, 10, snap.f[S_SNEAK]);
    }
    for i in 0..2 {
        if let Some(label) = &snap.custom[i] {
            p.line(ctx, label, 11 + i as u32, snap.f[S_CUSTOM1 + i]);
        }
    }
    let h = p.y.max(y);
    (p.shapes, p.max_w, h)
}

// ---------------------------------------------------------------- 状态

/// 最近一秒里左右键各点了几下 + 累计点击数。
#[derive(Default)]
pub struct Clicks {
    times: [VecDeque<f64>; 2],
    pressed: [bool; 2],
    was_down: [bool; 2],
    total: [u64; 2],
}

impl Clicks {
    const KEEP: usize = 64;

    fn add(&mut self, i: usize, now: f64) {
        self.total[i] += 1;
        let times = &mut self.times[i];
        if times.len() == Self::KEEP {
            times.pop_front();
        }
        times.push_back(now);
    }

    /// 窗口左键(0)/右键(1)按下了。
    pub fn press(&mut self, i: usize, now: f64) {
        self.add(i, now);
        self.pressed[i] = true;
    }

    /// 每帧一次：attack / use 映射的上升沿补计（键盘、手柄触发的也算），窗口按键优先配对。
    pub fn frame(&mut self, down: [bool; 2], now: f64) {
        let mut pressed = std::mem::take(&mut self.pressed);
        let went_down: [bool; 2] = std::array::from_fn(|i| down[i] && !self.was_down[i]);
        self.was_down = down;
        let unmatched: [bool; 2] =
            std::array::from_fn(|i| went_down[i] && !std::mem::take(&mut pressed[i]));
        for (i, _) in unmatched.iter().enumerate().filter(|(_, u)| **u) {
            if !std::mem::take(&mut pressed[1 - i]) {
                self.add(i, now);
            }
        }
    }

    /// 到 `now` 为止这一秒里左右键各几下。
    pub fn per_second(&mut self, now: f64) -> (u32, u32) {
        let [l, r] = self.times.each_mut().map(|times| {
            while times.front().is_some_and(|&t| now - t >= 1.0) {
                times.pop_front();
            }
            times.len() as u32
        });
        (l, r)
    }
}

/// 一个槽位的淡出状态：按住时 `down` 为真，松手时记下时间。
#[derive(Clone, Copy, Default)]
struct Edge {
    down: bool,
    last_up: f64,
}

#[derive(Default)]
struct Edges([Edge; N_SLOTS]);

impl Edges {
    /// 这一帧这个槽位的按下程度：按住 1，松手后在 `dur` 秒内从 1 淡到 0。
    fn fade(&mut self, i: usize, down: bool, now: f64, dur: f64) -> f32 {
        let e = &mut self.0[i];
        if down {
            e.down = true;
            return 1.0;
        }
        if e.down {
            e.down = false;
            e.last_up = now;
        }
        if dur <= 0.0 {
            return 0.0;
        }
        (1.0 - (now - e.last_up) / dur).clamp(0.0, 1.0) as f32
    }
}

/// 键名缓存：绑定不变就一直用，资源重载（换语言）清空。
#[derive(Default)]
pub struct Labels(Vec<(Text, String)>);

impl Labels {
    const KEEP: usize = 16;

    pub fn get(&self, label: &Text) -> Option<String> {
        self.0.iter().find(|(l, _)| l == label).map(|(_, n)| n.clone())
    }

    pub fn put(&mut self, label: Text, name: String) {
        if self.0.len() >= Self::KEEP {
            self.0.clear();
        }
        self.0.push((label, name));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Default)]
pub struct State {
    pub clicks: Clicks,
    pub labels: Labels,
    edges: Edges,
    /// 最近几帧的时间戳（算 FPS）。
    frames: VecDeque<f64>,
    /// 现在按着的原始按键名（自定义按键用）。
    keys_down: Vec<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut slot = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = slot.get_or_insert_with(State::default);
    f(state)
}

/// 游戏时钟的秒数。
fn now(host: &dyn ClientHost) -> f64 {
    host.millis() as f64 / 1000.0
}

/// 某个原版按键映射现在是不是按着（不查名字）。
fn down(host: &dyn ClientHost, name: &str) -> bool {
    matches!(host.mapping(name), Ok(Some(m)) if m.down)
}

/// 按键名转纯文本：字面量原样，翻译用游戏当前语言，按键绑定同理，再拼上子组件。
pub fn plain(text: &Text, translate: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    plain_into(text, translate, &mut out, 0);
    out
}

fn plain_into(
    text: &Text,
    translate: &dyn Fn(&str) -> Option<String>,
    out: &mut String,
    depth: u32,
) {
    if depth > 8 {
        return;
    }
    match &text.content {
        TextContent::Literal(s) => out.push_str(s),
        TextContent::Translatable {
            key,
            fallback,
            arguments,
        } => {
            let template = translate(key).or_else(|| fallback.clone()).unwrap_or_else(|| key.clone());
            let mut args = arguments.iter();
            let mut parts = template.split("%s");
            if let Some(first) = parts.next() {
                out.push_str(first);
            }
            for part in parts {
                if let Some(arg) = args.next() {
                    plain_into(arg, translate, out, depth + 1);
                }
                out.push_str(part);
            }
        }
        TextContent::Keybind(name) => {
            out.push_str(&translate(name).unwrap_or_else(|| name.clone()));
        }
        _ => {}
    }
    for child in &text.children {
        plain_into(child, translate, out, depth + 1);
    }
}

/// 一个原版映射：按下没有 + 按键显示名。
fn mapping(host: &dyn ClientHost, name: &str) -> (bool, String) {
    match host.mapping(name) {
        Ok(Some(m)) => {
            let cached = with_state(|s| s.labels.get(&m.label));
            let label = cached.unwrap_or_else(|| {
                let label = plain(&m.label, &|key| host.translate(key));
                with_state(|s| s.labels.put(m.label.clone(), label.clone()));
                label
            });
            (m.down, label)
        }
        _ => (false, String::new()),
    }
}

/// 自定义按键的显示名：优先游戏语言里的按键名，没有再退回英文短名。
fn key_label(host: &dyn ClientHost, key: &str) -> String {
    if let Some(t) = host.translate(key) {
        if !t.is_empty() {
            return t;
        }
    }
    short_key(key)
}

fn short_key(key: &str) -> String {
    let s = key.strip_prefix("key.keyboard.").unwrap_or(key);
    match s {
        "left.shift" => "LSHIFT".to_string(),
        "right.shift" => "RSHIFT".to_string(),
        "left.control" => "LCONTROL".to_string(),
        "right.control" => "RCONTROL".to_string(),
        "left.alt" => "LALT".to_string(),
        "right.alt" => "RALT".to_string(),
        "space" => "SPACE".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

/// `mouse_button_pre`：记窗口左/右键按下（只记左键和右键）；左键按在 HUD 上时改成拖动。
pub fn on_mouse_button(host: &dyn ClientHost, event: &MouseButtonPreEvent) -> Flow {
    // 拖动：只在本模组 HUD 显示、世界里、没开任何界面时生效
    if event.button == GLFW_LEFT && host.playing() && host.mod_screen().is_none()
        && host.setting_bool("enabled").unwrap_or(true)
    {
        if event.pressed {
            if let Some(b) = *lock(&HUD_BOX) {
                if inside(b.rect, host.cursor()) {
                    *lock(&DRAG) = Some(Drag { offset: [host.cursor()[0] - b.rect[0], host.cursor()[1] - b.rect[1]], touch: None });
                    return Flow::Cancel;
                }
            }
        } else if matches!(*lock(&DRAG), Some(d) if d.touch.is_none()) {
            *lock(&DRAG) = None;
            return Flow::Cancel;
        }
    }
    let i = match event.button {
        GLFW_LEFT => 0,
        GLFW_RIGHT => 1,
        _ => return Flow::Continue,
    };
    if event.pressed && host.playing() && host.on(ID) {
        let t = now(host);
        with_state(|s| s.clicks.press(i, t));
    }
    Flow::Continue
}

/// `input_key`：记原始按键的按下 / 松开（自定义按键用）。
pub fn on_input_key(host: &dyn ClientHost, event: &InputKeyEvent<'_>) {
    if !host.on(ID) {
        return;
    }
    let key = event.key;
    with_state(|s| match event.action {
        KeyAction::Press | KeyAction::Repeat => {
            if !s.keys_down.iter().any(|x| x == key) {
                s.keys_down.push(key.to_string());
            }
        }
        KeyAction::Release => s.keys_down.retain(|x| x != key),
    });
}

/// `client_tick_pre`：不在世界里就清掉按住的原始按键，免得卡在高亮。
pub fn on_tick(host: &dyn ClientHost) {
    if !host.playing() {
        with_state(|s| s.keys_down.clear());
    }
}

/// `render_frame_pre`：每帧补计 attack / use 映射的上升沿，并记帧时间戳算 FPS。
pub fn on_frame_pre(host: &dyn ClientHost) {
    if !host.on(ID) {
        return;
    }
    let now = now(host);
    let playing = host.playing();
    let held = BUTTONS.map(|name| playing && down(host, name));
    with_state(|s| {
        s.clicks.frame(held, now);
        let frames = &mut s.frames;
        frames.push_back(now);
        while frames.front().is_some_and(|&t| now - t > 2.0) {
            frames.pop_front();
        }
    });
}

/// `client_resources_reloaded`：换语言 / 重载资源后键名重新取。
pub fn on_resources_reloaded() {
    with_state(|s| s.labels.clear());
}

// ---------------------------------------------------------------- 拖动 / 定位

/// 最近一帧 HUD 在屏幕上的矩形（GUI 像素）和整屏尺寸，用于命中判断。
#[derive(Clone, Copy)]
struct HudBox {
    rect: [f32; 4],
    size: [f32; 2],
}

#[derive(Clone, Copy)]
struct Drag {
    /// 指针相对整块左上角的偏移（GUI 像素）。
    offset: [f32; 2],
    /// `None` = 鼠标（看 `host.cursor()`）；`Some(id)` = 那根手指。
    touch: Option<u64>,
}

static HUD_BOX: Mutex<Option<HudBox>> = Mutex::new(None);
static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]
}

/// 把整块左上角（GUI 像素）换算成 0..1 比例；超出屏幕的部分夹回屏幕里。
fn clamp_norm(pos: [f32; 2], size: [f32; 2], hw: f32, hh: f32) -> [f32; 2] {
    if size[0] < 1.0 || size[1] < 1.0 {
        return pos;
    }
    let x = pos[0].clamp(0.0, (size[0] - hw).max(0.0));
    let y = pos[1].clamp(0.0, (size[1] - hh).max(0.0));
    [x / size[0], y / size[1]]
}

/// 写位置设置（只在变化明显时写，免得拖动时每帧刷设置）。
fn save_pos(host: &dyn ClientHost, pos: [f32; 2]) {
    let old_x = host.setting_f64("posx").unwrap_or(-1.0);
    let old_y = host.setting_f64("posy").unwrap_or(-1.0);
    if !host.setting_bool("freepos").unwrap_or(false) {
        host.set_setting(MOD_ID, "freepos", "true");
    }
    if (old_x - pos[0] as f64).abs() > 0.0015 {
        host.set_setting(MOD_ID, "posx", &format!("{:.4}", pos[0]));
    }
    if (old_y - pos[1] as f64).abs() > 0.0015 {
        host.set_setting(MOD_ID, "posy", &format!("{:.4}", pos[1]));
    }
}

/// 指针位置换算成夹在屏幕内的整块左上角比例。
fn follow_pointer(offset: [f32; 2], pointer: [f32; 2], size: [f32; 2], hw: f32, hh: f32) -> [f32; 2] {
    clamp_norm([pointer[0] - offset[0], pointer[1] - offset[1]], size, hw, hh)
}

/// 当前 HUD 的左上角比例（给菜单「自由位置」打开时做起点）。
pub fn current_pos() -> Option<[f32; 2]> {
    let b = (*lock(&HUD_BOX))?;
    if b.size[0] < 1.0 || b.size[1] < 1.0 {
        return None;
    }
    Some(clamp_norm([b.rect[0], b.rect[1]], b.size, b.rect[2], b.rect[3]))
}

/// 菜单开着时画预览用：预览里拖动同样改位置。
#[derive(Clone, Copy)]
pub struct PreviewLayout {
    /// 预览面板内部可用区域（GUI 像素）。
    pub inner: [f32; 4],
    /// HUD 在预览面板里实际画出来的矩形。
    pub preview_rect: [f32; 4],
    /// HUD 实际缩放后的整块尺寸。
    pub real_px: [f32; 2],
    /// 左上角比例允许的最大值（对应贴到屏幕右下角）。
    pub max_pos: [f32; 2],
}

/// `touch_input`（世界里，菜单没开）：手指按在按键显示上就拖它，改位置；没按在 HUD 上的手指不动，留给游戏。
pub fn on_touch(host: &mut dyn ClientHost, event: &mut TouchInputEvent) -> Flow {
    if !host.playing() || !host.setting_bool("enabled").unwrap_or(true) {
        return Flow::Continue;
    }
    let Some(b) = *lock(&HUD_BOX) else {
        return Flow::Continue;
    };
    if b.size[0] < 1.0 || b.size[1] < 1.0 {
        return Flow::Continue;
    }
    let p = [event.point[0] * b.size[0], event.point[1] * b.size[1]];
    match event.phase {
        0 => {
            if inside(b.rect, p) {
                let offset = [p[0] - b.rect[0], p[1] - b.rect[1]];
                *lock(&DRAG) = Some(Drag { offset, touch: Some(event.id) });
                Flow::Cancel
            } else {
                Flow::Continue
            }
        }
        1 => {
            let Some(d) = *lock(&DRAG) else {
                return Flow::Continue;
            };
            if d.touch != Some(event.id) {
                return Flow::Continue;
            }
            let pos = follow_pointer(d.offset, p, b.size, b.rect[2], b.rect[3]);
            save_pos(host, pos);
            Flow::Cancel
        }
        _ => {
            let mut g = lock(&DRAG);
            if matches!(*g, Some(d) if d.touch == Some(event.id)) {
                *g = None;
                Flow::Cancel
            } else {
                Flow::Continue
            }
        }
    }
}

/// 菜单退出时清掉悬着的拖动状态。
pub fn cancel_drag() {
    *lock(&DRAG) = None;
    *lock(&HUD_BOX) = None;
}

// ---------------------------------------------------------------- 每帧拼装

fn gather(host: &dyn ClientHost, style: &Style) -> (Ctx, Snapshot) {
    let now = now(host);
    let mv = MOVES.map(|n| mapping(host, n));
    let attack = down(host, BUTTONS[0]);
    let use_ = down(host, BUTTONS[1]);
    let jump = down(host, "key.jump");
    let sneak = mapping(host, SNEAK);
    let custom_down: [bool; 2] = std::array::from_fn(|i| {
        style.custom[i].is_some_and(|k| with_state(|s| s.keys_down.iter().any(|x| x == k)))
    });
    let d = [
        mv[0].0,
        mv[1].0,
        mv[2].0,
        mv[3].0,
        jump,
        attack,
        use_,
        sneak.0,
        custom_down[0],
        custom_down[1],
    ];
    let dur = fade_secs(host);
    let f: [f32; N_SLOTS] = with_state(|s| std::array::from_fn(|i| s.edges.fade(i, d[i], now, dur)));
    let cps = style.show_cps.then(|| with_state(|s| s.clicks.per_second(now)));
    let totals = with_state(|s| (s.clicks.total[0], s.clicks.total[1]));
    let fps = with_state(|s| s.frames.iter().filter(|&&t| now - t <= 1.0).count());
    let snap = Snapshot {
        moves: [mv[0].1.clone(), mv[1].1.clone(), mv[2].1.clone(), mv[3].1.clone()],
        sneak: sneak.1.clone(),
        custom: style.custom.map(|k| k.map(|k| key_label(host, k))),
        f,
        cps,
        totals,
        fps,
    };
    (Ctx { style: clone_style(style), now }, snap)
}

fn clone_style(s: &Style) -> Style {
    Style {
        scale: s.scale,
        show_mouse: s.show_mouse,
        show_space: s.show_space,
        show_sneak: s.show_sneak,
        show_cps: s.show_cps,
        cps_btn: s.cps_btn,
        click_mode: s.click_mode,
        show_fps: s.show_fps,
        key_bg: s.key_bg,
        text: s.text,
        press: s.press,
        chroma: s.chroma,
        corner: s.corner,
        free: s.free,
        pos: s.pos,
        custom: s.custom,
    }
}

fn paint(draw: &mut dyn DrawContext, shapes: Vec<Shape>, x: f32, y: f32, s: f32) {
    for shape in shapes {
        match shape {
            Shape::Fill([dx, dy, dw, dh], argb) => {
                draw.fill([x + dx * s, y + dy * s, dw * s, dh * s], argb)
            }
            Shape::Label { text, at: [dx, dy], argb, shadow } => {
                draw.text_scaled(&text, [x + dx * s, y + dy * s], argb, shadow, s)
            }
        }
    }
}

/// 菜单里的左侧预览：HUD 画在预览面板里（随位置比例走动），拖它就能调位置。
pub fn preview(host: &dyn ClientHost, draw: &mut dyn DrawContext, inner: [f32; 4]) -> PreviewLayout {
    let style = load_style(host);
    let (ctx, snap) = gather(host, &style);
    let (shapes, w, h) = build(&ctx, &snap, &|t| draw.text_width(t));
    let size = draw.size();
    let s0 = style.scale;
    let real = [w * s0, h * s0];
    let mut ps = s0;
    if w > 0.0 && h > 0.0 {
        ps = ps.min(inner[2] / w).min(inner[3] / h);
    }
    let pw = w * ps;
    let ph = h * ps;
    let max_pos = [
        (1.0 - real[0] / size[0].max(1.0)).max(0.0),
        (1.0 - real[1] / size[1].max(1.0)).max(0.0),
    ];
    let shown_pos = if style.free { style.pos } else { current_pos().unwrap_or(style.pos) };
    let fx = if max_pos[0] > 0.0001 { (shown_pos[0] / max_pos[0]).clamp(0.0, 1.0) } else { 0.0 };
    let fy = if max_pos[1] > 0.0001 { (shown_pos[1] / max_pos[1]).clamp(0.0, 1.0) } else { 0.0 };
    let x = inner[0] + fx * (inner[2] - pw).max(0.0);
    let y = inner[1] + fy * (inner[3] - ph).max(0.0);
    paint(draw, shapes, x, y, ps);
    PreviewLayout {
        inner,
        preview_rect: [x, y, pw, ph],
        real_px: real,
        max_pos,
    }
}

/// `render_gui_post`：把整块画在选中的角上（或自由位置），并记下矩形给拖动用。
pub fn draw(host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
    if !host.on(ID) {
        return;
    }
    if !host.setting_bool("enabled").unwrap_or(true) {
        *lock(&HUD_BOX) = None;
        return;
    }
    let style = load_style(host);
    let corner = CORNERS[style.corner];
    // F3 调试画面占着这个角时让位：native_corner_shown 返回 true 表示这个角是空的、能画，
    // false 表示被 F3 占了（两个上角被占，下角被图表占）。自由位置不受角落限制。
    if !style.free && !host.native_corner_shown(corner) {
        *lock(&HUD_BOX) = None;
        return;
    }
    let (ctx, snap) = gather(host, &style);
    let (shapes, w, h) = {
        let d: &dyn DrawContext = &*event.draw;
        build(&ctx, &snap, &|t| d.text_width(t))
    };
    let s = style.scale;
    let draw = &mut *event.draw;
    let size = draw.size();
    let hw = w * s;
    let hh = h * s;

    // 正在拖（鼠标）：跟着光标走
    let mut pos = style.pos;
    let mouse_drag = matches!(*lock(&DRAG), Some(d) if d.touch.is_none());
    if mouse_drag {
        if let Some(d) = *lock(&DRAG) {
            pos = follow_pointer(d.offset, host.cursor(), size, hw, hh);
            save_pos(host, pos);
        }
    }

    let (x, y) = if style.free || mouse_drag {
        let maxx = (size[0] - hw).max(0.0);
        let maxy = (size[1] - hh).max(0.0);
        (
            (pos[0] * size[0]).clamp(0.0, maxx).round(),
            (pos[1] * size[1]).clamp(0.0, maxy).round(),
        )
    } else {
        event.corners.place(corner, hw, hh)
    };
    *lock(&HUD_BOX) = Some(HudBox { rect: [x, y, hw, hh], size });
    paint(draw, shapes, x, y, s);
}