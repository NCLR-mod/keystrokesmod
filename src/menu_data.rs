//! KeystrokesMod v7 的设置表：按键 / 显示 / 外观三栏，照原版 v7 菜单的功能项补齐。

use crate::hud::CORNER_LABELS;
use crate::menu::{Def, Kind, Row, Section};

pub const MOD_ID: &str = "keystrokesmod";
pub const TITLE: &str = "按键显示";

const T: Kind = Kind::Toggle;

/// 点击计数器模式：关 / 左键 / 右键 / 左右键。
pub const CLICK_MODES: &[&str] = &["关闭", "左键", "右键", "左右键"];
/// 按下淡出时间。
pub const FADE_MODES: &[&str] = &["关闭", "快", "正常", "慢"];

pub const ROWS: &[Row] = &[
    // 按键
    Row { key: "menukey", name: "菜单按键", kind: Kind::Key, def: Def::Choice(0) },
    Row { key: "customkey1", name: "自定义按键 1", kind: Kind::CustomKey, def: Def::Choice(0) },
    Row { key: "customkey2", name: "自定义按键 2", kind: Kind::CustomKey, def: Def::Choice(0) },
    // 显示
    Row { key: "enabled", name: "启用按键显示", kind: T, def: Def::Bool(true) },
    Row { key: "corner", name: "停靠角落", kind: Kind::Choice(&CORNER_LABELS), def: Def::Choice(0) },
    Row { key: "mousekeys", name: "显示左右键", kind: T, def: Def::Bool(true) },
    Row { key: "spacebar", name: "显示空格条", kind: T, def: Def::Bool(true) },
    Row { key: "sneak", name: "显示潜行键", kind: T, def: Def::Bool(true) },
    Row { key: "cps", name: "显示 CPS 计数", kind: T, def: Def::Bool(true) },
    Row { key: "cpsbtn", name: "CPS 显示在按键上", kind: T, def: Def::Bool(true) },
    Row { key: "clickcounter", name: "点击计数器", kind: Kind::Choice(CLICK_MODES), def: Def::Choice(0) },
    Row { key: "fps", name: "显示 FPS", kind: T, def: Def::Bool(true) },
    // 外观
    Row { key: "scale", name: "缩放", kind: Kind::Range { min: 0.5, max: 2.0, step: 0.1 }, def: Def::Num(1.0) },
    Row { key: "freepos", name: "自由位置（可拖动）", kind: T, def: Def::Bool(false) },
    Row { key: "keybg", name: "按键背景", kind: T, def: Def::Bool(true) },
    Row { key: "textcolor", name: "文字颜色", kind: Kind::Color, def: Def::Color(0xFFFFFF) },
    Row { key: "presstext", name: "按下文字颜色", kind: Kind::Color, def: Def::Color(0x141414) },
    Row { key: "chroma", name: "彩色文字（Chroma）", kind: T, def: Def::Bool(false) },
    Row { key: "fade", name: "按下淡出时间", kind: Kind::Choice(FADE_MODES), def: Def::Choice(1) },
];

pub const SECTIONS: &[Section] = &[
    Section { name: "按键", start: 0, len: 3 },
    Section { name: "显示", start: 3, len: 9 },
    Section { name: "外观", start: 12, len: 7 },
];