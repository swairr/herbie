import { onBeforeUnmount, onMounted } from 'vue'

/**
 * 主窗口 Ctrl+N 的创建事件。App 统一拦截快捷键并按当前页签分发;页内视图挂载时
 * 订阅、卸载时解绑,所以只有当前页签会响应,不需要在视图里各自判断 route。
 */
export const QUICK_CREATE_EVENT = 'herbie:quick-create'

/** 注册当前视图的「快速创建」处理器;同一时刻只有一个页签挂载,天然互斥。 */
export function useQuickCreate(handler: () => void): void {
  let listener: (() => void) | null = null

  onMounted(() => {
    listener = () => handler()
    window.addEventListener(QUICK_CREATE_EVENT, listener)
  })

  onBeforeUnmount(() => {
    if (listener) window.removeEventListener(QUICK_CREATE_EVENT, listener)
  })
}
