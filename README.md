# H.E.R.B.I.E

H.E.R.B.I.E 是用于待办跟踪、任务安排、时间记录、日志手账的个人助手。

## 框架与基础架构

- 基于 Tauri v2 + Rust + Vue 3 开发，支持 Windows 与 Linux（X11）
- 数据存于本地 SQLite（Windows：`%APPDATA%/herbie/herbie.db`；Linux：`$XDG_DATA_HOME/herbie/herbie.db`，默认 `~/.local/share/herbie/`），WAL + 外键，SQL 迁移体系管理 schema
- 驻留托盘：关闭窗口后停留在托盘，仅通过托盘菜单退出
- 全局快捷键唤醒 Quick Add 小窗口（默认 `Ctrl+Shift+Space`，可配置）
- 全局快捷键显示 / 隐藏主窗口（默认 `Ctrl+Shift+M`，可配置）
- `Esc` 隐藏主窗口到托盘（托盘「显示主窗口」或 `Ctrl+Shift+M` 唤回）
- `Ctrl+N` 快速创建：待办 / 日程页聚焦添加待办，日志页打开新建日志
- 设置页：导出目录、快捷键、活动记录开关、空闲阈值、片段防抖时长等可配置
- 自动更新（Windows）：nightly 通道自动检查（启动 30s 后 + 每 24h，可关闭），绿色版 exe 自替换重启；Linux 保留检查、不支持自替换（提示手动下载）
- 更新失败排查（Windows）：失败原因携带 HTTP 状态码 / 哈希对比等技术细节，托盘「更新失败」可点击直达设置页；全部失败记录落盘 `%APPDATA%/herbie/update.log`
- CI：Rust 单测 + 跨语言夹具对拍 + Windows / Linux 绿色版发布流程

> 旧版 nightly 用户需手动下载一次带更新器的 nightly 版本完成引导，此后检查与更新全自动。

## Linux 绿色版安装

从 CI / nightly 产物下载 `Herbie-linux-x64.tar.gz`（或 `Herbie-nightly-linux-x64.tar.gz`）后：

```bash
tar xzf Herbie-linux-x64.tar.gz
./herbie/herbie
```

桌面集成（可选）：把 `herbie/herbie` 放入 PATH（如 `~/.local/bin`），`herbie.desktop` 复制到
`~/.local/share/applications/`，`herbie.png` 复制到 `~/.local/share/icons/hicolor/128x128/apps/`。

运行依赖（Debian/Ubuntu）：`libwebkit2gtk-4.1-0`、`libayatana-appindicator3-1`、`librsvg2-2`
（多数桌面环境已预装）。数据与默认导出目录位于 `~/.local/share/herbie/`。

使用命令：

- `pnpm dev` — 开发模式（Tauri + Vite renderer）
- `pnpm build` — 构建并打包安装器
- `pnpm typecheck` / `pnpm lint` / `pnpm test` — 类型检查 / 代码检查 / 单测
- `pnpm format:check` / `pnpm fmt:rust:check` — Prettier / rustfmt 格式检查
- `pnpm lint:rust` — Clippy（`-D warnings`）
- `cargo test --manifest-path src-tauri/Cargo.toml` — Rust 侧单测

## 待办 / 任务

- [x] 待办列表：未完成按创建时间倒序，完成项折叠分组
- [x] 快速添加：`Ctrl+Shift+Space` 唤醒小窗口，剪贴板内容作为 placeholder，`Tab` 填充/切焦点，`Enter` 提交，`Esc` 取消
- [x] 标题/详情行内编辑，记录创建/修改/完成时间
- [x] 软删除（数据保留，UI 不展示）
- [x] 链接识别：title / detail 中的 URL 可点击，用默认浏览器打开
- [x] Label 标签：详情中 `#tag` 解析，顶部 chips 多选并集过滤
- [x] 待办拖动排序（拖动手柄，仅未完成项）
- [x] 手动导出 markdown（`todos.md`，含稳定 id 注释）
- [ ] 输入时查找相似待办（尤其链接），右侧展开预览
- [ ] 任务依赖：设置前置/后置任务，树状依赖视图（科技树）
- [ ] 子任务拆解：主任务进度百分比
- [ ] 定期自动备份数据库（周期可配）

## 时间记录

> Windows 实现；Linux 下活动记录默认关闭且禁止启用（见 `docs/adr/0008-activity-recording-optional.md`）

- [x] 自动采集前台程序/窗口（`SetWinEventHook`），记录活动片段
- [x] 空闲检测（`GetLastInputInfo`）与睡眠/唤醒/锁屏事件，空闲记为 Idle 片段
- [x] 下班模式：暂停记录，下一次键鼠输入自动恢复（托盘 + 主界面入口）
- [x] 片段可编辑备注、搜索关联 Todo 归因
- [x] 日视图：聚合摘要（按进程 / 按关联 Todo 时长排行）+ 按时间顺序片段列表
- [x] 片段防抖（minSegmentSec 可配置），过滤 IME / 工具窗口
- [x] 活动记录为可选功能：设置页可关闭；关闭后停止采集并隐藏「时间」页签、日程实际轨与「下班」入口
- [x] 手动导出 markdown（`time/YYYY-MM-DD.md`，按自然日切分）

## 日程安排

> 日程以本地自然日为锚点，不是独立数据实体（`docs/adr/0006-schedule-as-day-anchor.md`）。「日程」页是默认首页。

- [x] 计划日期 / 可选时间段（本地墙钟），未完成超期标红
- [x] 「日程」日视图：待安排拖拽入日程、时间块拖动/缩放、周条导航与当日计数；拖拽时显示吸附后的落位时间占位
- [x] 点击时间块打开编辑弹层：可修改标题 / 详情 / 日期 / 时间段，或清除安排、完成 / 取消完成
- [x] 时间轴空白处拖动框选时间段，就地输入标题快速创建并排期待办
- [x] 时间块重叠分栏、当前时间线、全天 / 未定时间分组
- [x] Ctrl+滚轮缩放时间轴（0.4–2.4 px/分钟），指针下的时刻保持不动
- [x] 日时间线三轨：计划（待办时间块）/ 实际（活动片段聚合）/ 日志（带时刻条目）；无时刻条目归入「全天」区
- [x] 计划与实际按 `todoId` 同色并显示「计划 Xm · 实际 Ym」；实际片段按待办/进程聚合，可就地展开原始片段、隐藏空闲
- [x] 窄屏（<900px）用「计划 / 实际 / 日志」分段控件一次显示一轨
- [x] 右侧完整待办列表（未完成在前、已完成置灰），可直接新建待办并拖拽安排；顶部可新建日志
- [x] 进入页面与每 60 秒刷新当天计划 / 实际 / 日志（页面隐藏时暂停），并监听待办变更事件
- [ ] 周 / 月日历视图与跨天时间段
- [ ] 番茄钟
- [ ] 报表：按时完成率、延迟次数统计等
- [ ] 外部日历同步
- [ ] 任务栏图标显示剩余待办数

## 日志 / 手账

- [x] 统一「日志条目」：归属自然日（天粒度），标题可选 + 正文必填，支持多行
- [x] 可选记录本地墙钟时刻（`HH:MM`）：有则进入日程时间线的日志窄轨，无则留在全天区（`docs/adr/0007-journal-optional-time.md`）
- [x] 可补记过去日期、可改期；创建后随时编辑；软删除
- [x] 编辑日志时按 Esc / 取消 / 点击遮罩，如有未保存修改会先二次确认，避免数据丢失
- [x] 正文 `#tag` 与待办共享同一标签宇宙
- [x] 「日志」页签：按日 / 周 / 月视图导航查看，按「时刻（无时刻用创建时刻）」排序，无标题条目以正文首行摘要展示；周 / 月视图放不下的条目用红点 + 条数提示，点击日期只切换焦点，切到「日」查看当日完整列表
- [x] 手动导出 markdown（`journal/YYYY-MM-DD.md`），归纳总结由外部 AI 完成
