//! KeystrokesMod v7 的 NCLR/Horizon 移植：屏幕上的按键显示 + 按键打开的设置菜单。
//!
//! 原版是 1.8.9 Forge 的客户端模组（Fyu / boomboompower / Sk1er），这里保持同样的
//! 模组名与模组 id（`keystrokesmod`）。HUD 版式对齐 Horizon 官方 `keystrokes`（3.0.1），
//! 功能项照原版 KeystrokesMod v7 菜单补齐：
//!   * W / A S D、LMB / RMB（CPS 可画在键内）、空格条、潜行键、自定义按键；
//!   * CPS 计数、点击计数器、FPS、缩放、按键背景、文字颜色 / 按下文字颜色、Chroma、淡出时间；
//!   * 键名跟随玩家当前按键绑定（改键 / 换语言实时生效）；
//!   * 停靠角落可选（左上 / 右上 / 左下 / 右下）；
//!   * 功能菜单：**按右 Shift 打开**（键位可在 设置 > 控制 里改，也能在菜单里改）。

mod hotkey;
mod hud;
mod menu;
mod menu_data;

use mod_api::{
    ClientHost, ClientResourcesReloadedEvent, ClientTickPostEvent, ClientTickPreEvent, Flow,
    Hooks, KeyConflictContext, KeyRegistration, MouseButtonPreEvent, Registrar,
    RegistrationContext, RenderFramePreEvent, RenderGuiPostEvent,
    ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    TouchInputEvent,
};

use menu_data::MOD_ID;

use mod_api::InputKeyEvent;

#[derive(Default)]
pub struct KeystrokesMod;

#[mod_api::horizon_mod]
impl Hooks for KeystrokesMod {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        registrar.register_key_mapping(
            KeyRegistration::new("menu", "key.keyboard.right.shift")
                .label("打开按键显示设置")
                .category("按键显示")
                .context(KeyConflictContext::InGame),
        );
        for row in menu_data::ROWS {
            let _ = registrar.register_setting(menu::spec_of(row));
        }
        // 拖动定位用的两个隐藏设置（不在菜单里单列，由左侧预览/直接拖 HUD 改）
        let _ = registrar.register_setting(mod_api::SettingSpec::range("posx", "位置 X", 0.0, 1.0, 0.001, 0.70));
        let _ = registrar.register_setting(mod_api::SettingSpec::range("posy", "位置 Y", 0.0, 1.0, 0.001, 0.05));
    }

    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        // 先记原始按键的按下 / 松开（HUD 的自定义按键高亮要用，界面开着也要记）
        hud::on_input_key(host, event);
        // 开着界面（聊天、背包…）时不吃按键，免得打字打一半把菜单弹出来
        if !host.on(MOD_ID) || !host.playing() || host.mod_screen().is_some() || host.screen_title().is_some() {
            return;
        }
        if hotkey::fires(host, event) {
            menu::open_force(host);
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if !host.on(MOD_ID) {
            return;
        }
        menu::tick(host);
        hud::on_tick(host);
        if host.playing() && hotkey::fixed(host).is_none() && host.consume_click(MOD_ID, "menu") {
            menu::open(host);
        }
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {}

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if host.on(MOD_ID) {
            hud::draw(host, event);
        }
    }

    fn mouse_button_pre(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPreEvent) -> Flow {
        if host.on(MOD_ID) {
            return hud::on_mouse_button(host, event);
        }
        Flow::Continue
    }

    fn render_frame_pre(&self, host: &mut dyn ClientHost, _event: &mut RenderFramePreEvent) {
        if host.on(MOD_ID) {
            hud::on_frame_pre(host);
        }
    }

    fn client_resources_reloaded(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientResourcesReloadedEvent,
    ) {
        if host.on(MOD_ID) {
            hud::on_resources_reloaded();
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.on(MOD_ID) {
            menu::screen_render(host, event);
        }
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        menu::screen_press(host, event)
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        menu::screen_drag(host, event)
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        menu::screen_release(host, event)
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        menu::screen_scroll(host, event)
    }

    fn touch_input(&self, host: &mut dyn ClientHost, event: &mut TouchInputEvent) -> Flow {
        if host.mod_screen() == Some(MOD_ID) {
            return menu::touch(host, event);
        }
        if host.on(MOD_ID) {
            return hud::on_touch(host, event);
        }
        Flow::Continue
    }
}