<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import ModalShell from './ModalShell.vue'
import type { JournalEntry } from '@shared/types'
import { parseLabels } from '@shared/labels'
import { weekdayShort } from '@shared/time'
import { isJournalDraftDirty } from '../utils'

// 抽出「日志编辑器」:旧「日志」页与日程时间线的日志轨 / 全天区共用。
// `time` 可选:勾选后记录本地墙钟时刻,进入当天的日志窄轨(ADR 0007)。
const props = defineProps<{
  entry: JournalEntry | null
  defaultDate: string
}>()

const emit = defineEmits<{
  (e: 'saved'): void
  (e: 'close'): void
}>()

const title = ref(props.entry?.title ?? '')
const body = ref(props.entry?.body ?? '')
const date = ref(props.entry?.date ?? props.defaultDate)
const useTime = ref(Boolean(props.entry?.time))
const time = ref(props.entry?.time ?? '')
const saveError = ref<string | null>(null)
const busy = ref(false)
const confirming = ref(false)
const bodyInput = ref<HTMLTextAreaElement | null>(null)
const keepEditingBtn = ref<HTMLButtonElement | null>(null)

const labels = computed(() => parseLabels(body.value))

function isDirty(): boolean {
  return isJournalDraftDirty(
    {
      title: title.value,
      body: body.value,
      date: date.value,
      useTime: useTime.value,
      time: time.value
    },
    props.entry,
    props.defaultDate
  )
}

function keepEditing(): void {
  confirming.value = false
  void nextTick(() => bodyInput.value?.focus())
}

/**
 * 关闭拦截器(Esc / 遮罩 / 取消按钮共用):
 * - 保存中不允许关闭;
 * - 已在二次确认态时,Esc / 取消只收起确认,继续留在编辑器;
 * - 有未保存修改时先进入确认态,不直接关闭。
 */
function canClose(): boolean {
  if (busy.value) return false
  if (confirming.value) {
    keepEditing()
    return false
  }
  if (!isDirty()) return true
  confirming.value = true
  void nextTick(() => keepEditingBtn.value?.focus())
  return false
}

function cancel(): void {
  if (canClose()) emit('close')
}

/** 二次确认后的明确放弃:绕过拦截器直接关闭。 */
function discard(): void {
  confirming.value = false
  emit('close')
}

async function save(): Promise<void> {
  saveError.value = null
  if (body.value.trim().length === 0) {
    saveError.value = '正文不能为空'
    return
  }
  if (useTime.value && !time.value) {
    saveError.value = '请填写时刻，或取消「记录具体时刻」'
    return
  }
  busy.value = true
  try {
    const payload = {
      title: title.value || null,
      body: body.value,
      date: date.value,
      time: useTime.value ? time.value : null
    }
    if (props.entry) {
      await window.api.journal.update(props.entry.id, payload)
    } else {
      await window.api.journal.create(payload)
    }
    emit('saved')
    emit('close')
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <ModalShell
    :title="entry ? '编辑日志' : '新建日志'"
    width="520px"
    :before-close="canClose"
    @close="emit('close')"
  >
    <label class="field">
      <span>标题（可选）</span>
      <input v-model="title" spellcheck="false" placeholder="无标题则以正文首行展示" />
    </label>
    <label class="field">
      <span>正文（必填）</span>
      <textarea
        ref="bodyInput"
        v-model="body"
        spellcheck="false"
        rows="8"
        placeholder="记录思考、会议纪要…#标签 自动识别"
      ></textarea>
      <span v-if="labels.length" class="hint">将解析标签：{{ labels.join(', ') }}</span>
    </label>
    <label class="field">
      <span
        >归属日 <em class="weekday-hint">{{ weekdayShort(date) }}</em></span
      >
      <input v-model="date" type="date" />
    </label>
    <label class="check-row">
      <input v-model="useTime" type="checkbox" />
      <span>记录具体时刻（进入时间线日志轨）</span>
    </label>
    <label v-if="useTime" class="field">
      <span>时刻</span>
      <input v-model="time" type="time" step="60" />
    </label>
    <p v-if="saveError" class="error">{{ saveError }}</p>
    <div v-if="confirming" class="confirm-bar" role="alert">
      <span>有未保存的修改，确定放弃？</span>
      <div class="confirm-actions">
        <button ref="keepEditingBtn" class="ghost" :disabled="busy" @click="keepEditing">
          继续编辑
        </button>
        <button class="danger" :disabled="busy" @click="discard">放弃并关闭</button>
      </div>
    </div>
    <div v-else class="modal-actions">
      <button class="ghost" :disabled="busy" @click="cancel">取消</button>
      <button class="primary" :disabled="busy" @click="save">保存</button>
    </div>
  </ModalShell>
</template>

<style scoped>
.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.field > span {
  font-size: 12px;
  color: var(--muted);
}
.check-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--muted);
}
.check-row input {
  width: auto;
}
.hint {
  font-size: 11px;
  color: var(--muted);
}
.weekday-hint {
  font-style: normal;
  color: var(--text);
}
.error {
  color: var(--danger);
  font-size: 12px;
  margin: 0;
}
.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
.confirm-bar {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 8px 10px;
  border: 1px solid var(--danger);
  border-radius: 8px;
  background: rgba(255, 107, 107, 0.1);
  color: var(--danger);
  font-size: 12px;
}
.confirm-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
