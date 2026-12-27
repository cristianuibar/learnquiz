import { usePage } from '@inertiajs/react'
import type {
  Answer,
  Confidence,
  Branding,
  Reveal,
  SessionResponse,
  SessionView,
  SummaryView,
  Today,
} from '@learnquiz/api'
import type { UnitProcedure } from '@learnquiz/api/procedure'
import type { CompanyWindow } from '@learnquiz/api/settings'
import type { PushSchedule } from '@learnquiz/api/schedule'

export type PushSettings = {
  publicKey: string | null
  isStaff: boolean
  endpoints: string[]
  prefs: { paused: boolean; startMinute: number; endMinute: number; days: number[]; timezone: string }
  company: CompanyWindow | null
  schedule: PushSchedule
}

export type UnitProcedureResult = ({ status: 'ready' } & UnitProcedure) | { status: 'pending' } | null
export type DiagramResult =
  { status: 'ready'; image: { src: string; alt: string } } | { status: 'disabled' | 'unavailable' }
type StoredItem = {
  id: string
  format: string
  generatedBy: string | null
  payload: {
    stem: string
    explanation: string
    source_quote?: string
    options: { id: string; text: string; is_correct: boolean; feedback?: string }[]
    accepted_answers: string[]
    model_answer: string
  }
}

export function useLearner<T>() {
  return usePage<{ auth: SessionResponse; branding: Branding | null; data: T }>().props
}

export async function post<T>(action: string, data: object = {}): Promise<T> {
  const response = await fetch('/learn/' + action, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Requested-With': 'XMLHttpRequest', Accept: 'application/json' },
    body: JSON.stringify(data),
  })
  const value = await response.json()
  if (!response.ok) throw Object.assign(new Error(value.error), { status: response.status })
  return value
}

type SessionInput = { sessionId: string }
type AnswerInput = SessionInput & { itemId: string; answer: Answer; confidence: Confidence; responseMs: number }

export const getToday = () => post<Today>('today')
export const getSession = (data: SessionInput) => post<SessionView>('session', data)
export const answerItem = (data: AnswerInput) => post<Reveal>('answer', data)
export const nextItem = (data: SessionInput & { why?: string }) => post<SessionView>('next', data)
export const endSession = (data: SessionInput) => post<SummaryView>('end', data)
export const prepareNextSession = (data: SessionInput) => post('prepare', data)
export const getConceptItems = (data: { conceptId: string }) => post<{ items: StoredItem[] }>('history', data)
export const getUnitProcedure = (data: { unitId: string }) => post<UnitProcedureResult>('procedure', data)
export const generateConceptDiagram = (data: { conceptId: string }) => post<DiagramResult>('diagram', data)
export const errorMessage = (
  err: unknown,
  fallback = 'That didn’t go through. Check your connection and try again.',
) => (!navigator.onLine ? "You're offline" : (err instanceof Error && err.message) || fallback)
