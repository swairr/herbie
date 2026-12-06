import { onScopeDispose, ref } from 'vue'

/**
 * 轻量错误提示:保存最近一次错误文案,超时自动消失;组件卸载时清理定时器。
 * 视图只需渲染 `errorMsg`,并在 async 操作失败时调用 `showError`。
 */
export function useErrorToast(timeoutMs = 4000) {
  const errorMsg = ref<string | null>(null)
  let timer: ReturnType<typeof setTimeout> | undefined

  function clearError(): void {
    errorMsg.value = null
    if (timer) {
      clearTimeout(timer)
      timer = undefined
    }
  }

  function showError(e: unknown): void {
    errorMsg.value = e instanceof Error ? e.message : String(e)
    if (timer) clearTimeout(timer)
    timer = setTimeout(() => (errorMsg.value = null), timeoutMs)
  }

  onScopeDispose(clearError)

  return { errorMsg, showError, clearError }
}
