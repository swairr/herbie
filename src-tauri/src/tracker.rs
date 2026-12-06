//! tracker 状态机 + 电源/idle 分支,逐字翻译 `src/main/tracker.ts` 的 `createTracker`。
//!
//! 与 TS 的关键差异(为可测 + 可并发的设计,见 `.kilo/plans/...md` 3b 契约):
//! - 状态寄生于 `Arc<Mutex<TrackerState>>`,所有公开方法取 `&self`,从而:
//!   (1) 命令层可持有 `Arc<Tracker>` 与 `OnceLock` 共享同一实例;
//!   (2) `gate_notifier` 返回的 `GatedNotifier` 持同一 `Arc`,其回调跨闭包 mutate 状态。
//! - DB 连接经 `ConnAccess` 抽象:`GlobalConn`(prod 锁全局 `db::get()`)/
//!   `LocalConn`(test 锁局部 `Arc<Mutex<Connection>>`),仓储函数仍取 `&Connection`。
//! - DI:`TrackerDeps` 仅暴露"当前空闲秒"与"本机时刻"两个纯取值。`ProdDeps::get_idle_sec`
//!   经 `platform/` 门面取真实平台值(Windows:GetLastInputInfo;Linux 恒 0,追踪未实现,
//!   见 ADR 0004),电源/锁屏路由接到 `lib.rs::start_tracking_system`(生产接线);
//!   测试仍用 `FakeDeps` 直接驱动 `poll` / `on_power` —— 等价于 TS 的 `deps.fire(...)`。
//!
//! 锁顺序:始终「先 state 后 db」——方法先锁 `self.state`,再在需要写库时经
//! `conn.lock_conn` 锁连接。3b 无并发场景,该顺序留作 3c 注意锚点。

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Local, Utc};
use serde::Serialize;

use crate::hook::{HookNotifier, WinHookEvent};
use crate::segment::{self, OpenSegmentInput, SegmentKind};
use crate::settings;

const IDLE_PROCESS: &str = "[idle]";
const DEFAULT_THRESHOLD_SEC: u64 = 300;

/// tracker 的 off-work 状态,序列化 camelCase 为 `{ offWork: bool }`,对齐 renderer
/// 薄封装 `invoke<OffWorkState>`(见 `src/shared/types.ts` 的 `OffWorkState`)。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OffWorkState {
    pub off_work: bool,
}

/// 统一的连接访问:`lock_conn` 在持连接锁期间执行闭包。仓储函数仍取 `&Connection`:这里
/// 只是把"连接怎么锁"这件事抽出去,使 prod(全局单例)与 test(局部内存库)共用同一状态机。
///
/// 方法带泛型,故本 trait **非 object-safe**(刻意如此);调用处用 `<C: ConnAccess>` 泛型
/// 而非 `&dyn`,既允许 list 在闭包内按值返回任意类型,也保证 `Connection` 在闭包内零拷贝借用。
pub trait ConnAccess: Send + Sync {
    fn lock_conn<R>(&self, f: impl FnOnce(&rusqlite::Connection) -> R) -> R;
}

/// prod 连接器:锁全局 `db::get()` 后借 `&Connection`。
pub struct GlobalConn;
impl ConnAccess for GlobalConn {
    fn lock_conn<R>(&self, f: impl FnOnce(&rusqlite::Connection) -> R) -> R {
        let g = crate::db::get();
        match g.as_ref() {
            Some(c) => f(c),
            None => panic!("DB not initialized"),
        }
    }
}

/// test 连接器:锁局部 `Arc<Mutex<Connection>>` 后借 `&Connection`。各测试独立持有的局部
/// 连接避免 cargo test 多线程并行下共享全局单例的竞态(切片1 教训)。仅测试使用。
#[allow(dead_code)]
pub struct LocalConn(Arc<Mutex<rusqlite::Connection>>);
impl LocalConn {
    #[allow(dead_code)]
    pub fn new(conn: Arc<Mutex<rusqlite::Connection>>) -> Self {
        Self(conn)
    }
}
impl ConnAccess for LocalConn {
    fn lock_conn<R>(&self, f: impl FnOnce(&rusqlite::Connection) -> R) -> R {
        let g = self.0.lock().expect("conn poisoned");
        f(&g)
    }
}

/// 对齐 spike 的 4 个电源/会话事件;`start()` 的真实 power 路由留 3c,测试直接构造此枚举
/// 调 `on_power` 驱动,等价于 TS `deps.fire('lock' | 'suspend')`。
/// Linux 追踪未实现(ADR 0004):无生产构造点(`win/power.rs` 不编译),allow 抑制
/// dead_code 警告 —— 匹配分支仍由测试覆盖。
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    Suspend,
    Resume,
    SessionLock,
    SessionUnlock,
}

/// DI 表面:仅暴露 tracker 状态机所需的两个取值。`get_idle_sec` 在 prod 由 3c-B 接
/// 真实 `GetLastInputInfo`(见 `ProdDeps`);`now_local` 即本机墙钟。
pub trait TrackerDeps {
    fn get_idle_sec(&mut self) -> u64;
    fn now_local(&mut self) -> DateTime<Local>;
}

/// prod deps:`now_local` 即 `Local::now()`;`get_idle_sec` 经 `platform/` 门面取真实
/// 平台空闲秒(Windows:GetLastInputInfo + GetTickCount64 差值;Linux 追踪未实现恒 0,
/// 仅 off-work 命令路径可触达,无记录效果 —— ADR 0004)。
pub struct ProdDeps;
impl TrackerDeps for ProdDeps {
    fn get_idle_sec(&mut self) -> u64 {
        crate::platform::get_idle_sec()
    }
    fn now_local(&mut self) -> DateTime<Local> {
        Local::now()
    }
}

/// 可变状态(被 `Arc<Mutex<...>>` 包裹)。字段对齐 TS 的闭包变量:
/// `offWork` / `wasIdle` / `started`;`enabled` / `enabled_at` 为活动记录可选功能新增:
/// 关闭后丢弃所有采集事件,重新开启时用 `enabled_at` 避免把关闭期间的空闲补记成片段。
struct TrackerState {
    off_work: bool,
    was_idle: bool,
    started: bool,
    enabled: bool,
    enabled_at: Option<DateTime<Local>>,
    /// 锁屏/挂起/解锁后,下一次 idle 段的起点不得早于此时刻(避免与已关闭的活动段重叠)。
    idle_clamp_at: Option<DateTime<Local>>,
}

pub struct Tracker {
    state: Arc<Mutex<TrackerState>>,
}

impl Tracker {
    pub fn new() -> Tracker {
        Tracker {
            state: Arc::new(Mutex::new(TrackerState {
                off_work: false,
                was_idle: false,
                started: false,
                enabled: true,
                enabled_at: None,
                idle_clamp_at: None,
            })),
        }
    }

    /// 读 `idleThresholdSec`,有限且 >0 用之,否则默认 300。逐字对齐 TS `threshold()`。
    pub fn threshold<C: ConnAccess>(&self, conn: &C) -> u64 {
        let raw =
            conn.lock_conn(|c| settings::get_with_default(c, settings::KEY_IDLE_THRESHOLD_SEC));
        raw.parse::<u64>()
            .ok()
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_THRESHOLD_SEC)
    }

    /// 翻译 TS `poll()`。先锁 state,再取 idle/now;off-work 与 idle 跨阈/open-idle/close-idle
    /// 分支逐字对照。写库经 `conn.lock_conn`。
    pub fn poll<C: ConnAccess>(&self, conn: &C, deps: &mut impl TrackerDeps) {
        let mut st = self.state.lock().expect("state poisoned");
        if !st.enabled {
            return;
        }
        let idle_sec = deps.get_idle_sec();
        let now = deps.now_local();
        // 心跳:记录最后活跃时刻,供启动时给异常退出遗留的开放段封口(不用重启时刻)。
        let heartbeat = crate::time::iso_utc_z_millis(now.with_timezone(&Utc));
        conn.lock_conn(|c| {
            let _ = settings::set(c, settings::KEY_TRACKER_HEARTBEAT, &heartbeat);
        });
        if st.off_work {
            // 下班期间不写段;仅靠 idle 归 0 判定返岗。
            if idle_sec == 0 && st.was_idle {
                st.off_work = false;
                st.was_idle = false;
            } else if idle_sec > 0 {
                st.was_idle = true;
            }
            return;
        }
        let thr = self.threshold(conn);
        if idle_sec >= thr && !st.was_idle {
            // 刚进 idle:在"最后一次输入"瞬时关掉当前活动段,并从同一瞬时开 idle 段。
            // 若刚重新开启活动记录,则把起点钳制到开启时刻,避免把关闭期间补记成空闲。
            let mut last_input = (now - Duration::seconds(idle_sec as i64)).with_timezone(&Utc);
            if let Some(at) = st.enabled_at {
                let at = at.with_timezone(&Utc);
                if last_input < at {
                    last_input = at;
                }
            }
            if let Some(at) = st.idle_clamp_at {
                let at = at.with_timezone(&Utc);
                if last_input < at {
                    last_input = at;
                }
            }
            let last_input_iso = crate::time::iso_utc_z_millis(last_input);
            conn.lock_conn(|c| {
                if let Err(err) = segment::close_open(c, &last_input_iso) {
                    eprintln!("[tracker] 进入空闲时关闭开放段失败: {err}");
                }
                let _ = segment::open_segment(
                    c,
                    &OpenSegmentInput {
                        process_name: IDLE_PROCESS.to_string(),
                        title: String::new(),
                        kind: Some(SegmentKind::Idle),
                        start_at: Some(last_input_iso.clone()),
                        todo_id: None,
                    },
                );
            });
            st.was_idle = true;
            st.idle_clamp_at = None;
        } else if idle_sec == 0 && st.was_idle {
            // 从 idle 返岗:用"当前时刻"关闭开放 idle 段。
            let iso = crate::time::iso_utc_z_millis(now.with_timezone(&Utc));
            conn.lock_conn(|c| {
                if let Err(err) = segment::close_open(c, &iso) {
                    eprintln!("[tracker] 结束空闲时关闭开放段失败: {err}");
                }
            });
            st.was_idle = false;
        }
        // 用户有输入:锁屏/挂起留下的 idle 起点钳制不再需要。
        if idle_sec == 0 {
            st.idle_clamp_at = None;
        }
        // 首次 poll 后 enabled_at 使命完成(普通空闲回填继续用真实最后输入时刻)。
        st.enabled_at = None;
    }

    /// 翻译 TS `onPower(name)`。suspend/lock 关当前开放段并清 wasIdle;
    /// resume/unlock 仅清 wasIdle(不开新段,段由后续前台事件自然开)。
    ///
    /// 两种事件都记录 `idle_clamp_at`:锁屏前若已空闲一段时间,下一次 poll 的
    /// 「最后输入时刻」会早于锁屏时刻,若不钳制会与刚关闭的活动段重复计时。
    /// 时间统一取注入的 `deps.now_local()`(不再混用 `todos::now_iso()`)。
    pub fn on_power<C: ConnAccess>(&self, conn: &C, deps: &mut impl TrackerDeps, name: PowerEvent) {
        let mut st = self.state.lock().expect("state poisoned");
        if !st.enabled {
            return;
        }
        match name {
            PowerEvent::Suspend | PowerEvent::SessionLock => {
                let now = deps.now_local();
                let iso = crate::time::iso_utc_z_millis(now.with_timezone(&Utc));
                conn.lock_conn(|c| {
                    if let Err(err) = segment::close_open(c, &iso) {
                        eprintln!("[tracker] 电源事件关闭开放段失败: {err}");
                    }
                });
                st.was_idle = false;
                st.idle_clamp_at = Some(now);
            }
            PowerEvent::Resume | PowerEvent::SessionUnlock => {
                st.was_idle = false;
                st.idle_clamp_at = Some(deps.now_local());
            }
        }
    }

    /// 翻译 TS `setOffWork(on)`。on && !offWork → 关开放段 + 置 offWork + 清 wasIdle;
    /// !on && offWork → 仅清 offWork。
    pub fn set_off_work<C: ConnAccess>(&self, conn: &C, deps: &mut impl TrackerDeps, on: bool) {
        let mut st = self.state.lock().expect("state poisoned");
        // 活动记录关闭时「下班」入口已隐藏/禁用;此处防御性忽略,避免写入关段。
        if !st.enabled {
            return;
        }
        if on && !st.off_work {
            let iso = crate::time::iso_utc_z_millis(deps.now_local().with_timezone(&Utc));
            conn.lock_conn(|c| {
                if let Err(err) = segment::close_open(c, &iso) {
                    eprintln!("[tracker] 进入下班时关闭开放段失败: {err}");
                }
            });
            st.off_work = true;
            st.was_idle = false;
        } else if !on && st.off_work {
            st.off_work = false;
        }
    }

    pub fn get_off_work(&self) -> bool {
        self.state.lock().expect("state poisoned").off_work
    }

    /// 活动记录开关(可选功能)。关闭时立即关掉开放段并停止一切采集;重新开启时记录
    /// 开启时刻,首个 poll 用它钳制 idle 起点,避免把关闭期间补记成空闲片段。
    pub fn set_enabled<C: ConnAccess>(&self, conn: &C, deps: &mut impl TrackerDeps, on: bool) {
        let mut st = self.state.lock().expect("state poisoned");
        if st.enabled == on {
            return;
        }
        if on {
            st.enabled = true;
            st.off_work = false;
            st.was_idle = false;
            st.enabled_at = Some(deps.now_local());
            st.idle_clamp_at = None;
        } else {
            let iso = crate::time::iso_utc_z_millis(deps.now_local().with_timezone(&Utc));
            conn.lock_conn(|c| {
                if let Err(err) = segment::close_open(c, &iso) {
                    eprintln!("[tracker] 关闭活动记录时关闭开放段失败: {err}");
                }
            });
            st.enabled = false;
            st.off_work = false;
            st.was_idle = false;
            st.enabled_at = None;
            st.idle_clamp_at = None;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.state.lock().expect("state poisoned").enabled
    }

    /// 启动:置 `started=true`。3c-B 在 `lib.rs::start_tracking_system` 完成生产接线
    /// (前台钩子 + idle 轮询 + 电源路由),本方法由 `start_tracking_system` 调用以保持
    /// 语义完整;`started` 标志当前仅供状态确认,轮询/电源不依赖它。`deps` 为未来依赖
    /// 锚点(当前未用,前缀 `_` 抑制告警)。
    pub fn start(&self, _deps: &mut impl TrackerDeps) {
        self.state.lock().expect("state poisoned").started = true;
    }

    /// 翻译 TS `gateNotifier(real)`:把任意 `HookNotifier` 包一层,使其回调在每条前台
    /// 事件到来时先"返岗"(offWork=false + wasIdle=false)再转发原始事件 —— off-work
    /// 期间被搁置的前台事件因此被提升为正常开工信号。
    pub fn gate_notifier<R: HookNotifier>(&self, real: R) -> GatedNotifier<R> {
        GatedNotifier {
            state: self.state.clone(),
            real,
        }
    }
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

/// `gateNotifier` 的产物:持同一 `state`(与 `Tracker` 共享可变状态)与被包的真实通知器。
pub struct GatedNotifier<R: HookNotifier> {
    state: Arc<Mutex<TrackerState>>,
    real: R,
}

impl<R: HookNotifier> HookNotifier for GatedNotifier<R> {
    fn start(&mut self, mut cb: Box<dyn FnMut(WinHookEvent) + Send + 'static>) {
        let state = self.state.clone();
        self.real.start(Box::new(move |e: WinHookEvent| {
            {
                let mut st = state.lock().expect("state poisoned");
                // 活动记录关闭期间丢弃前台事件:不返岗、不开段。
                if !st.enabled {
                    return;
                }
                st.off_work = false;
                st.was_idle = false;
                st.enabled_at = None;
            }
            cb(e);
        }));
    }
    fn stop(&mut self) {
        self.real.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::run_migrations;
    use crate::todos::now_iso;
    use chrono::TimeZone;
    use rusqlite::Connection;

    // 等价 TS `fakeDeps`:可变 idle/now_ms,`setIdle`/`advance`/`nowMs`。
    struct FakeDeps {
        idle: u64,
        now_ms: i64,
    }
    impl FakeDeps {
        fn new() -> Self {
            // 等价 TS `Date.UTC(2026,7,3,10,0,0)`(月 0-indexed → 8 月)。
            Self {
                idle: 0,
                now_ms: Utc
                    .with_ymd_and_hms(2026, 8, 3, 10, 0, 0)
                    .unwrap()
                    .timestamp_millis(),
            }
        }
        fn set_idle(&mut self, s: u64) {
            self.idle = s;
        }
        fn advance(&mut self, ms: i64) {
            self.now_ms += ms;
        }
    }
    impl TrackerDeps for FakeDeps {
        fn get_idle_sec(&mut self) -> u64 {
            self.idle
        }
        fn now_local(&mut self) -> DateTime<Local> {
            Local.timestamp_millis_opt(self.now_ms).unwrap()
        }
    }

    // 等价 TS `fakeNotifier`:存一条 cb,`emit` 命中。cb 存 `Arc<Mutex<Option<cb>>>`,
    // 以便克隆出句柄在外部 emit(对应 JS 对象引用语义)—— gateNotifier 按值取走后,
    // 该句柄仍与被包的 FakeHook 共享同一 cb 存储。
    type HookCallback = Arc<Mutex<Option<Box<dyn FnMut(WinHookEvent) + Send + 'static>>>>;

    #[derive(Clone)]
    struct FakeHook {
        cb: HookCallback,
    }
    impl FakeHook {
        fn new() -> Self {
            Self {
                cb: Arc::new(Mutex::new(None)),
            }
        }
        fn emit(&mut self, e: WinHookEvent) {
            let mut g = self.cb.lock().unwrap();
            if let Some(cb) = g.as_mut() {
                cb(e);
            }
        }
    }
    impl HookNotifier for FakeHook {
        fn start(&mut self, cb: Box<dyn FnMut(WinHookEvent) + Send + 'static>) {
            *self.cb.lock().unwrap() = Some(cb);
        }
        fn stop(&mut self) {
            *self.cb.lock().unwrap() = None;
        }
    }

    // `make()`:( Arc<Mutex<Connection>>, Arc<LocalConn> )。局部内存库 + fk + 迁移。
    fn make() -> (Arc<Mutex<Connection>>, Arc<LocalConn>) {
        let mut conn = Connection::open_in_memory().unwrap();
        let _ = conn.pragma_update(None, "foreign_keys", "ON");
        run_migrations(&mut conn).unwrap();
        let conn = Arc::new(Mutex::new(conn));
        let ca = Arc::new(LocalConn::new(conn.clone()));
        (conn, ca)
    }

    fn with_conn<F, R>(conn: &Arc<Mutex<Connection>>, f: F) -> R
    where
        F: FnOnce(&Connection) -> R,
    {
        f(&conn.lock().unwrap())
    }

    // ①跨阈开 idle 段。
    #[test]
    fn opens_an_idle_segment_when_idle_crosses_threshold() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        t.start(&mut deps);
        deps.set_idle(12);
        deps.advance(12_000);
        t.poll(&*ca, &mut deps);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, SegmentKind::Idle);
        assert_eq!(rows[0].process_name, "[idle]");
        assert!(rows[0].end_at.is_none());
    }

    // ②idle 归 0 关闭。
    #[test]
    fn closes_the_idle_segment_when_idle_returns_to_0() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        t.start(&mut deps);
        deps.set_idle(12);
        deps.advance(12_000);
        t.poll(&*ca, &mut deps);
        assert_eq!(with_conn(&conn, |c| segment::list_all(c).unwrap()).len(), 1);
        deps.set_idle(0);
        deps.advance(5_000);
        t.poll(&*ca, &mut deps);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert!(rows[0].end_at.is_some());
    }

    // ③suspend/lock closeOpen 不开 idle。
    #[test]
    fn suspend_and_lock_close_open_segment_without_creating_idle() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        let t = Tracker::new();
        t.start(&mut deps);
        t.on_power(&*ca, &mut deps, PowerEvent::SessionLock);
        t.on_power(&*ca, &mut deps, PowerEvent::Suspend);
        assert_eq!(with_conn(&conn, |c| segment::list_all(c).unwrap()).len(), 0);
    }

    // ④setOffWork(true) 关开放段 + gated foreground 清 offWork。
    #[test]
    fn set_off_work_true_closes_open_and_gated_foreground_clears_off_work() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        let t = Tracker::new();
        let hook = FakeHook::new();
        let mut emit = hook.clone();
        let mut gated = t.gate_notifier(hook);
        let received = Arc::new(Mutex::new(None));
        let received_cb = received.clone();
        gated.start(Box::new(move |e: WinHookEvent| {
            *received_cb.lock().unwrap() = Some(e);
        }));
        t.start(&mut deps);
        t.set_off_work(&*ca, &mut deps, true);
        assert!(t.get_off_work());
        emit.emit(WinHookEvent {
            kind: "foreground",
            hwnd: 1,
            process_name: "a.exe".into(),
            title: "A".into(),
        });
        assert!(!t.get_off_work());
        assert!(received.lock().unwrap().is_some());
        let _ = &ca;
        let _ = &conn;
    }

    // ⑤off-work 期间 idle poll 写 0 段;idle 归 0 清 offWork。
    fn open_activity_at(conn: &std::sync::Arc<Mutex<Connection>>, start: &str) {
        with_conn(conn, |c| {
            segment::open_segment(
                c,
                &OpenSegmentInput {
                    process_name: "a.exe".into(),
                    title: String::new(),
                    kind: None,
                    todo_id: None,
                    start_at: Some(start.into()),
                },
            )
            .unwrap()
        });
    }

    #[test]
    fn lock_while_idle_starts_idle_segment_at_lock_time() {
        let (conn, ca) = make();
        open_activity_at(&conn, "2026-08-03T10:00:00.000Z");
        let mut deps = FakeDeps::new();
        deps.set_idle(600);
        deps.advance(600_000); // 10:10 锁屏,最后输入仍是 10:00
        let t = Tracker::new();
        t.on_power(&*ca, &mut deps, PowerEvent::SessionLock);
        t.poll(&*ca, &mut deps);

        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].end_at.as_deref(), Some("2026-08-03T10:10:00.000Z"));
        assert_eq!(rows[1].kind, SegmentKind::Idle);
        // 不能从最后一次输入(10:00)起算,否则与已关闭的活动段重叠 10 分钟。
        assert_eq!(rows[1].start_at, "2026-08-03T10:10:00.000Z");
    }

    #[test]
    fn unlock_while_idle_starts_idle_segment_at_unlock_time() {
        let (conn, ca) = make();
        open_activity_at(&conn, "2026-08-03T10:00:00.000Z");
        let mut deps = FakeDeps::new();
        deps.set_idle(600);
        deps.advance(600_000);
        let t = Tracker::new();
        t.on_power(&*ca, &mut deps, PowerEvent::SessionLock);
        deps.advance(600_000); // 10:20 解锁,期间无输入
        t.on_power(&*ca, &mut deps, PowerEvent::SessionUnlock);
        t.poll(&*ca, &mut deps);

        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].kind, SegmentKind::Idle);
        assert_eq!(rows[1].start_at, "2026-08-03T10:20:00.000Z");
    }

    #[test]
    fn poll_writes_tracker_heartbeat() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        let t = Tracker::new();
        t.poll(&*ca, &mut deps);
        let heartbeat =
            with_conn(&conn, |c| settings::get(c, settings::KEY_TRACKER_HEARTBEAT)).unwrap();
        assert_eq!(heartbeat, "2026-08-03T10:00:00.000Z");
    }

    #[test]
    fn idle_poll_during_off_work_writes_nothing() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        t.start(&mut deps);
        t.set_off_work(&*ca, &mut deps, true);
        deps.set_idle(60);
        deps.advance(60_000);
        t.poll(&*ca, &mut deps);
        assert_eq!(with_conn(&conn, |c| segment::list_all(c).unwrap()).len(), 0);
        deps.set_idle(0);
        t.poll(&*ca, &mut deps);
        assert!(!t.get_off_work());
    }

    // ⑥gated foreground 在结束 off-work 后开新段。
    #[test]
    fn gated_foreground_opens_new_segment_after_ending_off_work() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        let t = Tracker::new();
        let hook = FakeHook::new();
        let mut emit = hook.clone();
        let mut current_hwnd: i64 = -1;
        let ca_for_cb = ca.clone();
        let mut gated = t.gate_notifier(hook);
        gated.start(Box::new(move |e: WinHookEvent| {
            if e.kind == "namechange" && current_hwnd != e.hwnd {
                return;
            }
            current_hwnd = e.hwnd;
            ca_for_cb.lock_conn(|c| {
                segment::close_open(c, &now_iso()).unwrap();
                let _ = segment::open_segment(
                    c,
                    &OpenSegmentInput {
                        process_name: e.process_name.clone(),
                        title: e.title.clone(),
                        kind: None,
                        todo_id: None,
                        start_at: None,
                    },
                );
            });
        }));
        t.start(&mut deps);
        t.set_off_work(&*ca, &mut deps, true);
        emit.emit(WinHookEvent {
            kind: "foreground",
            hwnd: 1,
            process_name: "a.exe".into(),
            title: "A".into(),
        });
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].process_name, "a.exe");
    }

    // ⑦从 idle 经 foreground 返回后下一 poll 不关新 activity 段。
    #[test]
    fn returning_from_idle_via_foreground_keeps_next_activity_open() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        let hook = FakeHook::new();
        let mut emit = hook.clone();
        let mut current_hwnd: i64 = -1;
        let ca_for_cb = ca.clone();
        let mut gated = t.gate_notifier(hook);
        gated.start(Box::new(move |e: WinHookEvent| {
            if e.kind == "namechange" && current_hwnd != e.hwnd {
                return;
            }
            current_hwnd = e.hwnd;
            ca_for_cb.lock_conn(|c| {
                segment::close_open(c, &now_iso()).unwrap();
                let _ = segment::open_segment(
                    c,
                    &OpenSegmentInput {
                        process_name: e.process_name.clone(),
                        title: e.title.clone(),
                        kind: None,
                        todo_id: None,
                        start_at: None,
                    },
                );
            });
        }));
        t.start(&mut deps);
        // 1) 进 idle:poll 开 idle 段。
        deps.set_idle(15);
        deps.advance(15_000);
        t.poll(&*ca, &mut deps);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, SegmentKind::Idle);
        assert!(rows[0].end_at.is_none());
        // 2) foreground 返岗:idle 关 + activity 开。
        emit.emit(WinHookEvent {
            kind: "foreground",
            hwnd: 2,
            process_name: "a.exe".into(),
            title: "A".into(),
        });
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 2);
        let idle_seg = rows.iter().find(|r| r.kind == SegmentKind::Idle).unwrap();
        let act_seg = rows
            .iter()
            .find(|r| r.kind == SegmentKind::Activity)
            .unwrap();
        assert!(idle_seg.end_at.is_some());
        assert!(act_seg.end_at.is_none());
        // 3) 下一 poll,active(idle 0):新 activity 段保持开放。
        deps.set_idle(0);
        deps.advance(5_000);
        t.poll(&*ca, &mut deps);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 2);
        let act_seg_after = rows
            .iter()
            .find(|r| r.kind == SegmentKind::Activity)
            .unwrap();
        assert!(act_seg_after.end_at.is_none());
    }

    // ⑧活动记录关闭:忽略 idle poll 与前台事件,不产生任何片段。
    #[test]
    fn disabled_activity_ignores_poll_and_foreground() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        let hook = FakeHook::new();
        let mut emit = hook.clone();
        let received = Arc::new(Mutex::new(false));
        let received_cb = received.clone();
        let mut gated = t.gate_notifier(hook);
        gated.start(Box::new(move |_e: WinHookEvent| {
            *received_cb.lock().unwrap() = true;
        }));
        t.start(&mut deps);
        t.set_enabled(&*ca, &mut deps, false);
        deps.set_idle(60);
        deps.advance(60_000);
        t.poll(&*ca, &mut deps);
        emit.emit(WinHookEvent {
            kind: "foreground",
            hwnd: 1,
            process_name: "a.exe".into(),
            title: "A".into(),
        });
        assert!(!*received.lock().unwrap());
        assert_eq!(with_conn(&conn, |c| segment::list_all(c).unwrap()).len(), 0);
    }

    // ⑨关闭活动记录时立即关闭开放段。
    #[test]
    fn disabling_activity_closes_open_segment() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        let t = Tracker::new();
        t.start(&mut deps);
        with_conn(&conn, |c| {
            segment::open_segment(
                c,
                &OpenSegmentInput {
                    process_name: "a.exe".into(),
                    title: "A".into(),
                    kind: None,
                    todo_id: None,
                    start_at: None,
                },
            )
            .unwrap();
        });
        t.set_enabled(&*ca, &mut deps, false);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert!(rows[0].end_at.is_some());
        assert!(!t.is_enabled());
    }

    // ⑩重新开启后首个 idle poll 从开启时刻起记,不补记关闭期间的空闲。
    #[test]
    fn reenabling_clamps_idle_start_to_enable_time() {
        let (conn, ca) = make();
        let mut deps = FakeDeps::new();
        with_conn(&conn, |c| {
            settings::set(c, settings::KEY_IDLE_THRESHOLD_SEC, "10").unwrap()
        });
        let t = Tracker::new();
        t.start(&mut deps);
        t.set_enabled(&*ca, &mut deps, false);
        deps.advance(3_600_000);
        t.set_enabled(&*ca, &mut deps, true);
        let expected_start = crate::time::iso_utc_z_millis(deps.now_local().with_timezone(&Utc));
        deps.set_idle(60);
        t.poll(&*ca, &mut deps);
        let rows = with_conn(&conn, |c| segment::list_all(c).unwrap());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, SegmentKind::Idle);
        assert_eq!(rows[0].start_at, expected_start);
        assert!(t.is_enabled());
    }
}
