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

/** The page's filters, kept in the URL. */
export type Filters = { month?: string; q?: string; status?: string }

const text = (v: unknown) => (v === undefined || v === null || v === '' ? undefined : String(v))
export const filters = (s: Record<string, unknown>): Filters => ({ month: text(s.month), q: text(s.q), status: text(s.status) })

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
