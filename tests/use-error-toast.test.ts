import { describe, it, expect, vi, afterEach } from 'vitest'
import { effectScope } from 'vue'
import { useErrorToast } from '../src/renderer/src/composables/useErrorToast'

afterEach(() => {
  vi.useRealTimers()
})

describe('useErrorToast', () => {
  it('shows the latest error and clears it after the timeout', () => {
    vi.useFakeTimers()
    const scope = effectScope()
    const toast = scope.run(() => useErrorToast(1000))
    expect(toast).toBeTruthy()

    toast!.showError(new Error('boom'))
    expect(toast!.errorMsg.value).toBe('boom')

    toast!.showError('plain text')
    expect(toast!.errorMsg.value).toBe('plain text')

    vi.advanceTimersByTime(1000)
    expect(toast!.errorMsg.value).toBeNull()
    scope.stop()
  })

  it('clears immediately on demand and on scope dispose', () => {
    vi.useFakeTimers()
    const scope = effectScope()
    const toast = scope.run(() => useErrorToast(5000))!

    toast.showError(new Error('boom'))
    toast.clearError()
    expect(toast.errorMsg.value).toBeNull()

    toast.showError(new Error('again'))
    scope.stop()
    expect(toast.errorMsg.value).toBeNull()
  })
})
