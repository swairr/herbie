#![allow(linker_messages)]

mod db;
mod export;
mod hook;
mod journal;
mod labels;
mod labels_store;
#[cfg(target_os = "linux")]
mod linux;
mod migrations;
mod platform;
mod segment;
mod settings;
mod shell;
mod time;
mod todos;
mod tracker;
mod update;
#[cfg(windows)]
mod win;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use export::ExportDayData;
use journal::{JournalEntry, JournalInput, JournalPatch};
use platform::ForegroundHook;
use segment::{Segment, SegmentPatch};
use tauri::Emitter;
use todos::{LabelCount, Todo, TodoFilter, TodoInput, TodoPatch, TodoSchedule};
use tracker::{GatedNotifier, GlobalConn, OffWorkState, ProdDeps, Tracker};

// 进程级共享 tracker(对齐 TS `setTrackerInstance`/`getTracker` 的持有人)。命令经此取实例,
// 不必在注册处逐个透传。3c-B 接真实前台钩子/idle/电源后,Tracker 仍由同一 Arc 持有。
static TRACKER: OnceLock<Arc<Tracker>> = OnceLock::new();

// 3c-B 生产接线的生命周期 guard:`start_tracking_system` 幂等;`stop_tracking_system`
// 供切片6 外壳退出时调用,当前先 join 轮询线程 + 拆前台钩子,电源线程为守护常驻
// (优雅停完善留切片7,见 `stop_tracking_system` 注释)。平台能力由 `platform/` 门面判定。
static TRACKING_STARTED: AtomicBool = AtomicBool::new(false);
static POLL_STOP: AtomicBool = AtomicBool::new(false);
static POLL_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
static FOREGROUND_HOOK: Mutex<Option<GatedNotifier<ForegroundHook>>> = Mutex::new(None);

/// 活动记录的实际启用态:平台支持追踪 且 用户未在设置中关闭。
/// 不支持的平台(如 Linux)恒为 false —— 默认关闭且禁止启用。
pub fn activity_recording_enabled(conn: &rusqlite::Connection) -> bool {
    platform::tracking_unavailable_reason().is_none() && settings::activity_enabled(conn)
}

/// 生产接线(平台具备追踪能力时,本机运行即真实前台钩子/空闲/电源):
/// 1) 前台钩子:`gate_notifier` 把 off-work 期间的每条事件先提升为返岗信号,
///    `start_tracking` 再写段开关;handle 存起来供 stop 拆除。
/// 2) idle 轮询线程:对应 TS `setInterval(poll, 20s)`(先睡再 poll,首次在启动 20s 后)。
/// 3) 电源/锁屏:`start_power_watcher` 映射为 `PowerEvent` 驱动 `on_power`。
///
/// 锁顺序全程「先 tracker 后 db」:钩子/轮询回调内先锁 tracker state,再经 ConnAccess
/// 锁 DB;此处不引入与 tracker 反向的锁序。
///
/// 平台守卫:Linux 追踪整体未实现(ADR 0004/0008),活动记录恒为关闭;设置 enabled 后
/// 直接返回 —— 不置启动标志、不接线任何原生能力,`stop_tracking_system` 亦为 no-op。
pub fn start_tracking_system(_app: &tauri::AppHandle) {
    let t = TRACKER.get().expect("tracker");
    // 活动记录为可选功能:启动即按有效开关决定是否采集;关闭时关掉残留开放段。
    // 平台不支持时 activity_recording_enabled 恒 false,因此不会进入采集接线。
    let activity_enabled = {
        let g = db::get();
        g.as_ref().map(activity_recording_enabled).unwrap_or(false)
    };
    // 上次非正常退出可能留下 endAt IS NULL 的段:启动时按心跳封口再接线,否则首条
    // 前台事件会用本次启动时刻关段,把停机时间算成一条活动段。
    {
        let g = db::get();
        if let Some(conn) = g.as_ref() {
            if let Err(err) = segment::reconcile_open_segments(conn, &todos::now_iso()) {
                eprintln!("[segments] 启动回收开放段失败: {err}");
            }
        }
    }
    t.set_enabled(&GlobalConn, &mut ProdDeps, activity_enabled);

    if platform::tracking_unavailable_reason().is_some() {
        return;
    }
    if TRACKING_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    // 对齐 TS `start(deps)`:置 started 标志(当前仅供状态确认,轮询/电源不依赖)。
    t.start(&mut ProdDeps);

    let hook = ForegroundHook::new();
    let gated = t.gate_notifier(hook);
    let hook_owned = segment::start_tracking(gated, Arc::new(GlobalConn));
    *FOREGROUND_HOOK.lock().expect("hook mutex poisoned") = Some(hook_owned);

    let tracker_for_poll = t.clone();
    let poll_thread = thread::Builder::new()
        .name("herbie-idle-poll".to_string())
        .spawn(move || {
            let mut deps = ProdDeps;
            loop {
                // 分片睡眠:退出时 stop_tracking_system 置 POLL_STOP 后 join,
                // 需在本片内醒来检查标志(否则 join 最多等满 20s,退出卡顿)。
                for _ in 0..20 {
                    thread::sleep(Duration::from_millis(1000));
                    if POLL_STOP.load(Ordering::SeqCst) {
                        return;
                    }
                }
                tracker_for_poll.poll(&GlobalConn, &mut deps);
            }
        })
        .expect("failed to spawn idle poll thread");
    *POLL_THREAD.lock().expect("poll mutex poisoned") = Some(poll_thread);

    let tracker_for_power = t.clone();
    platform::start_power_watcher(Box::new(move |e| {
        tracker_for_power.on_power(&GlobalConn, &mut ProdDeps, e);
    }));
}

/// 停止追踪系统:先停轮询(poll 可能持有 tracker state / DB 写路径),再关开放段并停
/// 前台钩子。电源线程为守护常驻,进程退出即回收;若需优雅停止,切片7 再补停句柄。
/// 切片6 外壳在退出前调用。Linux 下未启动(见 `start_tracking_system` 平台守卫),no-op。
pub fn stop_tracking_system() {
    if !TRACKING_STARTED.load(Ordering::SeqCst) {
        return;
    }
    POLL_STOP.store(true, Ordering::SeqCst);
    if let Some(join) = POLL_THREAD.lock().expect("poll mutex poisoned").take() {
        let _ = join.join();
    }
    if let Some(hook) = FOREGROUND_HOOK.lock().expect("hook mutex poisoned").take() {
        segment::stop_tracking(hook, &GlobalConn, &todos::now_iso());
    }
}

#[tauri::command]
fn settings_get(app: tauri::AppHandle, key: String) -> Result<Option<String>, String> {
    // autostart 键不落 DB:注册表(HKCU Run)为唯一事实源,实时读插件状态。
    if key == settings::KEY_AUTOSTART {
        let on = shell::autostart_enabled(&app);
        return Ok(Some(if on { "true" } else { "false" }.to_string()));
    }
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    // activityEnabled 返回平台闸门后的有效值:不支持的平台恒为 "false"。
    if key == settings::KEY_ACTIVITY_ENABLED {
        return Ok(Some(
            if activity_recording_enabled(conn) {
                "true"
            } else {
                "false"
            }
            .to_string(),
        ));
    }
    Ok(settings::get(conn, &key))
}

#[tauri::command]
fn settings_set(app: tauri::AppHandle, key: String, value: String) -> Result<(), String> {
    // autostart 键语义分叉:不写 DB,直接启停系统自启动(注册表为唯一事实源,
    // 用户可经任务管理器/注册表改状态,入 DB 会形成双源漂移);失败原样返回供 UI 回滚。
    if key == settings::KEY_AUTOSTART {
        return shell::set_autostart(&app, value == "true");
    }
    // 活动记录在平台不支持时禁止启用(默认关闭);前端开关同时禁用,此处为后端兜底。
    if key == settings::KEY_ACTIVITY_ENABLED
        && value == "true"
        && platform::tracking_unavailable_reason().is_some()
    {
        return Err("当前平台不支持活动记录".into());
    }
    {
        let g = db::get();
        let conn = g.as_ref().ok_or("DB not initialized")?;
        settings::set(conn, &key, &value).map_err(|e| e.to_string())?;
    }
    // 切片6 外壳副作用(对齐 Electron `IPC.settings.set` 的响应):
    // - shortcut / mainShortcut 变更 → 各自卸载旧快捷键并重注册(失败写对应错误设置 + 事件);
    // - idleThresholdSec → no-op(阈值由 tracker 轮询实时读取);
    // - 其余键 → 仅刷新托盘菜单 label。
    if key == settings::KEY_SHORTCUT {
        shell::reregister_shortcut(&app);
    }
    if key == settings::KEY_MAIN_SHORTCUT {
        shell::reregister_main_shortcut(&app);
    }
    // 活动记录开关立即生效:按平台闸门后的有效值关开放段/恢复采集。
    if key == settings::KEY_ACTIVITY_ENABLED {
        let enabled = {
            let g = db::get();
            g.as_ref().map(activity_recording_enabled).unwrap_or(false)
        };
        if let Some(t) = TRACKER.get() {
            t.set_enabled(&GlobalConn, &mut ProdDeps, enabled);
        }
    }
    let _ = shell::refresh_tray_menu(&app);
    Ok(())
}

#[tauri::command]
fn settings_get_all(app: tauri::AppHandle) -> Result<Vec<(String, String)>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    let mut out = settings::get_all(conn).map_err(|e| e.to_string())?;
    // activityEnabled 对外始终暴露有效值(平台不支持时为 false),避免 renderer 读到 DB 旧值。
    out.retain(|(k, _)| k != settings::KEY_ACTIVITY_ENABLED);
    out.push((
        settings::KEY_ACTIVITY_ENABLED.to_string(),
        if activity_recording_enabled(conn) {
            "true"
        } else {
            "false"
        }
        .to_string(),
    ));
    // 追加 autostart 实际状态;读取失败按 false(自启动开启失败仅影响 UI 勾选,不得让整表读取失败)。
    out.push((
        settings::KEY_AUTOSTART.to_string(),
        if shell::autostart_enabled(&app) {
            "true"
        } else {
            "false"
        }
        .to_string(),
    ));
    Ok(out)
}

#[tauri::command]
fn todos_list(filter: Option<TodoFilter>) -> Result<Vec<Todo>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::list_todos(conn, filter.as_ref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn todos_create(app: tauri::AppHandle, input: TodoInput) -> Result<Todo, String> {
    let mut g = db::get();
    let conn = g.as_mut().ok_or("DB not initialized")?;
    let todo = todos::create_todo(conn, &input).map_err(|e| e.to_string())?;
    // Quick Add 子窗口创建后广播,主窗口据此刷新待办列表(事件契约见 tauri.ts 注释)。
    let _ = app.emit("todos://changed", &todo);
    Ok(todo)
}

#[tauri::command]
fn todos_update(id: String, patch: TodoPatch) -> Result<Todo, String> {
    let mut g = db::get();
    let conn = g.as_mut().ok_or("DB not initialized")?;
    todos::update_todo(conn, &id, &patch)
}

#[tauri::command]
fn todos_toggle(id: String, done: bool) -> Result<Todo, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::toggle_todo(conn, &id, done).map_err(|e| e.to_string())
}

#[tauri::command]
fn todos_soft_delete(id: String) -> Result<(), String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::soft_delete_todo(conn, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn todos_labels() -> Result<Vec<LabelCount>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::list_todo_labels(conn).map_err(|e| e.to_string())
}

/// 拖拽排序:把 pending 待办 `id` 移到 `before_id` 之前;`before_id`=null 移到末尾。
#[tauri::command]
fn todos_move(id: String, before_id: Option<String>) -> Result<Todo, String> {
    let mut g = db::get();
    let conn = g.as_mut().ok_or("DB not initialized")?;
    todos::move_todo(conn, &id, before_id.as_deref())
}

/// 设置 / 清除待办的计划时段(里程碑四)。`slot` 三字段传 null 即清除。
#[tauri::command]
fn todos_schedule(id: String, slot: TodoSchedule) -> Result<Todo, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::schedule_todo(conn, &id, &slot)
}

/// 取本地日期范围 `[from, to]` 内已安排的待办(含已完成),供日程页使用。
#[tauri::command]
fn todos_scheduled(from: String, to: String) -> Result<Vec<Todo>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::list_scheduled_todos(conn, &from, &to)
}

/// 取未安排计划的 pending 待办。renderer 当前不调用,保留为仓储/命令能力。
#[tauri::command]
fn todos_unscheduled() -> Result<Vec<Todo>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    todos::list_unscheduled_todos(conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn journal_list(day: String) -> Result<Vec<JournalEntry>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    journal::list_journals(conn, &day).map_err(|e| e.to_string())
}

#[tauri::command]
fn journal_list_range(from: String, to: String) -> Result<Vec<JournalEntry>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    journal::list_journals_range(conn, &from, &to).map_err(|e| e.to_string())
}

#[tauri::command]
fn journal_create(input: JournalInput) -> Result<JournalEntry, String> {
    let mut g = db::get();
    let conn = g.as_mut().ok_or("DB not initialized")?;
    journal::create_journal(conn, &input)
}

#[tauri::command]
fn journal_update(id: String, patch: JournalPatch) -> Result<JournalEntry, String> {
    let mut g = db::get();
    let conn = g.as_mut().ok_or("DB not initialized")?;
    journal::update_journal(conn, &id, &patch)
}

#[tauri::command]
fn journal_soft_delete(id: String) -> Result<(), String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    journal::soft_delete_journal(conn, &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn segments_list(day: String) -> Result<Vec<Segment>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    let now = chrono::Utc::now();
    segment::list_segments_by_day(conn, &day, now).map_err(|e| e.to_string())
}

#[tauri::command]
fn segments_update(id: String, patch: SegmentPatch) -> Result<Option<Segment>, String> {
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    segment::update_segment(conn, &id, &patch)
}

// 切片5 export:Rust 只做「拉当日数据」「写文件」「默认目录」;markdown 生成留在
// renderer(TS shared)。`export_write_file` 的 filename 由 renderer 以 `todos.md` /
// `time/<day>.md` / `journal/<day>.md` 传入(day 已先经 export_pull_day 的 assert_day)。
#[tauri::command]
fn export_write_file(dir: String, filename: String, content: String) -> Result<String, String> {
    // 防御纵深:不信任 renderer 传入的目录,只允许写设置里的导出目录(或默认目录)。
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    let default_dir = export::default_export_dir();
    let configured = settings::get_with_default(conn, settings::KEY_EXPORT_DIR);
    let allowed = export::resolve_export_dir(&configured, &default_dir);
    if export::resolve_export_dir(&dir, &default_dir) != allowed {
        return Err("export dir does not match the configured export directory".to_string());
    }
    export::write_file(&allowed, &filename, &content)
}

#[tauri::command]
fn export_default_dir() -> Result<String, String> {
    Ok(export::default_export_dir())
}

#[tauri::command]
fn export_pull_day(day: String) -> Result<ExportDayData, String> {
    export::assert_day(&day)?;
    let g = db::get();
    let conn = g.as_ref().ok_or("DB not initialized")?;
    let segments =
        segment::list_segments_by_day(conn, &day, chrono::Utc::now()).map_err(|e| e.to_string())?;
    let ids: Vec<String> = segments.iter().filter_map(|s| s.todo_id.clone()).collect();
    Ok(ExportDayData {
        journal: journal::list_journals(conn, &day).map_err(|e| e.to_string())?,
        segments,
        todo_titles: segment::fetch_todo_titles(conn, &ids).map_err(|e| e.to_string())?,
    })
}

/// 追踪能力状态(Tracking Unavailable 的取数口:主窗口横幅 / 设置页状态行)。
/// Linux 下 `available=false` + 原因(ADR 0004);Windows 恒可用。
#[tauri::command]
fn tracking_status() -> Result<platform::TrackingStatus, String> {
    Ok(platform::tracking_status())
}

#[tauri::command]
fn tracker_get_off_work() -> Result<OffWorkState, String> {
    Ok(OffWorkState {
        off_work: TRACKER.get().ok_or("tracker not ready")?.get_off_work(),
    })
}

#[tauri::command]
fn tracker_set_off_work(on: bool) -> Result<OffWorkState, String> {
    let t = TRACKER.get().ok_or("tracker not ready")?;
    let conn = GlobalConn;
    let mut deps = ProdDeps;
    t.set_off_work(&conn, &mut deps, on);
    Ok(OffWorkState {
        off_work: t.get_off_work(),
    })
}

// ---- 切片6 外壳命令(renderer 薄封装同名 invoke,形状见 `src/shared/types.ts`) ----

/// 用系统默认程序打开 URL(tauri-plugin-opener 2.5.x 的 `OpenerExt::open_url`)。
#[tauri::command]
fn shell_open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !shell::is_external_url_allowed(&url) {
        return Err("unsupported url scheme".into());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// 读剪贴板文本(tauri-plugin-clipboard-manager 2.3.x 的 `ClipboardExt::read_text`)。
/// 任何错误(空剪贴板/被占用/无文本)都归一为空串,对齐 Electron `clipboard.readText()`
/// 从不抛错——Quick Add 唤起链路不受剪贴板瞬时不可用影响。
#[tauri::command]
fn clipboard_read_text(app: tauri::AppHandle) -> Result<String, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    Ok(app.clipboard().read_text().unwrap_or_default())
}

/// 目录选择(tauri-plugin-dialog 2.7.x 的 `DialogExt` + `blocking_pick_folder`)。
/// 取消返回 None。命令为 async(插件文档要求阻塞对话框勿在主线程使用)。
#[tauri::command]
async fn dialog_pick_directory(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::{DialogExt, FilePath};
    let picked = app.dialog().file().blocking_pick_folder();
    Ok(picked.map(|fp| match fp {
        FilePath::Path(path) => path.to_string_lossy().into_owned(),
        FilePath::Url(url) => url.to_string(),
    }))
}

/// 收起 Quick Add 窗口(renderer 冲草稿后请求 hide;hide 时 emit `quickadd://hide`)。
#[tauri::command]
fn window_quick_add_hide(app: tauri::AppHandle) -> Result<(), String> {
    shell::hide_quick_add(&app);
    Ok(())
}

/// Esc 隐藏主窗口到托盘(renderer 捕获 Esc 后请求)。托盘不可用时返回错误,
/// 由 renderer 提示用户「无法隐藏」而不是把窗口藏到没有入口的状态。
#[tauri::command]
fn window_main_hide(app: tauri::AppHandle) -> Result<(), String> {
    if shell::hide_main_window(&app) {
        Ok(())
    } else {
        Err("托盘不可用，无法隐藏主窗口".to_string())
    }
}

pub fn run() {
    // 创建进程级 tracker(3c-B 由 start_tracking_system 接线)。
    TRACKER.set(Arc::new(Tracker::new())).ok();

    let app = tauri::Builder::default()
        // single-instance 必须最先注册(Tauri 文档要求,先于其它可能建窗/跑代码的插件)。
        // 第二实例:仅当其 argv 未含 --hidden 时唤起已有实例主窗口(自启动的第二实例静默退出)。
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if !shell::start_hidden_from_args(argv.into_iter()) {
                shell::show_main_window(app);
            }
        }))
        // 自启动写入 HKCU Run 时附加 --hidden,使开机实例不显示主窗口(仅托盘 + 后台追踪)。
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent, // Windows-only 应用,参数仅占位
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // 数据路径平台化(Windows 沿用旧 Electron 路径 `%APPDATA%/herbie/herbie.db`,
            // 零迁移;Linux XDG 目录 —— 见 db.rs)。
            // 打开/迁移失败不得静默 abort:弹原生错误框说明路径与原因后退出(而非 panic=abort 硬终止)。
            if let Err(e) = db::open_file(db::default_db_path()) {
                eprintln!("[db] 无法打开数据库: {e}");
                use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                let _ = app
                    .handle()
                    .dialog()
                    .message(format!(
                        "无法打开数据库:\n{e}\n\n路径:\n{}",
                        db::default_db_path().display()
                    ))
                    .title("Herbie 错误")
                    .kind(MessageDialogKind::Error)
                    .blocking_show();
                std::process::exit(1);
            }

            // 3c-B 生产接线:TRACKER 已在上面提前 set,setup 内即可启动前台钩子/
            // idle 轮询/电源事件(平台具备追踪能力时生效;Linux 为 no-op,ADR 0004)。
            start_tracking_system(app.handle());

            // 切片6 外壳:主窗口托盘驻留 + Quick Add 窗口 + 托盘 + 全局快捷键。
            let handle = app.handle();
            shell::setup_main_window(handle);
            // 无 --hidden 参数的正常启动显示主窗口(须在 close 拦截挂上之后 show,
            // 避免极速关窗绕过托盘驻留);自启动(--hidden)保持隐藏仅托盘。
            if !shell::start_hidden_from_args(std::env::args()) {
                shell::show_main_window(handle);
            }
            shell::create_quick_add_window(handle);
            if let Err(err) = shell::create_tray(handle) {
                // 托盘不可用时 close 拦截会放行关闭,避免窗口隐藏后无法恢复。
                eprintln!("[shell] 创建托盘失败,关闭窗口将直接退出: {err}");
            }
            shell::register_main_shortcut(handle);
            shell::register_shortcut(handle);
            // 更新子系统:内嵌 SHA 的构建(CI nightly/CI artifact)启动自动检查线程
            // (首查 30s 后,此后每 24h);本地/dev 构建无 SHA,更新功能整体禁用。
            if update::build_sha().is_some() {
                update::start_update_check_system(handle);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            settings_get,
            settings_set,
            settings_get_all,
            todos_list,
            todos_create,
            todos_update,
            todos_toggle,
            todos_soft_delete,
            todos_labels,
            todos_move,
            todos_schedule,
            todos_scheduled,
            todos_unscheduled,
            journal_list,
            journal_list_range,
            journal_create,
            journal_update,
            journal_soft_delete,
            segments_list,
            segments_update,
            export_write_file,
            export_default_dir,
            export_pull_day,
            tracking_status,
            tracker_get_off_work,
            tracker_set_off_work,
            shell_open_external,
            clipboard_read_text,
            dialog_pick_directory,
            window_quick_add_hide,
            window_main_hide,
            update::update_check,
            update::update_get_state,
            update::update_get_version,
            update::update_apply
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    let exit_code = app.run_return(|app, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            // 唯一退出路径是托盘「退出」;此处拆除追踪(join 轮询 + 关开放段/前台钩子)、
            // 反注册快捷键。DB 由进程退出回收(WAL 安全)。
            // 注:不在此处 destroy 窗口,否则会触发 tauri 第二次 ExitRequested(code=None),
            // 干扰退出码(Cli 侧已知行为)。窗口在 RunEvent::Exit 的 cleanup_before_exit 中
            // 自动隐藏;退出时 WebView2 的 `Chrome_WidgetWin_0` 类注销 1412 日志是上游
            // 无害错误(tauri #7606 upsteam),不影响退出码。
            shell::QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
            stop_tracking_system();
            update::stop_update_check_system();
            shell::unregister_main_shortcut(app);
            shell::unregister_shortcut(app);
        } else if let tauri::RunEvent::Exit = event {
            let _ = event;
        }
    });
    std::process::exit(exit_code);
}

#[cfg(test)]
mod config_tests {
    #[test]
    fn tauri_config_sets_content_security_policy() {
        let raw = include_str!("../tauri.conf.json");
        let config: serde_json::Value = serde_json::from_str(raw).unwrap();
        let security = &config["app"]["security"];
        let csp = security["csp"].as_str().unwrap_or_default();
        assert!(csp.contains("default-src 'self'"), "csp: {csp}");
        assert!(
            csp.contains("connect-src ipc: http://ipc.localhost"),
            "csp must allow Tauri IPC: {csp}"
        );
        let dev_csp = security["devCsp"].as_str().unwrap_or_default();
        assert!(
            dev_csp.contains("ws://localhost:5173"),
            "devCsp must allow Vite HMR websocket: {dev_csp}"
        );
    }
}
