import { ref } from 'vue'

// 活动记录开关的进程内共享状态:设置页写入,App / 日程 / 待办读取。
// settings 为唯一事实源;此 ref 只是渲染层的响应式镜像,避免各页签重复读取。
export const activityEnabled = ref(true)

/** 用 settings 原值刷新镜像(缺省或无值视为开启,兼容旧数据)。 */
export function applyActivityEnabled(raw: string | null | undefined): void {
  activityEnabled.value = raw !== 'false'
}

/** 启动时从 settings 读取一次;失败保留默认开启,不阻塞主界面。 */
let loadOnce: Promise<void> | null = null
export function loadActivityEnabled(): Promise<void> {
  loadOnce ??= (async () => {
    try {
      const all = await window.api.settings.getAll()
      applyActivityEnabled(all.activityEnabled)
    } catch {
      // 读取失败按开启处理:功能可用性不应因一次设置读取失败而被隐藏。
    }
  })()
  return loadOnce
}

/** 立即持久化开关;成功后更新镜像,失败抛给调用方回滚 UI。 */
export async function setActivityEnabled(on: boolean): Promise<void> {
  await window.api.settings.set('activityEnabled', on ? 'true' : 'false')
  activityEnabled.value = on
}
