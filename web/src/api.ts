import { QueryCache, QueryClient, queryOptions } from '@tanstack/react-query'
import { createToaster } from './components/ui/toast'

// The browser holds no tokens: the Go server (a BFF) keeps the session in an HttpOnly cookie,
// so every call is a same-origin fetch.

export type Row = Record<string, any>
export type Page = { data: Row[]; page: number; per_page: number; total: number }

/** The app's toasts (the shell's Toaster shows them). */
export const toast = createToaster({ duration: 6000 })

class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export async function api<T = any>(path: string, init: { method?: string; body?: unknown } = {}): Promise<T> {
  const res = await fetch('/api' + path, {
    method: init.method ?? 'GET',
    headers: init.body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
  })
  if (res.status === 204) return undefined as T
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new ApiError(res.status, data.errors?.join(', ') ?? res.statusText)
  return data
}

/** A query string from the set values. */
export function qs(params: Record<string, unknown>): string {
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') p.set(k, String(v))
  const s = p.toString()
  return s ? '?' + s : ''
}

/** Signed out mid-session (the cookie expired): back to the right sign-in page. */
function signIn(error: Error) {
  if (!(error instanceof ApiError)) return
  const here = location.pathname + location.search
  if (error.status === 401 && !here.startsWith('/login')) location.assign('/login' + qs({ next: here }))
  if (error.status === 403 && here.startsWith('/admin')) location.assign('/')
}

export const queryClient = new QueryClient({
  queryCache: new QueryCache({ onError: signIn }),
  defaultOptions: { queries: { staleTime: 10_000, retry: false } },
})

/** A household list (at most 100 rows: a household's lists are short). */
export const list = (resource: string, params: Record<string, unknown> = {}) =>
  queryOptions({ queryKey: [resource, params], queryFn: () => api<Page>('/' + resource + qs({ per_page: 100, ...params })) })

/** A month view: overview, balance or report. */
export const view = <T = any,>(name: string, month?: string) =>
  queryOptions({ queryKey: [name, month], queryFn: () => api<T>('/' + name + qs({ month })) })

export type User = { id: number; username: string; display_name: string; locale: string; pronouns: string | null; admin: boolean }
export type Session = { user: User } | null

/** A fresh app has no admin yet: the first visit makes one. */
export const setupQuery = queryOptions({
  queryKey: ['setup'],
  queryFn: () => api<{ needed: boolean }>('/setup'),
  staleTime: Infinity,
})

export const sessionQuery = queryOptions({
  queryKey: ['session'],
  queryFn: async (): Promise<Session> => {
    try {
      return await api('/session')
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) return null
      throw e
    }
  },
  staleTime: Infinity,
})

/** A change: every view may show it, so everything refetches; it settles once the views
 * on screen have the new data. */
export async function write<T = any>(method: string, path: string, body?: unknown): Promise<T> {
  try {
    return await api<T>(path, { method, body })
  } finally {
    await queryClient.invalidateQueries()
  }
}

type Transition = { updateCallbackDone: Promise<void> }
type WithTransitions = { startViewTransition?: (update: () => Promise<void>) => Transition }

/** Shows a change to a row at once, before the server answers (the refetch after the write
 * puts the server's version back, also when it refused). */
export function patchRows(resource: string, id: unknown, patch: Row) {
  queryClient.setQueriesData<Page>({ queryKey: [resource] }, (p) => p && { ...p, data: p.data.map((x) => (x.id === id ? { ...x, ...patch } : x)) })
}

/** Runs a change that moves rows (a check sinks a row to the done ones) as a view transition,
 * so each row glides to its new place. The transition covers only the local update (patchRows):
 * the request goes on behind it. Without view transitions, or with reduced motion, the rows
 * just move. */
export function glide<T>(change: () => Promise<T>): Promise<T> {
  const doc = document as Document & WithTransitions
  if (!doc.startViewTransition || matchMedia('(prefers-reduced-motion: reduce)').matches) return change()
  return new Promise<T>((resolve, reject) => {
    doc.startViewTransition!(async () => {
      change().then(resolve, reject)
      // React Query notifies on a timer; React then commits the moved rows.
      await new Promise((r) => setTimeout(r, 16))
    })
  })
}

/** One error toast for changes made outside a cell (cells show their own): a text, or an error
 * shown by its status when byStatus has one, else by its own message. */
export function showError(err: unknown, byStatus: Record<number, string> = {}) {
  toast.error(typeof err === 'string' ? err : ((err instanceof ApiError && byStatus[err.status]) || (err as Error).message))
}

/** Runs a change, showing its error. */
export function act(p: Promise<unknown>) {
  p.catch((e) => showError(e))
}
