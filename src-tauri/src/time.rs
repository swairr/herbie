//! 纯时间函数,逐行翻译 `src/shared/time.ts` 的 `dayBounds` 与 `splitAtMidnight`。
//!
//! `formatLocalShort/nowIso/formatDuration/durationMs` 等其余 time 函数**不**翻译
//! (留 TS renderer 用唯一来源)。此处仅实现写/读路径(切片3 segments 查询)所需的两条。
//!
//! 时区语义:`dayBounds` 的本地午夜依赖运行时**本地时区**(等价 JS
//! `new Date(y,m-1,d,0,0,0,0)` 的本地构造),用 `chrono::Local`。次日边界按**本地日历**
//! 的下一个午夜计算(而不是固定 24h),因此夏令时切换日也能得到 23h / 25h 的正确区间。
//! 返回的 `start_ms/end_ms` 为 UTC 毫秒整型;`start_iso/end_iso` 为该瞬时绝对 UTC 形式
//! (`...Z`,毫秒精度),与存储侧 `now_iso()` 同形,从而与 `startAt` 列做字典序预筛。
//!
//! ISO 解析兼容两种存储形态:**带 offset/`Z`** 的绝对时间,以及 **naive**
//! (`2026-08-03T10:00:00`,JS `new Date` 解释为 LOCAL)。先按 rfc3339 解析,失败则按
//! naive 解释为本地墙钟,再转 UTC 毫秒。

use chrono::{
    DateTime, Local, LocalResult, NaiveDate, NaiveDateTime, Offset, SecondsFormat, TimeZone, Utc,
};
use serde::Serialize;

use crate::segment::Segment;

/// `DayBounds`:本地自然日 `[start, end)` 的 UTC 毫秒边界与对应 ISO 串。
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DayBounds {
    pub start_ms: i64,
    pub end_ms: i64,
    pub start_iso: String,
    pub end_iso: String,
}

/// 把本地墙钟解析为瞬时。歧义(秋季回拨重复的小时)取较早者;不存在(春季进时跳过)
/// 按跳变前的 UTC 偏移解释,与 JS `new Date(y, m-1, d, h, mi)` 的规范化一致。
fn resolve_local<Tz: TimeZone>(tz: &Tz, naive: NaiveDateTime) -> Option<DateTime<Tz>> {
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(dt) => Some(dt),
        LocalResult::Ambiguous(earlier, _) => Some(earlier),
        LocalResult::None => {
            let before = (1..=180).find_map(|m| {
                tz.from_local_datetime(&(naive - chrono::Duration::minutes(m)))
                    .earliest()
            })?;
            let offset = before.offset().fix().local_minus_utc();
            let utc = Utc.from_utc_datetime(&naive) - chrono::Duration::seconds(i64::from(offset));
            Some(tz.from_utc_datetime(&utc.naive_utc()))
        }
    }
}

/// `YYYY-MM-DD` → 本地日历日;超出当月天数时按 JS 语义向后滚动(`2026-02-30` → 03-02)。
fn local_date_parts(local_date: &str) -> Option<NaiveDate> {
    let mut parts = local_date.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) {
        return None;
    }
    NaiveDate::from_ymd_opt(y, m, 1)?.checked_add_signed(chrono::Duration::days(i64::from(d) - 1))
}

/// `YYYY-MM-DD` → 规范化日期串(零填充、溢出日按 JS 滚动,如 `2026-02-30` → `2026-03-02`)。
/// 非法输入返回 `None`;todos 的计划日与 journal 的 date 共用这一入口。
pub fn normalize_local_date(raw: &str) -> Option<String> {
    local_date_parts(raw).map(|d| d.format("%Y-%m-%d").to_string())
}

/// 在指定时区计算本地自然日 `[start, end)` 的边界。生产代码用 [`day_bounds`] 的
/// 运行时本地时区;泛型版本供固定时区(夏令时)测试使用。
pub fn day_bounds_in<Tz: TimeZone>(tz: &Tz, local_date: &str) -> Option<DayBounds> {
    let date = local_date_parts(local_date)?;
    let start = resolve_local(tz, date.and_hms_opt(0, 0, 0)?)?;
    let end = resolve_local(tz, date.succ_opt()?.and_hms_opt(0, 0, 0)?)?;
    let start_ms = start.timestamp_millis();
    let end_ms = end.timestamp_millis();
    Some(DayBounds {
        start_ms,
        end_ms,
        start_iso: ms_to_iso_utc(start_ms),
        end_iso: ms_to_iso_utc(end_ms),
    })
}

/// 本地日历日 -> 提供毫秒和 ISO 边界。无效输入（不是三个用连字符分隔的数字，
/// 或不存在的日期）返回 `None`。
pub fn day_bounds(local_date: &str) -> Option<DayBounds> {
    day_bounds_in(&Local, local_date)
}

/// 本地时区 `YYYY-MM-DD`,等价 TS `localDateString(nowIso())`:
/// 把 UTC 绝对时刻换算到运行时本地时区的墙钟日期。入参恒为有效时刻,故无 TS 对
/// 无效 ISO 返回空串的分支。
pub fn local_date_string(now_utc: DateTime<Utc>) -> String {
    now_utc.with_timezone(&Local).format("%Y-%m-%d").to_string()
}

/// 在指定时区解析 ISO 字符串为 UTC 毫秒(泛型版本,供固定时区测试)。
fn parse_iso_to_ms_in<Tz: TimeZone>(tz: &Tz, s: &str) -> Option<i64> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    // naive：匹配无 offset 的存储形式；可选毫秒位。歧义/不存在的本地时刻按 JS 语义解析。
    let ndt = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S"))
        .ok()?;
    resolve_local(tz, ndt).map(|dt| dt.timestamp_millis())
}

/// 解析 ISO 字符串为 UTC 毫秒。匹配 JS `new Date(iso).getTime()`：
/// rfc3339（带 offset/`Z`）成功则用其 offset；失败则按 naive 解释为**本地**墙钟时间
///（等价 JS 对无 offset 串的 local 解释）。无法解析返回 `None`。
pub fn parse_iso_to_ms(s: &str) -> Option<i64> {
    parse_iso_to_ms_in(&Local, s)
}

/// 将 segment 切片到本地自然日 `local_date`。返回该日重叠部分 `[lo, hi)`，无重叠返回 `None`。
/// 开放的 segment（endAt None）按 `now` 截断，使聚合仅计入已流逝时间。绝不因非法输入 panic。
pub fn split_at_midnight(seg: &Segment, local_date: &str, now: DateTime<Utc>) -> Option<Segment> {
    let bounds = day_bounds(local_date)?;
    let start_ms = parse_iso_to_ms(&seg.start_at)?;
    let end_ms = match &seg.end_at {
        Some(e) => parse_iso_to_ms(e)?,
        None => now.timestamp_millis(),
    };
    if end_ms < start_ms {
        return None;
    }
    let lo = start_ms.max(bounds.start_ms);
    let hi = end_ms.min(bounds.end_ms);
    if hi <= lo {
        return None;
    }
    Some(Segment {
        id: seg.id.clone(),
        start_at: ms_to_iso_utc(lo),
        end_at: Some(ms_to_iso_utc(hi)),
        process_name: seg.process_name.clone(),
        title: seg.title.clone(),
        note: seg.note.clone(),
        todo_id: seg.todo_id.clone(),
        kind: seg.kind,
    })
}

fn ms_to_iso_utc(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .unwrap()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// `HH:MM` / `H:MM` 本地墙钟 → 零填充 `HH:MM`;非法返回 `None`。
/// 日程计划(`todos.plannedStart/End`)与日志(`journal_entries.time`)共用同一规范化。
pub fn normalize_time_of_day(raw: &str) -> Option<String> {
    let (h, m) = raw.trim().split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(format!("{:02}:{:02}", h, m))
}

/// ISO 瞬时 → 运行时本地时区的墙钟 `HH:MM`(等价 JS `localTimeOfDay`)。
pub fn local_hhmm(iso: &str) -> Option<String> {
    let ms = parse_iso_to_ms(iso)?;
    let dt = Local.timestamp_millis_opt(ms).single()?;
    Some(dt.format("%H:%M").to_string())
}

/// 统一「当前时刻/任意瞬时」的存储格式:UTC、毫秒、`Z` 后缀(等价 JS `toISOString`,
/// 亦即 `todos::now_iso`)。全库唯一格式化入口,避免多处内联漂移破坏按字典序的时间预筛。
pub fn iso_utc_z_millis(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, FixedOffset, Timelike};

    // 测试断言用本地 wall 时分比对（等价 TS `new Date(out.startAt).getHours()`），
    // 避开具体运行机器时区耦合。

    fn local_at(ms: i64) -> DateTime<Local> {
        Local.timestamp_millis_opt(ms).unwrap()
    }

    fn seg(start: &str, end: Option<&str>) -> Segment {
        Segment {
            id: "s".into(),
            start_at: start.into(),
            end_at: end.map(str::to_string),
            process_name: "app.exe".into(),
            title: String::new(),
            note: String::new(),
            todo_id: None,
            kind: crate::segment::SegmentKind::Activity,
        }
    }

    fn now_at(y: i32, m: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(y, m, d, h, mi, 0)
            .single()
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn normalizes_local_dates_like_js() {
        assert_eq!(
            normalize_local_date("2026-2-3").as_deref(),
            Some("2026-02-03")
        );
        assert_eq!(
            normalize_local_date("2026-02-30").as_deref(),
            Some("2026-03-02")
        );
        assert_eq!(normalize_local_date("2026-13-01"), None);
        assert_eq!(normalize_local_date("bad"), None);
    }

    #[test]
    fn day_bounds_returns_invalid_for_malformed() {
        assert!(day_bounds("bad").is_none());
        assert!(day_bounds("2026-08").is_none());
        assert!(day_bounds("abc-def-ghi").is_none());
        // 年/月非法(m > 12)仍拒绝,与 JS 不同但 renderer 不会产这类串。
        assert!(day_bounds("2026-13-01").is_none());
    }

    #[test]
    fn day_bounds_normalizes_overflow_day_like_js() {
        // JS `new Date(2026, 1, 30)` → 3 月 2 日:溢出日应滚动而非拒绝,
        // 避免遗留库中此类日期的 journal 变不可编辑。
        let overflow = day_bounds("2026-02-30").unwrap();
        let normalized = day_bounds("2026-03-02").unwrap();
        assert_eq!(overflow.start_ms, normalized.start_ms);
        assert_eq!(overflow.end_ms, normalized.end_ms);
    }

    /// 测试用简化 DST 时区:标准 UTC+0;2026-03-08 02:00(标准)跳到 03:00(夏令时,
    /// +1h),2026-11-01 02:00(夏令时)回到 01:00(标准)。规则与美东一致,只是偏移为 0/+1。
    #[derive(Clone, Copy)]
    struct FakeDstZone;

    fn std_offset() -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }
    fn dst_offset() -> FixedOffset {
        FixedOffset::east_opt(3600).unwrap()
    }
    fn dst_start_local() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 3, 8)
            .unwrap()
            .and_hms_opt(2, 0, 0)
            .unwrap()
    }
    fn dst_end_local() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 1)
            .unwrap()
            .and_hms_opt(2, 0, 0)
            .unwrap()
    }
    fn dst_start_utc() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 3, 8)
            .unwrap()
            .and_hms_opt(2, 0, 0)
            .unwrap()
    }
    fn dst_end_utc() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 1)
            .unwrap()
            .and_hms_opt(1, 0, 0)
            .unwrap()
    }

    impl TimeZone for FakeDstZone {
        type Offset = FixedOffset;

        fn from_offset(_offset: &FixedOffset) -> Self {
            FakeDstZone
        }

        fn offset_from_local_date(&self, local: &NaiveDate) -> LocalResult<FixedOffset> {
            self.offset_from_local_datetime(&local.and_hms_opt(12, 0, 0).unwrap())
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
            if *local >= dst_start_local()
                && *local < dst_start_local() + chrono::Duration::hours(1)
            {
                // 春季跳过的 02:00–03:00。
                LocalResult::None
            } else if *local >= dst_end_local() - chrono::Duration::hours(1)
                && *local < dst_end_local()
            {
                // 秋季回拨重复的 01:00–02:00:较早一次是夏令时。
                LocalResult::Ambiguous(dst_offset(), std_offset())
            } else if *local >= dst_start_local() + chrono::Duration::hours(1)
                && *local < dst_end_local()
            {
                LocalResult::Single(dst_offset())
            } else {
                LocalResult::Single(std_offset())
            }
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            if *utc >= dst_start_utc() && *utc < dst_end_utc() {
                dst_offset()
            } else {
                std_offset()
            }
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&utc.and_hms_opt(12, 0, 0).unwrap())
        }
    }

    #[test]
    fn day_bounds_uses_local_calendar_next_midnight_across_dst() {
        // 春季进时:当天只有 23 小时,次日 00:00 已是夏令时 => 前一日 23:00Z。
        let spring = day_bounds_in(&FakeDstZone, "2026-03-08").unwrap();
        assert_eq!(spring.start_iso, "2026-03-08T00:00:00.000Z");
        assert_eq!(spring.end_iso, "2026-03-08T23:00:00.000Z");
        assert_eq!(spring.end_ms - spring.start_ms, 23 * 60 * 60 * 1000);
        // 秋季回拨:当天有 25 小时,次日 00:00 已回标准时 => 次日 00:00Z。
        let fall = day_bounds_in(&FakeDstZone, "2026-11-01").unwrap();
        assert_eq!(fall.start_iso, "2026-10-31T23:00:00.000Z");
        assert_eq!(fall.end_iso, "2026-11-02T00:00:00.000Z");
        assert_eq!(fall.end_ms - fall.start_ms, 25 * 60 * 60 * 1000);
    }

    #[test]
    fn ambiguous_local_time_picks_the_earlier_occurrence() {
        // 11/1 01:30 出现两次,较早一次是夏令时(+1) => 00:30Z。
        let ms = parse_iso_to_ms_in(&FakeDstZone, "2026-11-01T01:30:00").unwrap();
        assert_eq!(ms_to_iso_utc(ms), "2026-11-01T00:30:00.000Z");
    }

    #[test]
    fn nonexistent_local_time_normalizes_like_js() {
        // 3/8 02:30 不存在;按跳变前偏移(0)解释 => 02:30Z,即本地 03:30。
        let ms = parse_iso_to_ms_in(&FakeDstZone, "2026-03-08T02:30:00").unwrap();
        assert_eq!(ms_to_iso_utc(ms), "2026-03-08T02:30:00.000Z");
    }

    #[test]
    fn day_bounds_marks_local_midnight_to_next_midnight() {
        let b = day_bounds("2026-08-03").unwrap();
        let s = local_at(b.start_ms);
        let e = local_at(b.end_ms);
        assert_eq!(s.day(), 3);
        assert_eq!(s.hour(), 0);
        assert_eq!(s.minute(), 0);
        assert_eq!(e.day(), 4);
        assert_eq!(e.hour(), 0);
    }

    #[test]
    fn local_date_string_formats_local_calendar_date() {
        // 以本地墙钟构造 2026-08-03 12:00,再转 UTC,断言回读仍是本地同日 —— 与时区解耦。
        let noon = Local
            .with_ymd_and_hms(2026, 8, 3, 12, 0, 0)
            .single()
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(local_date_string(noon), "2026-08-03");
        // 午夜前 1 分钟仍属当日,深夜 23:59 也属当日;跨日由 day_bounds 覆盖。
        let late = Local
            .with_ymd_and_hms(2026, 8, 3, 23, 59, 0)
            .single()
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(local_date_string(late), "2026-08-03");
    }

    #[test]
    fn split_unchanged_when_fully_within_day() {
        let s = seg("2026-08-03T10:00:00", Some("2026-08-03T11:30:00"));
        let out = split_at_midnight(&s, "2026-08-03", Utc::now()).unwrap();
        assert_eq!(local_at(parse_iso_to_ms(&out.start_at).unwrap()).hour(), 10);
        let e = local_at(parse_iso_to_ms(out.end_at.as_ref().unwrap()).unwrap());
        assert_eq!(e.hour(), 11);
        assert_eq!(e.minute(), 30);
        assert_eq!(out.id, "s");
    }

    #[test]
    fn split_into_day_segment_starts() {
        let s = seg("2026-08-03T23:30:00", Some("2026-08-04T00:30:00"));
        let out = split_at_midnight(&s, "2026-08-03", Utc::now()).unwrap();
        assert_eq!(local_at(parse_iso_to_ms(&out.start_at).unwrap()).hour(), 23);
        let e = local_at(parse_iso_to_ms(out.end_at.as_ref().unwrap()).unwrap());
        assert_eq!(e.day(), 4);
        assert_eq!(e.hour(), 0);
    }

    #[test]
    fn split_into_day_segment_ends() {
        let s = seg("2026-08-03T23:30:00", Some("2026-08-04T00:30:00"));
        let out = split_at_midnight(&s, "2026-08-04", Utc::now()).unwrap();
        let st = local_at(parse_iso_to_ms(&out.start_at).unwrap());
        assert_eq!(st.hour(), 0);
        let e = local_at(parse_iso_to_ms(out.end_at.as_ref().unwrap()).unwrap());
        assert_eq!(e.hour(), 0);
        assert_eq!(e.minute(), 30);
    }

    #[test]
    fn split_null_when_on_a_different_day() {
        let s = seg("2026-08-03T10:00:00", Some("2026-08-03T11:00:00"));
        assert!(split_at_midnight(&s, "2026-08-05", Utc::now()).is_none());
    }

    #[test]
    fn split_clamps_open_segment_to_now() {
        let now = now_at(2026, 8, 3, 15, 0);
        let s = seg("2026-08-03T10:00:00", None);
        let out = split_at_midnight(&s, "2026-08-03", now).unwrap();
        assert_eq!(out.end_at.unwrap(), ms_to_iso_utc(now.timestamp_millis()));
    }

    #[test]
    fn split_open_yesterday_appears_today_as_midnight_to_now() {
        let now = now_at(2026, 8, 4, 9, 0);
        let s = seg("2026-08-03T22:00:00", None);
        let out = split_at_midnight(&s, "2026-08-04", now).unwrap();
        assert_eq!(local_at(parse_iso_to_ms(&out.start_at).unwrap()).hour(), 0);
        assert_eq!(out.end_at.unwrap(), ms_to_iso_utc(now.timestamp_millis()));
    }

    #[test]
    fn split_handles_malformed_start_as_null() {
        let s = seg("not-a-date", Some("2026-08-03T11:00:00"));
        assert!(split_at_midnight(&s, "2026-08-03", Utc::now()).is_none());
    }

    #[test]
    fn split_boundary_exactly_at_midnight_keeps_start() {
        let s = seg("2026-08-03T00:00:00", Some("2026-08-04T00:00:00"));
        let out = split_at_midnight(&s, "2026-08-03", Utc::now()).unwrap();
        assert_eq!(
            parse_iso_to_ms(&out.start_at).unwrap(),
            parse_iso_to_ms("2026-08-03T00:00:00").unwrap()
        );
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SplitFixtureCase {
        seg: SplitFixtureSeg,
        local_date: String,
        now: Option<String>,
        expected: Option<SplitFixtureExpected>,
    }

    #[derive(serde::Deserialize)]
    struct SplitFixtureSeg {
        start: String,
        end: Option<String>,
    }

    #[derive(serde::Deserialize)]
    struct SplitFixtureExpected {
        start: String,
        end: String,
    }

    /// absolute ISO → 本机本地墙钟 `YYYY-MM-DDTHH:MM`(与 TS 夹具测试的 `toWall` 同语义)。
    fn wall_minutes(iso: &str) -> String {
        let ms = parse_iso_to_ms(iso).expect("output iso must parse");
        local_at(ms).format("%Y-%m-%dT%H:%M").to_string()
    }

    /// 共享 JSON 夹具对拍:与 TS `tests/segments-split-fixture.test.ts` 读同一份
    /// `tests/fixtures/segments-split.json`。夹具时间均为 naive 墙钟,两侧把 impl 的
    /// absolute 输出转回本机本地墙钟分钟再比 → 任意时区一致命中。
    #[test]
    fn split_at_midnight_fixture_parity() {
        let raw = include_str!("../../tests/fixtures/segments-split.json");
        let cases: Vec<SplitFixtureCase> =
            serde_json::from_str(raw).expect("segments-split.json must parse as array of cases");
        for c in &cases {
            let seg = Segment {
                id: "s".into(),
                start_at: c.seg.start.clone(),
                end_at: c.seg.end.clone(),
                process_name: String::new(),
                title: String::new(),
                note: String::new(),
                todo_id: None,
                kind: crate::segment::SegmentKind::Activity,
            };
            // naive → 按本地解释转 UTC 毫秒(parse_iso_to_ms),再构造 DateTime<Utc> 作 now。
            let now = match &c.now {
                Some(n) => Utc
                    .timestamp_millis_opt(parse_iso_to_ms(n).expect("now must parse"))
                    .unwrap(),
                None => Utc::now(),
            };
            let out = split_at_midnight(&seg, &c.local_date, now);
            match &c.expected {
                None => assert!(out.is_none(), "expected null slice for {}", c.local_date),
                Some(exp) => {
                    let out = out.expect("expected a slice");
                    assert_eq!(
                        wall_minutes(&out.start_at),
                        exp.start,
                        "start wall for {}",
                        c.local_date
                    );
                    let end_iso = out.end_at.as_ref().expect("slices always have end_at");
                    assert_eq!(
                        wall_minutes(end_iso),
                        exp.end,
                        "end wall for {}",
                        c.local_date
                    );
                }
            }
        }
    }

    #[test]
    fn normalizes_wall_clock_times_to_zero_padded_hh_mm() {
        assert_eq!(normalize_time_of_day("09:30").as_deref(), Some("09:30"));
        assert_eq!(normalize_time_of_day(" 9:05 ").as_deref(), Some("09:05"));
        assert_eq!(normalize_time_of_day("00:00").as_deref(), Some("00:00"));
        assert_eq!(normalize_time_of_day("23:59").as_deref(), Some("23:59"));
        assert!(normalize_time_of_day("24:00").is_none());
        assert!(normalize_time_of_day("09:60").is_none());
        assert!(normalize_time_of_day("9").is_none());
        assert!(normalize_time_of_day("").is_none());
    }

    #[test]
    fn formats_an_iso_instant_as_local_wall_clock_hh_mm() {
        let iso = iso_utc_z_millis(Utc.with_ymd_and_hms(2026, 11, 9, 6, 7, 0).unwrap());
        let expected = Local
            .timestamp_millis_opt(parse_iso_to_ms(&iso).unwrap())
            .unwrap()
            .format("%H:%M")
            .to_string();
        assert_eq!(local_hhmm(&iso).as_deref(), Some(expected.as_str()));
        assert!(local_hhmm("not-an-instant").is_none());
    }
}
