//! 外壳(切片6):Quick Add 窗口、主窗口托盘驻留、托盘菜单、全局快捷键。
//!
//! 行为对照 Electron `src/main/windows.ts` / `tray.ts` / `shortcut.ts` / `index.ts`:
//! - Quick Add:运行时创建的 `quickadd` 子窗口 —— 无边框/置顶/跳过任务栏/不可缩放,
//!   默认不可见;`show()` + `set_focus()` 后 emit `quickadd://show`;`hide()` 时
//!   emit `quickadd://hide`;失焦(`Focused(false)`)emit `quickadd://blur`
//!   (renderer 冲草稿)。URL 用默认 App URL(不加 hash),由 renderer `entry.ts`
//!   按窗口 label 重定向到 `#/quickadd`。
//! - 主窗口:关窗不退出(托盘驻留)。`CloseRequested` 在非退出期间
//!   `api.prevent_close()` + `hide()`;退出由托盘「退出」置 `QUITTING` 后
//!   `app.exit(0)`,`lib.rs` 的 `RunEvent::ExitRequested` 拆除追踪/快捷键。
//! - 全局快捷键:tauri-plugin-global-shortcut。两个组合键各司其职:
//!   `shortcut`(默认 `Ctrl+Shift+Space`)唤起 Quick Add;`mainShortcut`
//!   (默认 `Ctrl+Shift+M`)切换主窗口显示/隐藏(前台时隐藏到托盘,否则唤出并聚焦)。
//!   注册失败各自写 `shortcutError` /
//!   `mainShortcutError` 设置并 emit `shortcut://error` / `mainShortcut://error`;
//!   成功清空对应错误设置。`settings_set` 改键后分别重注册。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::settings;
use crate::tracker::{GlobalConn, ProdDeps};
use crate::TRACKER;

/// 全局退出标志:置位后主窗口 `CloseRequested` 不再拦截(放行销毁)。
/// 托盘「退出」先置位再 `app.exit(0)`;`lib.rs` 的 `RunEvent::ExitRequested` 也置位。
pub static QUITTING: AtomicBool = AtomicBool::new(false);

/// Quick Add 窗口 label(与 capabilities `windows` 白名单一致)。
pub const QUICK_ADD_LABEL: &str = "quickadd";

/// 当前已注册的快捷键字符串(None = 未注册)。`unregister` 用它反注册。
static CURRENT_SHORTCUT: Mutex<Option<String>> = Mutex::new(None);

/// 当前已注册的唤醒主窗口快捷键(None = 未注册)。反注册对照使用。
static CURRENT_MAIN_SHORTCUT: Mutex<Option<String>> = Mutex::new(None);

/// 托盘图标持有(进程生命周期内创建一次;下班 label 用 `set_text` 原地更新,
/// 避免在菜单事件回调内重建菜单 —— Tauri 已知 panic 模式)。
static TRAY: Mutex<Option<TrayIcon>> = Mutex::new(None);

/// 托盘「下班 / 恢复记录」菜单项引用:活动记录开启时由 `refresh_tray_menu` 原地换 label,
/// 关闭时置 None(菜单项一并移除)。
static TRAY_TOGGLE_ITEM: Mutex<Option<MenuItem<tauri::Wry>>> = Mutex::new(None);

/// 当前托盘菜单是否包含活动记录「下班」项。活动记录关闭时真正移除该项(而非保留一个
/// 永久禁用的提示),重新开启时再重建菜单加回。
static TRAY_SHOWS_ACTIVITY: Mutex<Option<bool>> = Mutex::new(None);

/// 托盘「检查更新 / 更新到 nightly-…」菜单项引用:更新子系统状态变更时仅
/// `set_text` / `set_enabled` 原地更新(对齐 `TRAY_TOGGLE_ITEM` 模式)。
static TRAY_UPDATE_ITEM: Mutex<Option<MenuItem<tauri::Wry>>> = Mutex::new(None);

const TRAY_TOGGLE_ID: &str = "tray-toggle";
const TRAY_UPDATE_ID: &str = "tray-update";
const TRAY_SHOW_ID: &str = "tray-show";
const TRAY_QUIT_ID: &str = "tray-quit";

/// Quick Add 是否已完成页面加载(对齐 Electron `quickAddReady`)。
static QUICK_ADD_READY: AtomicBool = AtomicBool::new(false);
/// 页面未就绪期间的 show 请求挂起(对齐 Electron `quickAddShowPending`)。
static QUICK_ADD_SHOW_PENDING: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// 纯函数(供托盘 label 与快捷键错误消息复用,可单测)
// ---------------------------------------------------------------------------

/// 托盘「下班 / 恢复记录」菜单 label:追踪不可用时以 label 本身表达(菜单项无 tooltip),
/// 否则依 off-work 状态切换。
pub fn off_work_label(off_work: bool, tracking_unavailable: bool) -> &'static str {
    if tracking_unavailable {
        "活动记录不可用"
    } else if off_work {
        "恢复记录"
    } else {
        "下班 / 停止记录"
    }
}

/// 托盘「下班 / 恢复记录」是否可点:追踪不可用时禁用置灰(ADR 0004)。
pub fn off_work_item_enabled(tracking_unavailable: bool) -> bool {
    !tracking_unavailable
}

/// 托盘 tooltip:活动记录在平台不支持/用户关闭时直接隐藏入口，不再附加常驻提示。
pub fn tray_tooltip() -> &'static str {
    "Herbie"
}

/// 快捷键注册失败的提示文案(对齐 Electron `shortcut.ts` 的消息)。
pub fn shortcut_error_message(accel: &str) -> String {
    format!("快捷键 \"{accel}\" 注册失败,请在设置中更换")
}

/// 快捷键格式是否可接受:必须带 Ctrl/Alt/Super 之一,或为 F1–F24 单键。
/// 裸字母 / 数字 / Shift+字母注册成全局热键会劫持所有程序的正常输入。
pub fn accelerator_is_safe(accel: &str) -> bool {
    let parts: Vec<&str> = accel.split('+').map(str::trim).collect();
    let mut key: Option<&str> = None;
    let mut has_strong_modifier = false;
    for part in parts {
        if part.is_empty() {
            return false;
        }
        match part {
            "Ctrl" | "Alt" | "Super" | "Command" | "Meta" => has_strong_modifier = true,
            "Shift" => {}
            _ if key.is_none() => key = Some(part),
            // 多个非修饰键(如 "Hyper+K")不是合法组合。
            _ => return false,
        }
    }
    match key {
        Some(k) => has_strong_modifier || is_function_key(k),
        None => false,
    }
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

/// 缺少修饰键时的提示文案。
pub fn shortcut_requires_modifier_message(accel: &str) -> String {
    format!("快捷键 \"{accel}\" 需要 Ctrl / Alt / Super 组合键,或使用 F1–F24")
}

/// 记录快捷键注册错误:写对应错误设置 + emit 事件(renderer 启动时订阅/读取)。
fn record_shortcut_error(app: &AppHandle, key: &str, event: &str, msg: String) {
    let g = crate::db::get();
    if let Some(conn) = g.as_ref() {
        let _ = settings::set(conn, key, &msg);
    }
    let _ = app.emit(event, msg);
}

/// 主窗口快捷键的动作:已在前台显示时隐藏到托盘,其余情况一律唤出并聚焦。
#[derive(Debug, PartialEq, Eq)]
pub enum MainWindowAction {
    Hide,
    Show,
}

/// 由主窗口当前状态决定快捷键行为。只有「可见 + 未最小化 + 已聚焦」才隐藏,
/// 避免窗口在后台或最小化时被快捷键误藏。
pub fn main_shortcut_action(visible: bool, minimized: bool, focused: bool) -> MainWindowAction {
    if visible && !minimized && focused {
        MainWindowAction::Hide
    } else {
        MainWindowAction::Show
    }
}

/// 判断外部 URL 是否允许由 `shell_open_external` 打开:仅 http/https/mailto,
/// 对齐 tauri-plugin-opener 的默认 scope(CVE-2025-20605 修复点)。手动提取 scheme,
/// 避免引入新依赖;含 scheme 语法校验(首字母 + [A-Za-z0-9+.-])。
pub fn is_external_url_allowed(url: &str) -> bool {
    let colon = match url.find(':') {
        Some(i) if i > 0 => i,
        _ => return false,
    };
    let scheme = &url[..colon];
    let mut chars = scheme.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
        return false;
    }
    matches!(scheme, "http" | "https" | "mailto")
}

/// 判断启动参数是否要求隐藏主窗口(`--hidden`,自启动场景)。
/// 同时被两条路径复用:正常启动(`std::env::args()`)与单实例回调(argv 均含完整命令行,
/// 首元素为程序路径);任一参数精确等于 `--hidden` 即判定隐藏。
pub fn start_hidden_from_args(mut args: impl Iterator<Item = String>) -> bool {
    args.any(|a| a == "--hidden")
}

/// 读取自启动状态(注册表为唯一事实源,不落 DB)。读取失败一律按关闭处理,
/// 供 `settings_get`/`settings_get_all` 特判,不阻断整表读取。
pub fn autostart_enabled(app: &AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// 设置自启动(enable/disable,直写 HKCU Run)。错误转字符串返回给命令层,
/// renderer 据此内联报错并回滚 checkbox。
pub fn set_autostart(app: &AppHandle, on: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if on {
        manager.enable().map_err(|e| e.to_string())
    } else {
        manager.disable().map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------------------
// 主窗口:托盘驻留
// ---------------------------------------------------------------------------

/// 主窗口(label `main`,来自 tauri.conf.json)关窗拦截:
/// 非退出期间 `prevent_close` + `hide` —— 对齐 Electron `window-all-closed → hide`,
/// 仅托盘「退出」为真正退出路径。
pub fn setup_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let window_for_close = window.clone();
        window.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let tray_ready = TRAY.lock().expect("tray mutex poisoned").is_some();
                if should_hide_on_close(QUITTING.load(Ordering::SeqCst), tray_ready) {
                    api.prevent_close();
                    let _ = window_for_close.hide();
                }
            }
        });
    }
}

/// 关窗是否隐藏到托盘:托盘不可用时放行关闭,否则窗口隐藏后既没有托盘入口、
/// 也没有退出路径(只能靠快捷键或杀进程)。
pub fn should_hide_on_close(quitting: bool, tray_ready: bool) -> bool {
    !quitting && tray_ready
}

/// 显示并聚焦主窗口(托盘「显示主窗口」/ 双击托盘)。
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Esc 隐藏主窗口到托盘。与关窗拦截共用守卫:托盘不可用时保持显示并返回 false,
/// 避免窗口隐藏后既没有托盘入口、也没有退出路径(只能靠快捷键或杀进程)。
pub fn hide_main_window(app: &AppHandle) -> bool {
    let tray_ready = TRAY.lock().expect("tray mutex poisoned").is_some();
    if !should_hide_on_close(false, tray_ready) {
        return false;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    true
}

/// 全局快捷键切换主窗口:前台显示时隐藏到托盘,已隐藏 / 最小化 / 在后台时唤出并聚焦。
pub fn toggle_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let visible = window.is_visible().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    let focused = window.is_focused().unwrap_or(false);
    if main_shortcut_action(visible, minimized, focused) == MainWindowAction::Hide {
        let _ = window.hide();
    } else {
        show_main_window(app);
    }
}

// ---------------------------------------------------------------------------
// Quick Add 窗口
// ---------------------------------------------------------------------------

/// 运行时创建 `quickadd` 子窗口(不入 tauri.conf.json,标签与 capabilities 白名单一致):
/// 无边框、置顶、跳过任务栏、不可缩放、默认不可见、460x360。
/// 事件接线:`Focused(false)` → emit `quickadd://blur`(renderer 冲草稿);
/// 页面加载完成(PageLoadEvent::Finished)→ 置 READY 并消费挂起的 show 请求。
pub fn create_quick_add_window(app: &AppHandle) {
    if app.get_webview_window(QUICK_ADD_LABEL).is_some() {
        return;
    }
    let window = WebviewWindowBuilder::new(app, QUICK_ADD_LABEL, WebviewUrl::default())
        .title("Quick Add")
        .inner_size(460.0, 360.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .on_page_load(move |win, payload| {
            use tauri::webview::PageLoadEvent;
            if payload.event() == PageLoadEvent::Finished {
                QUICK_ADD_READY.store(true, Ordering::SeqCst);
                if QUICK_ADD_SHOW_PENDING.swap(false, Ordering::SeqCst) {
                    show_quick_add_inner(&win);
                }
            }
        })
        .build()
        .expect("failed to create quick add window");

    let window_for_blur = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let _ = window_for_blur.emit("quickadd://blur", ());
        }
    });
}

/// 唤起 Quick Add(全局快捷键入口):页面就绪则直接 show,否则挂起待加载完成后 show。
pub fn show_quick_add(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(QUICK_ADD_LABEL) {
        if QUICK_ADD_READY.load(Ordering::SeqCst) {
            show_quick_add_inner(&window);
        } else {
            QUICK_ADD_SHOW_PENDING.store(true, Ordering::SeqCst);
        }
    }
}

fn show_quick_add_inner(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
    let _ = window.emit("quickadd://show", ());
}

/// 收起 Quick Add:窗口可见才 hide 并 emit `quickadd://hide`(不可见时幂等返回,
/// 避免 renderer `onHide → quickAddHide()` 的回环造成事件风暴)。
pub fn hide_quick_add(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(QUICK_ADD_LABEL) {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
            let _ = window.emit("quickadd://hide", ());
        }
    }
}

// ---------------------------------------------------------------------------
// 托盘
// ---------------------------------------------------------------------------

/// 创建托盘图标 + 菜单事件分派(事件处理用固定 id 匹配,与菜单重建解耦)。
pub fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    if TRAY.lock().expect("tray mutex poisoned").is_some() {
        return Ok(());
    }
    let icon = app
        .default_window_icon()
        .cloned()
        .expect("bundle icon not embedded");
    let tray = TrayIconBuilder::new()
        .icon(icon)
        .tooltip(tray_tooltip())
        // 左键显示主窗口(对齐 Electron `tray.on('click')`),右键弹菜单。
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| {
            if event.id() == TRAY_TOGGLE_ID {
                // 活动记录关闭 / 追踪不可用时菜单项已禁用(此处防御性早退,理论上不可达)。
                if !TRACKER.get().map(|t| t.is_enabled()).unwrap_or(true) {
                    return;
                }
                if crate::platform::tracking_unavailable_reason().is_some() {
                    return;
                }
                // 下班 ↔ 恢复:切换后原地更新菜单 label。
                if let Some(t) = TRACKER.get() {
                    let on = !t.get_off_work();
                    t.set_off_work(&GlobalConn, &mut ProdDeps, on);
                }
                let _ = refresh_tray_menu(app);
            } else if event.id() == TRAY_UPDATE_ID {
                // 更新入口:打开主窗口并导航到设置页,用户在设置页确认后执行替换+重启。
                show_main_window(app);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.eval("location.hash='#/settings'");
                }
            } else if event.id() == TRAY_SHOW_ID {
                show_main_window(app);
            } else if event.id() == TRAY_QUIT_ID {
                QUITTING.store(true, Ordering::SeqCst);
                app.exit(0);
            }
        })
        .build(app)?;
    *TRAY.lock().expect("tray mutex poisoned") = Some(tray);
    refresh_tray_menu(app)
}

/// 刷新托盘菜单:活动记录开启时保留「下班」切换项并只 `set_text` / `set_enabled` 原地
/// 更新;关闭时重建菜单移除该项(避免留下永久禁用的提示)。菜单尚未建立时兜底重建。
pub fn refresh_tray_menu(app: &AppHandle) -> tauri::Result<()> {
    let off_work = TRACKER.get().map(|t| t.get_off_work()).unwrap_or(false);
    let unavailable = crate::platform::tracking_unavailable_reason().is_some();
    // 以平台闸门后的有效值为准:不支持的平台恒为 false,活动记录入口整体隐藏。
    let activity_enabled = {
        let g = crate::db::get();
        g.as_ref()
            .map(crate::activity_recording_enabled)
            .unwrap_or(false)
    };
    let rebuild = *TRAY_SHOWS_ACTIVITY
        .lock()
        .expect("tray activity mutex poisoned")
        != Some(activity_enabled);
    if !rebuild {
        if !activity_enabled {
            return Ok(());
        }
        if let Some(item) = TRAY_TOGGLE_ITEM
            .lock()
            .expect("tray toggle mutex poisoned")
            .as_ref()
        {
            item.set_text(off_work_label(off_work, unavailable))?;
            return item.set_enabled(off_work_item_enabled(unavailable));
        }
    }
    let update_state = crate::update::get_state();
    let update = MenuItem::with_id(
        app,
        TRAY_UPDATE_ID,
        crate::update::tray_update_label(&update_state),
        crate::update::tray_update_enabled(&update_state),
        None::<&str>,
    )?;
    let show = MenuItem::with_id(app, TRAY_SHOW_ID, "显示主窗口", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, TRAY_QUIT_ID, "退出", true, None::<&str>)?;
    let menu = if activity_enabled {
        // [下班切换] --- [更新项] [显示主窗口] [退出]
        let toggle = MenuItem::with_id(
            app,
            TRAY_TOGGLE_ID,
            off_work_label(off_work, unavailable),
            off_work_item_enabled(unavailable),
            None::<&str>,
        )?;
        let separator = PredefinedMenuItem::separator(app)?;
        let menu = Menu::with_items(app, &[&toggle, &separator, &update, &show, &quit])?;
        *TRAY_TOGGLE_ITEM.lock().expect("tray toggle mutex poisoned") = Some(toggle);
        menu
    } else {
        *TRAY_TOGGLE_ITEM.lock().expect("tray toggle mutex poisoned") = None;
        Menu::with_items(app, &[&update, &show, &quit])?
    };
    *TRAY_UPDATE_ITEM.lock().expect("tray update mutex poisoned") = Some(update);
    if let Some(tray) = TRAY.lock().expect("tray mutex poisoned").as_ref() {
        tray.set_menu(Some(menu))?;
    }
    *TRAY_SHOWS_ACTIVITY
        .lock()
        .expect("tray activity mutex poisoned") = Some(activity_enabled);
    Ok(())
}

/// 原地刷新托盘「更新」菜单项(`set_text` + `set_enabled`),供更新子系统状态变更时
/// 调用;菜单尚未建立(托盘未创建)时静默无操作。
pub fn refresh_tray_update_item() -> tauri::Result<()> {
    let state = crate::update::get_state();
    if let Some(item) = TRAY_UPDATE_ITEM
        .lock()
        .expect("tray update mutex poisoned")
        .as_ref()
    {
        item.set_text(crate::update::tray_update_label(&state))?;
        item.set_enabled(crate::update::tray_update_enabled(&state))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 全局快捷键(tauri-plugin-global-shortcut 2.3.x)
// ---------------------------------------------------------------------------

/// 注册快捷键:读 `settings.shortcut`(默认 `Ctrl+Shift+Space`),空串则卸载。
/// 成功清空 `shortcutError`;失败写错误消息 + emit `shortcut://error`。
pub fn register_shortcut(app: &AppHandle) {
    unregister_shortcut(app);

    let accel = {
        let g = crate::db::get();
        let conn = match g.as_ref() {
            Some(c) => c,
            None => return,
        };
        settings::get_with_default(conn, settings::KEY_SHORTCUT)
    };
    if accel.trim().is_empty() {
        return;
    }
    if !accelerator_is_safe(&accel) {
        record_shortcut_error(
            app,
            settings::KEY_SHORTCUT_ERROR,
            "shortcut://error",
            shortcut_requires_modifier_message(&accel),
        );
        return;
    }

    let accel_clone = accel.clone();
    let result = app
        .global_shortcut()
        .on_shortcut(accel.as_str(), move |app, _shortcut, event| {
            // 仅按下触发(避免释放事件重复唤起)。
            if event.state == ShortcutState::Pressed {
                show_quick_add(app);
            }
        });

    match result {
        Ok(()) => {
            *CURRENT_SHORTCUT.lock().expect("shortcut mutex poisoned") = Some(accel_clone);
            let g = crate::db::get();
            if let Some(conn) = g.as_ref() {
                let _ = settings::set(conn, settings::KEY_SHORTCUT_ERROR, "");
            }
        }
        Err(_e) => {
            *CURRENT_SHORTCUT.lock().expect("shortcut mutex poisoned") = None;
            record_shortcut_error(
                app,
                settings::KEY_SHORTCUT_ERROR,
                "shortcut://error",
                shortcut_error_message(&accel),
            );
        }
    }
}

/// 反注册当前快捷键(幂等)。
pub fn unregister_shortcut(app: &AppHandle) {
    if let Some(accel) = CURRENT_SHORTCUT
        .lock()
        .expect("shortcut mutex poisoned")
        .take()
    {
        let _ = app.global_shortcut().unregister(accel.as_str());
    }
}

/// 快捷键变更(settings_set)后重注册。
pub fn reregister_shortcut(app: &AppHandle) {
    register_shortcut(app);
}

/// 注册唤醒主窗口快捷键:读 `settings.mainShortcut`(默认 `Ctrl+Shift+M`),空串则卸载。
/// 成功清空 `mainShortcutError`;失败写错误消息 + emit `mainShortcut://error`。
pub fn register_main_shortcut(app: &AppHandle) {
    unregister_main_shortcut(app);

    let accel = {
        let g = crate::db::get();
        let conn = match g.as_ref() {
            Some(c) => c,
            None => return,
        };
        settings::get_with_default(conn, settings::KEY_MAIN_SHORTCUT)
    };
    if accel.trim().is_empty() {
        return;
    }
    if !accelerator_is_safe(&accel) {
        record_shortcut_error(
            app,
            settings::KEY_MAIN_SHORTCUT_ERROR,
            "mainShortcut://error",
            shortcut_requires_modifier_message(&accel),
        );
        return;
    }

    let accel_clone = accel.clone();
    let result = app
        .global_shortcut()
        .on_shortcut(accel.as_str(), move |app, _shortcut, event| {
            // 仅按下触发(避免释放事件重复切换)。
            if event.state == ShortcutState::Pressed {
                toggle_main_window(app);
            }
        });

    match result {
        Ok(()) => {
            *CURRENT_MAIN_SHORTCUT
                .lock()
                .expect("main shortcut mutex poisoned") = Some(accel_clone);
            let g = crate::db::get();
            if let Some(conn) = g.as_ref() {
                let _ = settings::set(conn, settings::KEY_MAIN_SHORTCUT_ERROR, "");
            }
        }
        Err(_e) => {
            *CURRENT_MAIN_SHORTCUT
                .lock()
                .expect("main shortcut mutex poisoned") = None;
            record_shortcut_error(
                app,
                settings::KEY_MAIN_SHORTCUT_ERROR,
                "mainShortcut://error",
                shortcut_error_message(&accel),
            );
        }
    }
}

/// 反注册当前唤醒主窗口快捷键(幂等)。
pub fn unregister_main_shortcut(app: &AppHandle) {
    if let Some(accel) = CURRENT_MAIN_SHORTCUT
        .lock()
        .expect("main shortcut mutex poisoned")
        .take()
    {
        let _ = app.global_shortcut().unregister(accel.as_str());
    }
}

/// 唤醒主窗口快捷键变更(settings_set)后重注册。
pub fn reregister_main_shortcut(app: &AppHandle) {
    register_main_shortcut(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_work_label_toggles_with_state() {
        assert_eq!(off_work_label(false, false), "下班 / 停止记录");
        assert_eq!(off_work_label(true, false), "恢复记录");
    }

    #[test]
    fn off_work_entry_disabled_when_tracking_unavailable() {
        // 不可用态盖过 off-work 状态:label 与可点性都表达"不可用"。
        assert_eq!(off_work_label(false, true), "活动记录不可用");
        assert_eq!(off_work_label(true, true), "活动记录不可用");
        assert!(!off_work_item_enabled(true));
        assert!(off_work_item_enabled(false));
        assert_eq!(tray_tooltip(), "Herbie");
    }

    #[test]
    fn main_shortcut_toggles_only_when_focused_visible() {
        assert_eq!(
            main_shortcut_action(true, false, true),
            MainWindowAction::Hide
        );
        // 可见但在后台(被其他窗口遮挡):唤出并聚焦,不隐藏。
        assert_eq!(
            main_shortcut_action(true, false, false),
            MainWindowAction::Show
        );
        // 最小化:恢复而不是隐藏。
        assert_eq!(
            main_shortcut_action(true, true, true),
            MainWindowAction::Show
        );
        // 已隐藏到托盘:显示。
        assert_eq!(
            main_shortcut_action(false, false, false),
            MainWindowAction::Show
        );
    }

    #[test]
    fn close_hides_only_when_tray_is_available_and_not_quitting() {
        assert!(should_hide_on_close(false, true));
        assert!(!should_hide_on_close(true, true));
        assert!(!should_hide_on_close(false, false));
    }

    #[test]
    fn accelerator_requires_modifier_or_function_key() {
        assert!(accelerator_is_safe("Ctrl+Shift+Space"));
        assert!(accelerator_is_safe("Alt+Space"));
        assert!(accelerator_is_safe("Super+K"));
        assert!(accelerator_is_safe("Ctrl+Enter"));
        assert!(accelerator_is_safe("F5"));
        assert!(!accelerator_is_safe("5"));
        assert!(!accelerator_is_safe("A"));
        assert!(!accelerator_is_safe("Shift+A"));
        assert!(!accelerator_is_safe("Enter"));
        assert!(!accelerator_is_safe("F25"));
        assert!(!accelerator_is_safe("Ctrl"));
        assert!(!accelerator_is_safe(""));
        assert!(!accelerator_is_safe("Ctrl++"));
    }

    #[test]
    fn shortcut_error_message_embeds_accelerator() {
        let msg = shortcut_error_message("Ctrl+Shift+Space");
        assert!(msg.contains("Ctrl+Shift+Space"));
        assert!(msg.contains("注册失败"));
    }

    #[test]
    fn external_url_scheme_whitelist() {
        assert!(is_external_url_allowed("https://example.com/a#b"));
        assert!(is_external_url_allowed("http://example.com"));
        assert!(is_external_url_allowed("mailto:a@b.com"));
        assert!(!is_external_url_allowed("file:///C:/evil.exe"));
        assert!(!is_external_url_allowed("javascript:alert(1)"));
        assert!(!is_external_url_allowed("C:\\evil.exe"));
        assert!(!is_external_url_allowed("//relative"));
        assert!(!is_external_url_allowed(""));
        assert!(!is_external_url_allowed("1http://x"));
    }

    #[test]
    fn hidden_arg_detection_empty_and_plain() {
        assert!(!start_hidden_from_args(std::iter::empty()));
        assert!(!start_hidden_from_args(
            vec!["herbie.exe".to_string()].into_iter()
        ));
        assert!(!start_hidden_from_args(
            vec!["herbie.exe".to_string(), "--flag".to_string()].into_iter()
        ));
    }

    #[test]
    fn hidden_arg_detection_matches_custom_arg() {
        assert!(start_hidden_from_args(
            vec!["--hidden".to_string()].into_iter()
        ));
        assert!(start_hidden_from_args(
            vec!["herbie.exe".to_string(), "--hidden".to_string()].into_iter()
        ));
    }

    #[test]
    fn hidden_arg_detection_exact_match_only() {
        assert!(!start_hidden_from_args(
            vec!["--hidden-extra".to_string()].into_iter()
        ));
        assert!(!start_hidden_from_args(
            vec!["hidden".to_string()].into_iter()
        ));
    }
}
