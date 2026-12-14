// What people type in a table cell, as the API takes it: BRL amounts typed either way
// ("12,90", "1.234,50", "1,234.50"), whole numbers ("10", "10x") and days ("2026-12-06" or
// the Brazilian "06/12/2026"). Blank clears the field (null); undefined means invalid.

const MONEY = new Set(['price', 'amount', 'credit_limit', 'target'])
const INTS = new Set(['closing_day', 'due_day', 'installments', 'pay_day'])
const DATES = new Set(['date', 'due_date', 'target_date'])

export type Kind = 'money' | 'int' | 'date' | 'text'

export function kindOf(field: string): Kind {
  if (MONEY.has(field)) return 'money'
  if (INTS.has(field)) return 'int'
  if (DATES.has(field)) return 'date'
  return 'text'
}

/** Money as it is typed: the digits are cents, so "1234" reads "12,34" (BR) or "12.34" (en).
 * Blank when there are no digits. */
export function maskMoney(text: string, locale: string): string {
  const digits = text.replace(/\D/g, '').replace(/^0+/, '')
  if (!/\d/.test(text)) return ''
  const cents = Number(digits || '0')
  return new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(cents / 100)
}

export function amount(text: string): number | undefined {
  let s = text.trim().replace(/^R\$/, '').trim()
  if (/^[^.,]*\.\d{3}$/.test(s)) {
    // "1.234" is a thousand in Brazil, not one and a bit.
    s = s.replace('.', '')
  } else {
    const i = Math.max(s.lastIndexOf(','), s.lastIndexOf('.'))
    if (i >= 0) s = s.slice(0, i).replace(/[.,]/g, '') + '.' + s.slice(i + 1)
  }
  return /^\d+(\.\d+)?$/.test(s) ? Number(s) : undefined
}

export function day(text: string): string | undefined {
  const s = text.trim()
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s) ?? /^(\d{2})\/(\d{2})\/(\d{4})$/.exec(s)
  if (!m) return undefined
  const [y, mo, d] = m[1].length === 4 ? [m[1], m[2], m[3]] : [m[3], m[2], m[1]]
  const t = new Date(Date.UTC(+y, +mo - 1, +d))
  return t.getUTCFullYear() === +y && t.getUTCMonth() === +mo - 1 && t.getUTCDate() === +d ? y + '-' + mo + '-' + d : undefined
}

/** The page's filters, kept in the URL. A pane with its own filters prefixes them with its
 * scope ("deposits.q"); the month stays the page's. */
export type Filters = { month?: string; q?: string; status?: string; category?: string; person?: string; [scoped: string]: string | undefined }

const KEYS = ['month', 'q', 'status', 'category', 'person']
const text = (v: unknown) => (v === undefined || v === null || v === '' ? undefined : String(v))
export const filters = (s: Record<string, unknown>): Filters =>
  Object.fromEntries(
    Object.entries(s)
      .filter(([k, v]) => KEYS.includes(k.split('.').pop()!) && text(v) !== undefined)
      .map(([k, v]) => [k, text(v)]),
  )

/** A pane's filters: its scoped ones, with the page's month. */
export function scoped(f: Filters, scope?: string): Filters {
  if (!scope) return f
  return { month: f.month, q: f[scope + '.q'], status: f[scope + '.status'], category: f[scope + '.category'], person: f[scope + '.person'] }
}

/** The chips' new value: picking "all" clears the others, picking another chip leaves "all". */
export function chips(current: string | undefined, next: string[], all: string): string | undefined {
  const values = next.includes(all) && picked(current).length ? [] : next.filter((v) => v !== all)
  return values.length ? values.join(',') : undefined
}

/** A category typed in the picker that is not in use yet (commas are refused: they mean "or"). */
export const isNewCategory = (typed: string, used: string[]) =>
  typed.trim() !== '' && !typed.includes(',') && !used.some((c) => c.toLowerCase() === typed.trim().toLowerCase())

/** Saves a cell's text unless unchanged; the error message, or '' when it saved. */
export async function saveText(text: string, raw: string, save: (text: string) => unknown): Promise<string> {
  if (text.trim() === raw.trim()) return ''
  try {
    await save(text)
    return ''
  } catch (e) {
    return (e as Error).message
  }
}

/** A date as it is typed: the digits fill "dd/mm/yyyy" (BR) or "yyyy-mm-dd" (en), separators
 * added as they come. A pasted whole date in either form is shown the local way. */
export function maskDate(text: string, locale: string, pasted = false): string {
  const br = locale === 'pt-BR'
  const whole = pasted ? day(text) : undefined
  if (whole) return br ? whole.split('-').reverse().join('/') : whole
  const d = text.replace(/\D/g, '').slice(0, 8)
  const [sep, cuts] = br ? ['/', [2, 4]] : ['-', [4, 6]]
  const parts = [d.slice(0, cuts[0]), d.slice(cuts[0], cuts[1]), d.slice(cuts[1])].filter(Boolean)
  return parts.join(sep)
}

/** A pasted amount, read as written ("50" is fifty), formatted like a typed one. */
export function pasteMoney(text: string, locale: string): string {
  const v = amount(text)
  return v === undefined ? '' : new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(v)
}

/** The values of a filter that takes several, kept comma-separated ("food,home"). */
export const picked = (v?: string): string[] =>
  (v ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)

/** The filter with value added, or removed when it was there; undefined when none is left. */
export function toggle(v: string | undefined, value: string): string | undefined {
  const now = picked(v)
  const next = now.includes(value) ? now.filter((x) => x !== value) : [...now, value]
  return next.length ? next.join(',') : undefined
}

/** "2026-12-05" as that day at local midnight (calendars work in local time). */
export function localDate(iso?: string | null): Date | undefined {
  const d = iso ? day(iso) : undefined
  // a date-time without a zone reads as local time
  return d ? new Date(d + 'T00:00') : undefined
}

export function parseField(field: string, text: string): string | number | null | undefined {
  const s = text.trim()
  if (s === '') return null
  switch (kindOf(field)) {
    case 'money':
      return amount(s)
    case 'int': {
      const n = s.replace(/x$/i, '').trim()
      return /^\d+$/.test(n) ? Number(n) : undefined
    }
    case 'date':
      return day(s)
    default:
      return s
  }
}
